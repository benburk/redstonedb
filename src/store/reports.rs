//! Reports on builds: sending one, and staff listing and reviewing them.

use sqlx::{SqliteExecutor, SqlitePool};
use uuid::Uuid;

use crate::account::User;

/// How many reports an account may send in 24 hours.
const DAILY_LIMIT: i64 = 5;

/// A report to send, its fields already checked.
pub struct NewReport<'a> {
    pub reason: &'a str,
    pub details: &'a str,
    pub evidence: Option<&'a str>,
}

/// What came of sending a report.
pub enum Submission {
    Sent,
    /// The account already has an open report on the build.
    Duplicate,
    /// The account sent `DAILY_LIMIT` reports in the last 24 hours.
    Limited,
    /// The build isn't public, or doesn't exist.
    NotPublic,
}

/// Whether build `id` can be reported, as only a public one can.
pub async fn reportable(
    db: impl SqliteExecutor<'_>,
    id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM build
            WHERE id = ? AND visibility = 'public' AND deleted_at IS NULL)",
    )
    .bind(id)
    .fetch_one(db)
    .await
}

/// Sends `report` on build `id`. Availability, deduplication, and the rate
/// limit are checked in the same transaction as the insert so concurrent
/// requests agree.
pub async fn submit(
    db: &SqlitePool,
    id: &str,
    reporter: Uuid,
    report: &NewReport<'_>,
) -> Result<Submission, sqlx::Error> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    if !reportable(&mut *tx, id).await? {
        return Ok(Submission::NotPublic);
    }
    let duplicate: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM build_report
            WHERE build_id = ? AND reporter = ? AND status = 'open')",
    )
    .bind(id)
    .bind(reporter)
    .fetch_one(&mut *tx)
    .await?;
    if duplicate {
        return Ok(Submission::Duplicate);
    }
    let recent: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM build_report WHERE reporter = ?
            AND created_at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')",
    )
    .bind(reporter)
    .fetch_one(&mut *tx)
    .await?;
    if recent >= DAILY_LIMIT {
        return Ok(Submission::Limited);
    }
    sqlx::query(
        "INSERT INTO build_report (build_id, reporter, reason, details, evidence)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(reporter)
    .bind(report.reason)
    .bind(report.details)
    .bind(report.evidence)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Submission::Sent)
}

/// A report as staff see it.
#[derive(sqlx::FromRow)]
pub struct Report {
    pub id: i64,
    pub build_id: String,
    pub reporter: Option<String>,
    pub reason: String,
    pub details: String,
    pub evidence: Option<String>,
    pub created_at: String,
    pub reviewer: Option<String>,
    pub reviewed_at: Option<String>,
    pub message: Option<String>,
    /// How many reports match the search, on every page.
    pub total: i64,
}

/// Which reports to list. Every field but the status may be empty, to
/// match any.
pub struct Search<'a> {
    pub status: &'a str,
    pub reason: &'a str,
    pub reporter: &'a str,
    /// The first and last day to list, as YYYY-MM-DD.
    pub from: &'a str,
    pub to: &'a str,
}

/// Page `page` of the reports `search` matches that `staff` may see, `size`
/// to a page: newest first, with each build's together.
pub async fn page(
    db: &SqlitePool,
    staff: &User,
    search: &Search<'_>,
    page: u32,
    size: i64,
) -> Result<Vec<Report>, sqlx::Error> {
    sqlx::query_as(
        "SELECT r.id, r.build_id, u.username reporter, r.reason, r.details,
                r.evidence, r.created_at, reviewer.username reviewer,
                r.reviewed_at, r.message, count(*) OVER () total
         FROM build_report r JOIN build b ON b.id = r.build_id
         LEFT JOIN user u ON u.id = r.reporter
         LEFT JOIN user reviewer ON reviewer.id = r.reviewed_by
         WHERE (?1 OR (b.visibility = 'public' AND b.deleted_at IS NULL))
           AND r.status = ?2 AND (?3 = '' OR r.reason = ?3)
           AND (?4 = '' OR u.username = ?4 COLLATE NOCASE)
           AND r.created_at >= ?5
           AND (?6 = '' OR substr(r.created_at, 1, 10) <= ?6)
         ORDER BY max(r.id) OVER (PARTITION BY r.build_id) DESC, r.id DESC
         LIMIT ?7 OFFSET ?8",
    )
    .bind(staff.is_admin())
    .bind(search.status)
    .bind(search.reason)
    .bind(search.reporter)
    .bind(search.from)
    .bind(search.to)
    .bind(size)
    .bind(i64::from(page) * size)
    .fetch_all(db)
    .await
}

/// Closes open report `id` as `status`, by `staff`; false, changing
/// nothing, if someone reviewed it first or `staff` may not see its build.
pub async fn review(
    db: &SqlitePool,
    staff: &User,
    id: i64,
    status: &str,
    message: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let updated = sqlx::query(
        "UPDATE build_report
         SET status = ?, message = ?, reviewed_by = ?,
             reviewed_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ? AND status = 'open' AND EXISTS (
             SELECT 1 FROM build b WHERE b.id = build_report.build_id
             AND (? OR (b.visibility = 'public' AND b.deleted_at IS NULL)))",
    )
    .bind(status)
    .bind(message)
    .bind(staff.id)
    .bind(id)
    .bind(staff.is_admin())
    .execute(db)
    .await?;
    Ok(updated.rows_affected() != 0)
}
