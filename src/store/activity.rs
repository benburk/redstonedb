//! The moderation log: accounts made, builds and versions uploaded,
//! details edited, files downloaded, builds deleted and restored, builds
//! reported and those reports reviewed, and upload access restricted and
//! restored, newest first.

use sqlx::{SqliteExecutor, SqlitePool};
use uuid::Uuid;

use crate::{account::REDSTONEDB, build::Change};

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// An account was made, at its first login.
    SignUp,
    /// A build was uploaded or imported, as its first version.
    Upload,
    /// A build was given a later version, or an earlier one restored.
    Version,
    /// A build's details were edited.
    Edit,
    /// A build's file, or part of it, was downloaded.
    Download,
    /// A build was deleted.
    Delete,
    /// A deleted build was restored.
    Restore,
    /// Staff restricted an account's upload access.
    RestrictUploads,
    /// Staff restored an account's upload access.
    RestoreUploads,
    ReleaseVisibility,
    /// A build was reported.
    Report,
    /// Staff resolved a report.
    ResolveReport,
    /// Staff dismissed a report.
    DismissReport,
}

impl Kind {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "signup" => Self::SignUp,
            "upload" => Self::Upload,
            "version" => Self::Version,
            "edit" => Self::Edit,
            "download" => Self::Download,
            "delete" => Self::Delete,
            "restore" => Self::Restore,
            "restrict_uploads" => Self::RestrictUploads,
            "restore_uploads" => Self::RestoreUploads,
            "release_visibility" => Self::ReleaseVisibility,
            "report" => Self::Report,
            "resolve_report" => Self::ResolveReport,
            "dismiss_report" => Self::DismissReport,
            _ => return None,
        })
    }
}

/// Which events the log shows, as its buttons choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    SignUps,
    /// New builds and new versions.
    Uploads,
    Edits,
    Downloads,
    /// Deletes and restores.
    Deletions,
    /// Reports made and reviewed.
    Reports,
    UploadRestrictions,
}

impl Filter {
    pub const ALL: [Filter; 8] = [
        Filter::All,
        Filter::SignUps,
        Filter::Uploads,
        Filter::Edits,
        Filter::Downloads,
        Filter::Deletions,
        Filter::Reports,
        Filter::UploadRestrictions,
    ];

    /// Its name in the address, such as `signups`; empty for all.
    pub fn name(self) -> &'static str {
        match self {
            Self::All => "",
            Self::SignUps => "signups",
            Self::Uploads => "uploads",
            Self::Edits => "edits",
            Self::Downloads => "downloads",
            Self::Deletions => "deletions",
            Self::Reports => "reports",
            Self::UploadRestrictions => "upload-restrictions",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::SignUps => "Sign-ups",
            Self::Uploads => "Uploads",
            Self::Edits => "Edits",
            Self::Downloads => "Downloads",
            Self::Deletions => "Deletions",
            Self::Reports => "Reports",
            Self::UploadRestrictions => "Upload restrictions",
        }
    }

    /// The filter named `name`; all for any other name.
    pub fn named(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|f| f.name() == name)
            .unwrap_or(Self::All)
    }

    /// The kind its events are, for the query: `None` for every kind.
    fn kind(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::SignUps => Some("signup"),
            Self::Uploads => Some("upload"),
            Self::Edits => Some("edit"),
            Self::Downloads => Some("download"),
            Self::Deletions => Some("delete"),
            Self::Reports => Some("report"),
            Self::UploadRestrictions => Some("restrict_uploads"),
        }
    }
}

/// One thing that happened.
#[derive(Debug, Clone)]
pub struct Event {
    /// For an edit, its id, which reverting it names.
    pub edit: Option<i64>,
    pub kind: Kind,
    /// Such as `2026-11-04T17:03:12Z`.
    pub at: String,
    /// Who did it: the account made, for a sign-up; `None` for a deleted
    /// account, or a build imported with rsdb.
    pub user: Option<Uuid>,
    /// The account whose upload access was changed.
    pub account: Option<Uuid>,
    /// The build it was done to.
    pub schematic: Option<String>,
    /// The version uploaded or downloaded.
    pub version: Option<i64>,
    /// A version's note, a download's kind, a report's reason, or what
    /// staff said of a moderation action.
    pub detail: Option<String>,
    /// For a version, the one it restores.
    pub restores: Option<i64>,
    /// For an edit, each detail it changed, before and after.
    pub changes: Vec<Change>,
}

