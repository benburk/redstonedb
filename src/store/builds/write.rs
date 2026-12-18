//! The writes that change stored builds: storing a new one, its details,
//! credits, tags, flags, and stacking, what its file and simulation decide,
//! whether it is public, its downloads, and deleting it; and the builds
//! people favourite.

use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};

use super::load::Credit;
use crate::{
    build::{Prepared, Ready, Restorable, Specs, Visibility, Widened},
    category::Logic,
    stack::StackDirection,
    store::{tags, versions},
};

/// Changes who can find and open build `id`.
pub async fn set_visibility<'e, E: SqliteExecutor<'e>>(
    db: E,
    id: &str,
    visibility: Visibility,
) -> Result<(), sqlx::Error> {
    let visibility = visibility.name();
    sqlx::query!(
        "UPDATE build SET visibility = ? WHERE id = ?",
        visibility,
        id
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Whether `user` has favourited build `id`.
pub async fn favorited(
    db: &SqlitePool,
    user: uuid::Uuid,
    id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM favorite
            WHERE user_id = ? AND build_id = ?) AS "found!: bool""#,
        user,
        id
    )
    .fetch_one(db)
    .await
}

/// How many people have favourited build `id`.
pub async fn favorite_count(
    db: &SqlitePool,
    id: &str,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!: i64" FROM favorite WHERE build_id = ?"#,
        id
    )
    .fetch_one(db)
    .await
}

/// Favourites build `id` for `user`, or takes it back when `on` is false.
pub async fn set_favorite(
    db: &SqlitePool,
    user: uuid::Uuid,
    id: &str,
    on: bool,
) -> Result<(), sqlx::Error> {
    if on {
        sqlx::query!(
            "INSERT OR IGNORE INTO favorite (user_id, build_id) VALUES (?, ?)",
            user,
            id
        )
        .execute(db)
        .await?;
    } else {
        sqlx::query!(
            "DELETE FROM favorite WHERE user_id = ? AND build_id = ?",
            user,
            id
        )
        .execute(db)
        .await?;
    }
    Ok(())
}

/// The ids of the builds `user` has favourited, newest first, but deleted
/// ones.
pub async fn favorites(
    db: &SqlitePool,
    user: uuid::Uuid,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT build_id FROM favorite
         JOIN build ON build.id = favorite.build_id
         WHERE user_id = ? AND deleted_at IS NULL
         ORDER BY favorite.added_at DESC",
        user
    )
    .fetch_all(db)
    .await
}
/// A new build: its details as checked, and its file as prepared.
#[derive(Clone, Copy)]
pub struct New<'a> {
    pub ready: &'a Ready,
    pub file: &'a Prepared,
    pub uploaded_by: Option<uuid::Uuid>,
    /// The IP address it was uploaded from.
    pub uploaded_from: Option<&'a str>,
    /// The in-game name of whoever imported it with `rsdb`.
    pub imported_by: Option<&'a str>,
    /// The id to store it under, as a build rebuilt from another copy of
    /// the database keeps its own; `None` makes one.
    pub id: Option<&'a str>,
}

/// Stores a new build, with its file as its first version, and returns its
/// id, the one given or a generated one.
pub async fn insert(
    db: &SqlitePool,
    new: &New<'_>,
) -> Result<String, sqlx::Error> {
    let (details, file) = (&new.ready.details, new.file);
    let unverified = details.unverified.as_deref();
    let visibility = details.visibility.unwrap_or_default().name();
    let wrong = details.unverified.as_ref().is_some_and(|r| r.wrong);
    let (size, facts) = (&file.size, &file.facts);
    let (release, because) = (facts.release(), facts.because());
    let (x, y, z) = (size.x, size.y, size.z);
    let mut tx = db.begin().await?;
    let id = sqlx::query_scalar!(
        r#"INSERT INTO build (id, category, name, width, orientation, encoding,
            latency, synchronized, size_x, size_y, size_z, built_on,
            imported_by, conventional, design, description, logic,
            throughput, at_least, pulse, inputs, outputs, torches,
            works_from, works_from_by, keeps_paste, uploaded_by, unverified,
            unverified_wrong, visibility, bedrock)
         VALUES (coalesce(?, lower(hex(randomblob(16)))), ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?,
            ?, ?, ?, ?, ?, ?, ?, ?, ?)
         RETURNING id as "id!""#,
        new.id,
        details.category,
        details.name,
        details.specs.width,
        details.specs.orientation,
        details.specs.encoding,
        details.specs.latency,
        details.specs.synchronized,
        x,
        y,
        z,
        details.built_on,
        new.imported_by,
        file.conventional,
        details.specs.design,
        details.description,
        details.specs.logic,
        details.specs.throughput,
        details.specs.at_least,
        details.specs.pulse,
        details.specs.inputs,
        details.specs.outputs,
        facts.torches,
        release,
        because,
        file.keeps_paste,
        new.uploaded_by,
        unverified,
        wrong,
        visibility,
        file.bedrock,
    )
    .fetch_one(&mut *tx)
    .await?;
    versions::first(&mut tx, &id, file, new.uploaded_by, new.uploaded_from)
        .await?;
    set_lists(&mut tx, &id, new.ready).await?;
    tx.commit().await?;
    Ok(id)
}

