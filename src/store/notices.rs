//! Staff actions and the private notices they send.

use sqlx::{SqliteConnection, SqlitePool};
use uuid::Uuid;

use crate::{
    account::{REDSTONEDB, User},
    build::{Build, Visibility},
    store::builds,
};

#[derive(sqlx::FromRow)]
pub struct Notice {
    pub id: i64,
    pub kind: String,
    pub build_id: Option<String>,
    pub available: bool,
    pub build_title: Option<String>,
    pub visibility: Option<Visibility>,
    pub reason: Option<String>,
    pub at: String,
    pub unread: bool,
    /// The account a notice to admins is about, by its username.
    pub about: Option<String>,
}

pub async fn inbox(
    db: &SqlitePool,
    recipient: Uuid,
    before: Option<i64>,
    limit: i64,
) -> Result<Vec<Notice>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, kind, build_id, build_title, visibility, reason, at, unread,
                EXISTS(SELECT 1 FROM build b
                       WHERE b.id = moderation_notice.build_id
                       AND b.deleted_at IS NULL AND b.uploaded_by = moderation_notice.recipient_id) AS available,
                CASE kind WHEN 'many_builds' THEN
                    (SELECT username FROM user WHERE id = actor_id) END AS about
         FROM moderation_notice
         WHERE recipient_id = ? AND (? IS NULL OR id < ?)
         ORDER BY id DESC LIMIT ?",
    )
    .bind(recipient)
    .bind(before)
    .bind(before)
    .bind(limit)
    .fetch_all(db)
    .await
}

pub async fn mark_read(
    db: &SqlitePool,
    recipient: Uuid,
    through: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE moderation_notice SET unread = 0
         WHERE recipient_id = ? AND unread AND id <= ?",
    )
    .bind(recipient)
    .bind(through)
    .execute(db)
    .await?;
    Ok(())
}

pub enum BuildAction {
    Visibility { to: Visibility, edit: i64 },
    Delete(i64),
    Restore(i64),
    Release,
}

/// Records a staff action on another uploader's build (or an imported
/// build). The caller keeps the notice and its action in one transaction.
pub async fn record_build(
    db: &mut SqliteConnection,
    by: &User,
    s: &Build,
    action: BuildAction,
    reason: Option<&str>,
) -> Result<(), sqlx::Error> {
    if !by.moderates(s) && !matches!(action, BuildAction::Release) {
        return Ok(());
    }
    let (kind, visibility, edit, deletion) = match action {
        BuildAction::Visibility { to, edit } => {
            let hold = if to == Visibility::Public {
                "DELETE FROM visibility_hold WHERE build_id = ?"
            } else {
                "INSERT OR IGNORE INTO visibility_hold (build_id) VALUES (?)"
            };
            sqlx::query(hold).bind(&s.id).execute(&mut *db).await?;
            ("visibility", Some(to.name()), Some(edit), None)
        }
        BuildAction::Delete(id) => ("delete", None, None, Some(id)),
        BuildAction::Restore(id) => ("restore", None, None, Some(id)),
        BuildAction::Release => ("release", None, None, None),
    };
    sqlx::query(
        "INSERT INTO moderation_notice
            (recipient_id, actor_id, kind, build_id, build_title, visibility,
             reason, edit_id, deletion_id)
         VALUES ((SELECT uploaded_by FROM build WHERE id = ? AND uploaded_by NOT IN (?, ?)),
                 ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&s.id)
    .bind(REDSTONEDB)
    .bind(by.id)
    .bind(by.id)
    .bind(kind)
    .bind(&s.id)
    .bind(s.title())
    .bind(visibility)
    .bind(reason)
    .bind(edit)
    .bind(deletion)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn delete_build(
    db: &mut SqliteConnection,
    by: &User,
    s: &Build,
    reason: Option<&str>,
) -> Result<(), sqlx::Error> {
    if let Some(id) = builds::hide(db, &s.id, by.id, true).await? {
        record_build(db, by, s, BuildAction::Delete(id), reason).await?;
    }
    Ok(())
}

/// Returns control of a build's visibility to its uploader, if staff held
/// it. The caller keeps this in one transaction, as for `record_build`.
pub async fn release_visibility(
    db: &mut SqliteConnection,
    by: &User,
    s: &Build,
    reason: Option<&str>,
) -> Result<(), sqlx::Error> {
    let released =
        sqlx::query("DELETE FROM visibility_hold WHERE build_id = ?")
            .bind(&s.id)
            .execute(&mut *db)
            .await?
            .rows_affected();
    if released != 0 {
        record_build(db, by, s, BuildAction::Release, reason).await?;
    }
    Ok(())
}

pub async fn record_upload_access(
    db: &mut SqliteConnection,
    by: Uuid,
    recipient: Uuid,
    reason: Option<&str>,
) -> Result<(), sqlx::Error> {
    let kind = if reason.is_some() {
        "restrict_uploads"
    } else {
        "restore_uploads"
    };
    sqlx::query(
        "INSERT INTO moderation_notice (recipient_id, actor_id, kind, reason)
         VALUES (?, ?, ?, ?)",
    )
    .bind(recipient)
    .bind(by)
    .bind(kind)
    .bind(reason)
    .execute(db)
    .await?;
    Ok(())
}