/// Filters that apply to every kind of event. Both names are account
/// usernames. The uploader is independent of the person taking the action.
#[derive(Default, Clone, serde::Deserialize)]
#[serde(default)]
pub struct Search {
    pub user: String,
    pub uploader: String,
    pub from: String,
    pub to: String,
}

pub struct Page {
    pub events: Vec<Event>,
    pub older: Option<String>,
    /// All matching events visible to this viewer across every page.
    pub total: usize,
}

/// A row in the combined log. Only edits carry a JSON change list.
#[derive(sqlx::FromRow)]
struct Row {
    kind: String,
    at: String,
    user_id: Option<Uuid>,
    build_id: Option<String>,
    version: Option<i64>,
    detail: Option<String>,
    reason: Option<String>,
    restores: Option<i64>,
    edit: Option<i64>,
    account_id: Option<Uuid>,
    total: i64,
    cursor: String,
}

impl Row {
    fn event(self) -> Option<Event> {
        let kind = Kind::parse(&self.kind)?;
        let (detail, changes) = if kind == Kind::Edit {
            let changes = self
                .detail
                .as_deref()
                .and_then(|json| serde_json::from_str(json).ok())
                .unwrap_or_default();
            (self.reason, changes)
        } else {
            (self.reason.or(self.detail), Vec::new())
        };
        Some(Event {
            edit: self.edit,
            kind,
            at: self.at,
            user: self.user_id,
            account: self.account_id,
            schematic: self.build_id,
            version: self.version,
            detail,
            restores: self.restores,
            changes,
        })
    }
}

/// Every event [`page`] can list, filtered as it binds.
const EVENTS: &str = "WITH events AS (
    SELECT 'signup' AS kind, created_at AS at, id AS user_id,
        NULL AS build_id, NULL AS version, NULL AS detail,
        NULL AS restores, NULL AS edit, NULL AS account_id, rowid AS seq
    FROM user WHERE id <> ?1
    UNION ALL
    SELECT iif(version = 1, 'upload', 'version'), added_at, added_by,
        build_id, version, note, restores, NULL, NULL, rowid
    FROM build_version
    UNION ALL
    SELECT 'edit', at, user_id, build_id, NULL, changes, NULL, id, NULL, rowid
    FROM edit
    UNION ALL
    SELECT 'download', at, user_id, build_id, version, kind, NULL,
        NULL, NULL, rowid
    FROM download
    UNION ALL
    SELECT iif(restored, 'restore', 'delete'), at, user_id,
        build_id, NULL, NULL, NULL, NULL, NULL, rowid
    FROM deletion
    UNION ALL
    SELECT iif(reason IS NULL, 'restore_uploads', 'restrict_uploads'),
        at, actor_id, NULL, NULL, reason, NULL, NULL, account_id, rowid
    FROM upload_restriction_event
    UNION ALL
    SELECT 'release_visibility', at, actor_id, build_id, NULL,
        reason, NULL, NULL, NULL, id
    FROM moderation_notice WHERE kind = 'release'
    UNION ALL
    SELECT 'report', created_at, reporter, build_id, NULL, reason,
        NULL, NULL, NULL, id
    FROM build_report
    UNION ALL
    SELECT iif(status = 'resolved', 'resolve_report', 'dismiss_report'),
        reviewed_at, reviewed_by, build_id, NULL, message, NULL,
        NULL, NULL, id
    FROM build_report WHERE reviewed_at IS NOT NULL
 ), matches AS (
 SELECT events.*, coalesce(edit_notice.reason, deletion_notice.reason) AS reason,
        count(*) OVER () AS total,
        events.at || '/' || events.kind || '/' || printf('%019d', seq) AS cursor
 FROM events
 LEFT JOIN build b ON b.id = events.build_id
 LEFT JOIN moderation_notice edit_notice ON edit_notice.edit_id = events.edit
 LEFT JOIN moderation_notice deletion_notice ON deletion_notice.deletion_id = events.seq
    AND events.kind IN ('delete', 'restore')
 WHERE (?2 IS NULL OR events.kind = ?2 OR (?2 = 'upload' AND events.kind = 'version')
        OR (?2 = 'delete' AND events.kind = 'restore')
        OR (?2 = 'edit' AND events.kind = 'release_visibility')
        OR (?2 = 'report' AND events.kind IN ('resolve_report', 'dismiss_report'))
        OR (?2 = 'restrict_uploads' AND events.kind = 'restore_uploads'))
    AND (?3 OR events.build_id IS NULL OR b.visibility = 'public'
         OR b.uploaded_by = ?4)
    -- As on the reports page, a moderator sees no report on a
    -- hidden or deleted build, even one of their own.
    AND (?3 OR events.kind NOT IN ('report', 'resolve_report', 'dismiss_report')
         OR (b.visibility = 'public' AND b.deleted_at IS NULL))
    AND (?5 = '' OR user_id = (SELECT id FROM user WHERE username = ?5 COLLATE NOCASE))
    AND (?6 = '' OR b.uploaded_by = (SELECT id FROM user WHERE username = ?6 COLLATE NOCASE))
    AND (?7 = '' OR events.at >= ?7)
    AND (?8 = '' OR substr(events.at, 1, 10) <= ?8)
 )
 SELECT kind, at, user_id, build_id, version, detail, reason,
    restores, edit, account_id, total, cursor
 FROM matches
 WHERE ?9 IS NULL OR cursor <= ?9
 ORDER BY cursor DESC
 LIMIT ?10";