/// Writes checked details over build `id`'s, with its credits, tags, and
/// flags, and its stacking unless the simulation decides it. A build whose
/// every measured detail the simulation works out keeps those as it set
/// them, as its result on the same file stands and is not run again. The
/// build counts as edited.
pub async fn set_details(
    db: &SqlitePool,
    id: &str,
    ready: &Ready,
) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    set_details_in(&mut tx, id, ready).await?;
    tx.commit().await
}

pub(crate) async fn set_details_in(
    tx: &mut SqliteConnection,
    id: &str,
    ready: &Ready,
) -> Result<(), sqlx::Error> {
    let details = &ready.details;
    let unverified = details.unverified.as_deref();
    let visibility = details.visibility.map(Visibility::name);
    let wrong = details.unverified.as_ref().is_some_and(|r| r.wrong);
    if ready.evaluated {
        sqlx::query!(
            "UPDATE build SET category = ?, name = ?, built_on = ?,
                description = ?, at_least = ?, unverified = NULL,
                unverified_wrong = 0, visibility = coalesce(?, visibility),
                edited_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
             WHERE id = ?",
            details.category,
            details.name,
            details.built_on,
            details.description,
            details.specs.at_least,
            visibility,
            id,
        )
        .execute(&mut *tx)
        .await?;
        return set_people(tx, id, ready).await;
    }
    sqlx::query!(
        "UPDATE build SET category = ?, name = ?, width = ?, orientation = ?,
            encoding = ?, latency = ?, synchronized = ?, design = ?,
            built_on = ?, description = ?, logic = ?, throughput = ?,
            at_least = ?, pulse = ?, inputs = ?, outputs = ?,
            unverified = ?, unverified_wrong = ?, visibility = coalesce(?, visibility),
            edited_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?",
        details.category,
        details.name,
        details.specs.width,
        details.specs.orientation,
        details.specs.encoding,
        details.specs.latency,
        details.specs.synchronized,
        details.specs.design,
        details.built_on,
        details.description,
        details.specs.logic,
        details.specs.throughput,
        details.specs.at_least,
        details.specs.pulse,
        details.specs.inputs,
        details.specs.outputs,
        unverified,
        wrong,
        visibility,
        id,
    )
    .execute(&mut *tx)
    .await?;
    set_lists(tx, id, ready).await
}

/// Replaces build `id`'s credits, tags, and flags with `ready`'s, and its
/// stacking unless the simulation decides it.
async fn set_lists(
    tx: &mut sqlx::SqliteConnection,
    id: &str,
    ready: &Ready,
) -> Result<(), sqlx::Error> {
    let details = &ready.details;
    if !ready.stacking_inferred {
        set_stacking(tx, id, &details.stacking).await?;
    }
    set_flags(tx, id, &details.flags).await?;
    set_people(tx, id, ready).await
}

/// Replaces build `id`'s credits and tags with `ready`'s.
async fn set_people(
    tx: &mut sqlx::SqliteConnection,
    id: &str,
    ready: &Ready,
) -> Result<(), sqlx::Error> {
    let details = &ready.details;
    let credits = [
        (Credit::Author, &details.credits.authors),
        (Credit::Contributor, &details.credits.contributors),
    ];
    for (credit, names) in credits {
        set_credits(tx, id, credit, names).await?;
    }
    tags::set(tx, id, &details.tags).await
}

