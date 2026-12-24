//! Intake for reports on public builds.

use axum::{
    Form,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use reqwest::Url;
use serde::Deserialize;
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::web::{
    app_state::AppState,
    build::report_view,
    error::AppError,
    extractors::{fixi::Fixi, session::SignedIn},
    href, notice,
};

pub(crate) const REASONS: &[(&str, &str)] = &[
    ("generated", "Generated output or AI"),
    ("credit", "Incorrect credit"),
    ("content", "Inappropriate content"),
    ("metadata", "Incorrect metadata"),
    ("evaluation", "Incorrect automatic evaluation"),
    ("duplicate", "Duplicate"),
    ("other", "Other"),
];

/// What the reason kept as `key` is called.
pub(crate) fn reason_label(key: &str) -> &'static str {
    REASONS
        .iter()
        .find(|(k, _)| *k == key)
        .map_or("Other", |(_, label)| label)
}

pub(super) const DETAILS_LIMIT: usize = 2000;
pub(super) const EVIDENCE_LIMIT: usize = 2048;
const DAILY_LIMIT: i64 = 5;

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Fields {
    pub reason: String,
    pub details: String,
    pub evidence: String,
}

impl Fields {
    fn validate(&self) -> Result<Option<Url>, &'static str> {
        if !REASONS.iter().any(|(key, _)| *key == self.reason) {
            return Err("Choose a reason for the report.");
        }
        let details = self.details.trim();
        if details.is_empty() || details.encode_utf16().count() > DETAILS_LIMIT
        {
            return Err("Enter an explanation of up to 2,000 characters.");
        }
        if details
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return Err("Remove unsupported characters from the explanation.");
        }
        let evidence = self.evidence.trim();
        if evidence.is_empty() {
            return Ok(None);
        }
        evidence_url(evidence)
            .map(Some)
            .ok_or("Enter a complete HTTPS or HTTP evidence URL without sign-in credentials, or leave it blank.")
    }
}

/// Parses a link a reviewer may choose to open. Nothing fetches it here.
pub(crate) fn evidence_url(value: &str) -> Option<Url> {
    if value.encode_utf16().count() > EVIDENCE_LIMIT
        || value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return None;
    }
    let (scheme, rest) = value.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("https")
        || scheme.eq_ignore_ascii_case("http"))
        || rest.starts_with('/')
    {
        return None;
    }
    let url = Url::parse(value).ok()?;
    (url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.as_str().len() <= EVIDENCE_LIMIT)
        .then_some(url)
}

enum Submission {
    Sent,
    Duplicate,
    Invalid(&'static str),
    Limited,
}

/// Availability, deduplication, and the rate limit are checked in the
/// same transaction as the insert so concurrent requests agree.
async fn record(
    db: &SqlitePool,
    id: &str,
    reporter: Uuid,
    fields: &Fields,
) -> Result<Submission, AppError> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let public: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM build
            WHERE id = ? AND visibility = 'public' AND deleted_at IS NULL)",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if !public {
        return Err(AppError::NotFound);
    }
    let evidence = match fields.validate() {
        Ok(evidence) => evidence,
        Err(message) => return Ok(Submission::Invalid(message)),
    };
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
    .bind(&fields.reason)
    .bind(fields.details.trim())
    .bind(evidence.as_ref().map(Url::as_str))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Submission::Sent)
}

pub(super) async fn submit(
    Path(id): Path<String>,
    State(state): State<AppState>,
    SignedIn(user): SignedIn,
    Fixi(fixi): Fixi,
    headers: HeaderMap,
    Form(fields): Form<Fields>,
) -> Result<Response, AppError> {
    if headers
        .get("sec-fetch-site")
        .is_some_and(|site| site == "cross-site" || site == "same-site")
    {
        return Err(AppError::Forbidden);
    }
    let (status, message) =
        match record(&state.db, &id, user.id, &fields).await? {
            Submission::Sent => (
                StatusCode::OK,
                "Report submitted. A moderator will review it.",
            ),
            Submission::Duplicate => (
                StatusCode::OK,
                "You already have an open report for this build.",
            ),
            Submission::Invalid(message) => {
                (StatusCode::UNPROCESSABLE_ENTITY, message)
            }
            Submission::Limited => (
                StatusCode::TOO_MANY_REQUESTS,
                "You can send up to five reports in 24 hours. Try again later.",
            ),
        };
    let response = if fixi {
        if status.is_success() {
            (StatusCode::NO_CONTENT, [("FX-Notice", notice(message))])
                .into_response()
        } else {
            report_view::error(message).into_response()
        }
    } else {
        let path = href::build(&id);
        let retry = (!status.is_success()).then_some(&fields);
        (status, report_view::page(&user, &path, message, retry))
            .into_response()
    };
    Ok(([(header::CACHE_CONTROL, "private, no-store")], response)
        .into_response())
}