/// Newest first. A batch can log more than a page in one second, so
/// the cursor includes the event kind and the row in its source table.
pub async fn page(
    db: &SqlitePool,
    viewer: &crate::account::User,
    filter: Filter,
    search: &Search,
    before: Option<&str>,
    limit: i64,
) -> Result<Page, sqlx::Error> {
    let kind = filter.kind();
    let fetch = limit + 1;
    // Filter before pagination, including edits and downloads made before
    // a build was hidden. Those can give away its link and description.
    let admin = viewer.is_admin();
    // Old links used an inclusive UTC timestamp alone.
    let before = before.map(|at| {
        if at.contains('/') {
            at.to_owned()
        } else {
            format!("{at}~")
        }
    });
    let user = search.user.trim();
    let uploader = search.uploader.trim();
    let rows = sqlx::query_as::<_, Row>(EVENTS)
        .bind(REDSTONEDB)
        .bind(kind)
        .bind(admin)
        .bind(viewer.id)
        .bind(user)
        .bind(uploader)
        .bind(&search.from)
        .bind(&search.to)
        .bind(before)
        .bind(fetch)
        .fetch_all(db)
        .await?;
    let limit = usize::try_from(limit).unwrap_or_default();
    let total = rows
        .first()
        .and_then(|row| usize::try_from(row.total).ok())
        .unwrap_or_default();
    let older = rows.get(limit).map(|row| row.cursor.clone());
    let events = rows
        .into_iter()
        .take(limit)
        .filter_map(Row::event)
        .collect();
    Ok(Page {
        events,
        older,
        total,
    })
}

/// Keeps `user`'s edit of build `id`, which made `changes`; an edit that
/// changed nothing is not kept.
pub async fn log_edit<'e, E: SqliteExecutor<'e>>(
    db: E,
    id: &str,
    user: Uuid,
    changes: &[Change],
) -> Result<Option<i64>, sqlx::Error> {
    if changes.is_empty() {
        return Ok(None);
    }
    let changes =
        serde_json::to_string(changes).expect("a list of changes is JSON");
    sqlx::query_scalar(
        "INSERT INTO edit (build_id, user_id, changes) VALUES (?, ?, ?) RETURNING id",
    )
    .bind(id)
    .bind(user)
    .bind(changes)
    .fetch_optional(db)
    .await
}

/// The build edit `id` was of and the details it changed; `None` for an
/// edit not in the log.
pub async fn edit(
    db: &SqlitePool,
    id: i64,
) -> Result<Option<(String, Vec<Change>)>, sqlx::Error> {
    let row =
        sqlx::query!("SELECT build_id, changes FROM edit WHERE id = ?", id)
            .fetch_optional(db)
            .await?;
    Ok(row.map(|row| {
        let changes = serde_json::from_str(&row.changes).unwrap_or_default();
        (row.build_id, changes)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_is_found_by_its_name() {
        for filter in Filter::ALL {
            assert_eq!(Filter::named(filter.name()), filter);
        }
        assert_eq!(Filter::named("nonsense"), Filter::All);
    }
}