/// Sets build `id`'s `detail` to `value`, as the log keeps it: a
/// description whole, or names joined by `, `; `None` for none. The build
/// counts as edited.
pub async fn restore(
    db: &SqlitePool,
    id: &str,
    detail: Restorable,
    value: Option<&str>,
) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    let names = || -> Vec<String> {
        value
            .map(|v| v.split(", ").map(str::to_owned).collect())
            .unwrap_or_default()
    };
    match detail {
        Restorable::Description => {
            sqlx::query!(
                "UPDATE build SET description = ? WHERE id = ?",
                value,
                id
            )
            .execute(&mut *tx)
            .await?;
        }
        Restorable::Authors => {
            set_credits(&mut tx, id, Credit::Author, &names()).await?;
        }
        Restorable::Contributors => {
            set_credits(&mut tx, id, Credit::Contributor, &names()).await?;
        }
    }
    sqlx::query!(
        "UPDATE build
         SET edited_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = ?",
        id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

/// Replaces the people a build credits in one role with `names`, in that
/// order. A name given twice, in any case, is credited once.
async fn set_credits(
    tx: &mut sqlx::SqliteConnection,
    id: &str,
    credit: Credit,
    names: &[String],
) -> Result<(), sqlx::Error> {
    let role = credit.as_str();
    sqlx::query!(
        "DELETE FROM credit WHERE build_id = ? AND role = ?",
        id,
        role
    )
    .execute(&mut *tx)
    .await?;
    for (position, name) in (0_i64..).zip(names) {
        // A name an admin has confirmed for an account is stored as that
        // account spells it.
        sqlx::query!(
            "INSERT OR IGNORE INTO credit (build_id, role, name, position)
             VALUES (?, ?, coalesce(
                (SELECT minecraft_name FROM user WHERE minecraft_verified
                    AND minecraft_name = ? COLLATE NOCASE),
                ?), ?)",
            id,
            role,
            name,
            name,
            position
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// Replaces the directions a build stacks along; none makes it unstackable.
pub async fn set_stacking(
    tx: &mut sqlx::SqliteConnection,
    id: &str,
    directions: &[StackDirection],
) -> Result<(), sqlx::Error> {
    sqlx::query!("DELETE FROM stack_direction WHERE build_id = ?", id)
        .execute(&mut *tx)
        .await?;
    for d in directions {
        let faces = d
            .faces
            .map(|faces| serde_json::to_string(&faces).unwrap_or_default());
        sqlx::query!(
            "INSERT INTO stack_direction
                (build_id, west, up, max_copies, faces, pitch)
             VALUES (?, ?, ?, ?, ?, ?)",
            id,
            d.west,
            d.up,
            d.max_copies,
            faces,
            d.pitch,
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// Replaces the wider builds a build's copies make with `widened`.
pub async fn set_widened(
    tx: &mut sqlx::SqliteConnection,
    id: &str,
    widened: &[Widened],
) -> Result<(), sqlx::Error> {
    sqlx::query!("DELETE FROM stacked_width WHERE build_id = ?", id)
        .execute(&mut *tx)
        .await?;
    for w in widened {
        sqlx::query!(
            "INSERT INTO stacked_width
                (build_id, width, copies, latency, synchronized,
                 throughput)
             VALUES (?, ?, ?, ?, ?, ?)",
            id,
            w.width,
            w.copies,
            w.latency,
            w.synchronized,
            w.throughput,
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// Replaces the flags a build has with those of `names` its category has,
/// as a subtractor has no subtract flag, its category saying so.
pub async fn set_flags(
    tx: &mut sqlx::SqliteConnection,
    id: &str,
    names: &[String],
) -> Result<(), sqlx::Error> {
    let category =
        sqlx::query_scalar!("SELECT category FROM build WHERE id = ?", id)
            .fetch_one(&mut *tx)
            .await?;
    sqlx::query!("DELETE FROM build_flag WHERE build_id = ?", id)
        .execute(&mut *tx)
        .await?;
    for flag in crate::category::flags_among(&category, names) {
        sqlx::query!(
            "INSERT INTO build_flag (build_id, name) VALUES (?, ?)",
            id,
            flag.name
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// Sets build `id`'s specs as its file and simulation decide them, none of
/// it a person's edit; a memory's capacity, which neither decides, stays.
pub async fn set_specs<'e, E: SqliteExecutor<'e>>(
    db: E,
    id: &str,
    specs: &Specs,
) -> Result<(), sqlx::Error> {
    let logic = specs.logic.map(Logic::name);
    sqlx::query!(
        "UPDATE build SET width = ?, orientation = ?, encoding = ?,
            latency = ?, synchronized = ?, pulse = ?, at_least = ?,
            inputs = ?, outputs = ?, throughput = ?, design = ?, logic = ?
         WHERE id = ?",
        specs.width,
        specs.orientation,
        specs.encoding,
        specs.latency,
        specs.synchronized,
        specs.pulse,
        specs.at_least,
        specs.inputs,
        specs.outputs,
        specs.throughput,
        specs.design,
        logic,
        id
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Sets the fields only `rsdb set` changes once a build is stored: who
/// imported it, and whether it follows the building conventions.
pub async fn set_import_details<'e, E: SqliteExecutor<'e>>(
    db: E,
    id: &str,
    imported_by: Option<&str>,
    conventional: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE build SET imported_by = ?, conventional = ? WHERE id = ?",
        imported_by,
        conventional,
        id
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Counts one more download of a schematic.
pub async fn count_download<'e, E: SqliteExecutor<'e>>(
    db: E,
    id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE build SET downloads = downloads + 1 WHERE id = ?",
        id
    )
    .execute(db)
    .await?;
    Ok(())
}

/// What a download took of a build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadKind {
    /// Its current file, whole or stacked.
    File,
    /// A stacking part of its current file.
    Part,
    /// An earlier version's file.
    Version,
    /// Its current file, sent to the account's Schemati.
    Schemati,
    /// One side of a diff between two versions.
    Diff,
}

impl DownloadKind {
    const fn name(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Part => "part",
            Self::Version => "version",
            Self::Schemati => "schemati",
            Self::Diff => "diff",
        }
    }
}

/// Keeps a record of `user` taking schematic `id` as `kind`: version
/// `version`, or the current one when `None`.
pub async fn log_download<'e, E: SqliteExecutor<'e>>(
    db: E,
    id: &str,
    user: uuid::Uuid,
    version: Option<i64>,
    kind: DownloadKind,
) -> Result<(), sqlx::Error> {
    let kind = kind.name();
    sqlx::query!(
        "INSERT INTO download (build_id, user_id, version, kind)
         VALUES (?1, ?2, coalesce(?3, (SELECT version FROM current_file
             WHERE build_id = ?1)), ?4)",
        id,
        user,
        version,
        kind
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Deletes build `id` for `by`: it is hidden from everyone, but kept, with
/// the delete logged, for an admin to restore. False when it was deleted
/// already, or there is no such build.
pub async fn delete(
    db: &SqlitePool,
    id: &str,
    by: uuid::Uuid,
) -> Result<bool, sqlx::Error> {
    let mut tx = db.begin().await?;
    let changed = hide(&mut tx, id, by, true).await?.is_some();
    tx.commit().await?;
    Ok(changed)
}

/// Restores deleted build `id` for `by`, logging that. False when it was
/// not deleted, or there is no such build.
pub async fn undelete(
    db: &SqlitePool,
    id: &str,
    by: uuid::Uuid,
) -> Result<bool, sqlx::Error> {
    let mut tx = db.begin().await?;
    let changed = hide(&mut tx, id, by, false).await?.is_some();
    tx.commit().await?;
    Ok(changed)
}

/// Deletes build `id`, or restores it when `hidden` is false, logging it
/// for `by` when that changed anything. Returns the log entry's id.
pub(crate) async fn hide(
    db: &mut SqliteConnection,
    id: &str,
    by: uuid::Uuid,
    hidden: bool,
) -> Result<Option<i64>, sqlx::Error> {
    let changed = sqlx::query!(
        "UPDATE build
         SET deleted_at = iif(?2, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), NULL)
         WHERE id = ?1 AND (deleted_at IS NULL) = ?2",
        id,
        hidden
    )
    .execute(&mut *db)
    .await?
    .rows_affected()
        > 0;
    if !changed {
        return Ok(None);
    }
    sqlx::query_scalar(
        "INSERT INTO deletion (build_id, user_id, restored)
         VALUES (?, ?, ?) RETURNING id",
    )
    .bind(id)
    .bind(by)
    .bind(!hidden)
    .fetch_optional(db)
    .await
}

/// Removes a schematic for good, with its versions and everything else of
/// it, deleted or not, leaving nothing to restore.
pub async fn purge<'e, E: SqliteExecutor<'e>>(
    db: E,
    id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query!("DELETE FROM build WHERE id = ?", id)
        .execute(db)
        .await?;
    Ok(())
}
