//! Staff review of community reports. Visibility applies to the whole
//! report, including filters, links, and review actions.
use axum::{
    Form, Router,
    extract::{Path, Query, State},
    http::header,
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use maud::{Markup, html};
use serde::Deserialize;

use crate::{
    account::User,
    build::{Build, Visibility},
    store::builds,
    web::{
        self,
        app_state::AppState,
        build::report::{REASONS, evidence_url, reason_label},
        error::AppError,
        extractors::{fixi::Fixi, session::Moderator},
        href,
        moderation::notices,
        ui::{layout::base, page_header, text},
    },
};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/reports", get(queue))
        .route("/reports/{id}", post(review))
}

const STATES: &[(&str, &str)] = &[
    ("open", "Open"),
    ("resolved", "Resolved"),
    ("dismissed", "Dismissed"),
];
const PAGE: i64 = 50;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Filters {
    status: String,
    reason: String,
    reporter: String,
    from: String,
    to: String,
    page: u32,
}

impl Filters {
    fn status(&self) -> &str {
        if self.status.is_empty() {
            "open"
        } else {
            &self.status
        }
    }

    fn validate(&self) -> Result<(), AppError> {
        if !STATES.iter().any(|(s, _)| *s == self.status())
            || !self.reason.is_empty()
                && !REASONS.iter().any(|(key, _)| *key == self.reason)
            || [&self.from, &self.to]
                .into_iter()
                .any(|d| !d.is_empty() && !crate::ingest::details::is_date(d))
            || !self.to.is_empty() && self.to < self.from
        {
            return Err(AppError::BadRequest(
                "Check the report filters and date range.".into(),
            ));
        }
        Ok(())
    }

    fn link(&self, path: &str, page: u32) -> String {
        let mut url = form_urlencoded::Serializer::new(String::new());
        for (key, value) in [
            ("status", self.status()),
            ("reason", &self.reason),
            ("reporter", self.reporter.trim()),
            ("from", &self.from),
            ("to", &self.to),
        ] {
            if !(value.is_empty() || key == "status" && value == "open") {
                url.append_pair(key, value);
            }
        }
        if page > 0 {
            url.append_pair("page", &page.to_string());
        }
        let q = url.finish();
        if q.is_empty() {
            path.into()
        } else {
            format!("{path}?{q}")
        }
    }
}

#[derive(sqlx::FromRow)]
struct Report {
    id: i64,
    build_id: String,
    reporter: Option<String>,
    reason: String,
    details: String,
    evidence: Option<String>,
    created_at: String,
    reviewer: Option<String>,
    reviewed_at: Option<String>,
    message: Option<String>,
    total: i64,
}

async fn queue(
    State(state): State<AppState>,
    Moderator(staff): Moderator,
    Fixi(fixi): Fixi,
    Query(filters): Query<Filters>,
) -> Result<Response, AppError> {
    filters.validate()?;
    show(&state, &staff, &filters, fixi).await
}

#[derive(Deserialize)]
struct Decision {
    status: String,
    #[serde(default)]
    message: String,
}

async fn review(
    State(state): State<AppState>,
    Moderator(staff): Moderator,
    Fixi(fixi): Fixi,
    Path(id): Path<i64>,
    Query(filters): Query<Filters>,
    Form(decision): Form<Decision>,
) -> Result<Response, AppError> {
    filters.validate()?;
    if !matches!(decision.status.as_str(), "resolved" | "dismissed") {
        return Err(AppError::BadRequest("Choose Resolve or Dismiss.".into()));
    }
    // If somebody hid the build or reviewed this first, never overwrite it.
    let updated = sqlx::query(
        "UPDATE build_report SET status=?, message=?, reviewed_by=?, reviewed_at=strftime('%Y-%m-%dT%H:%M:%SZ','now')
        WHERE id=? AND status='open' AND EXISTS (
        SELECT 1 FROM build b WHERE b.id=build_report.build_id
        AND (? OR (b.visibility='public' AND b.deleted_at IS NULL)))")
        .bind(&decision.status)
        .bind(notices::reason(&decision.message))
        .bind(staff.id)
        .bind(id)
        .bind(staff.is_admin())
        .execute(&state.db).await?;
    if updated.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    if !fixi {
        return Ok(Redirect::to(&filters.link("/reports", filters.page))
            .into_response());
    }
    let response = show(&state, &staff, &filters, true).await?;
    Ok((
        [(
            "FX-Notice",
            web::notice(&format!("Report {}.", decision.status)),
        )],
        response,
    )
        .into_response())
}

async fn show(
    state: &AppState,
    staff: &User,
    filters: &Filters,
    fixi: bool,
) -> Result<Response, AppError> {
    let reports = sqlx::query_as::<_, Report>(
        "SELECT r.id,r.build_id,u.username reporter,r.reason,r.details,r.evidence,r.created_at,
        reviewer.username reviewer,r.reviewed_at,r.message,count(*) OVER () total
        FROM build_report r JOIN build b ON b.id=r.build_id
        LEFT JOIN user u ON u.id=r.reporter
        LEFT JOIN user reviewer ON reviewer.id=r.reviewed_by
        WHERE (?1 OR (b.visibility='public' AND b.deleted_at IS NULL))
        AND r.status=?2 AND (?3='' OR r.reason=?3)
        AND (?4='' OR u.username=?4 COLLATE NOCASE)
        AND r.created_at>=?5 AND (?6='' OR substr(r.created_at,1,10)<=?6)
        ORDER BY max(r.id) OVER (PARTITION BY r.build_id) DESC,r.id DESC
        LIMIT ?7 OFFSET ?8")
        .bind(staff.is_admin())
        .bind(filters.status())
        .bind(&filters.reason)
        .bind(filters.reporter.trim())
        .bind(&filters.from)
        .bind(&filters.to)
        .bind(PAGE)
        .bind(i64::from(filters.page)*PAGE)
        .fetch_all(&state.db).await?;
    if reports.is_empty() && filters.page > 0 {
        return Ok(Redirect::to(&filters.link("/reports", 0)).into_response());
    }
    let mut ids: Vec<_> = reports.iter().map(|r| r.build_id.as_str()).collect();
    ids.dedup();
    let builds = builds::get_many_with_deleted(&state.db, &ids).await?;
    let panel = panel(staff, filters, &reports, &builds);
    let cache = [(header::CACHE_CONTROL, "private, no-store")];
    if fixi {
        return Ok((
            cache,
            [("FX-Replace-Url", filters.link("/reports", filters.page))],
            panel,
        )
            .into_response());
    }
    Ok((
        cache,
        base(Some(staff), "Build reports", "/reports", &panel),
    )
        .into_response())
}

fn panel(
    staff: &User,
    f: &Filters,
    reports: &[Report],
    builds: &[Build],
) -> Markup {
    let total = reports.first().map_or(0, |r| r.total);
    html! {
        div id="reports" {
            (page_header("Build reports","Review community reports. Resolving or dismissing a report leaves the build unchanged.",""))
            div class="mb-5 flex flex-wrap items-end gap-3" {
                form method="get" action="/reports" fx-action="/reports" fx-target="#reports" class="contents" {
                    label class="field" { span {"Status"} select class="input" name="status" {
                        @for &(key,name) in STATES { option value=(key) selected[key==f.status()] { (name) } }
                    }}
                    label class="field" { span {"Reason"} select class="input" name="reason" {
                        option value="" { "All reasons" }
                        @for &(key,name) in REASONS { option value=(key) selected[key==f.reason] { (name) } }
                    }}
                    label class="field" { span {"Reported by"} input class="input" name="reporter" type="search" value=(f.reporter) placeholder="Username"; }
                    label class="field" { span {"From (UTC)"} input class="input" name="from" type="date" value=(f.from); }
                    label class="field" { span {"Through (UTC)"} input class="input" name="to" type="date" value=(f.to); }
                    button type="submit" class="btn btn-primary" { "Filter" }
                }
                a class="btn btn-quiet" href="/reports" fx-action="/reports" fx-target="#reports" { "Clear filters" }
            }
            p role="status" class="mb-4 text-muted" {
                @if total == 0 { "No matching reports." } @else { (total) @if total == 1 {" matching report"} @else {" matching reports"} }
            }
            @for group in reports.chunk_by(|a, b| a.build_id == b.build_id) {
                @if let Some(build) = builds.iter().find(|b| b.id == group[0].build_id)
                    && (staff.is_admin() || (!build.entry.deleted && build.entry.visibility == Visibility::Public)) {
                    (group_view(build, group, f))
                }
            }
            @if f.page > 0 { @let url=f.link("/reports",f.page-1); a class="btn btn-quiet" href=(url) fx-action=(url) fx-target="#reports" { "Previous" } }
            @if (i64::from(f.page) + 1) * PAGE < total { @let url=f.link("/reports",f.page+1); a class="btn btn-quiet" href=(url) fx-action=(url) fx-target="#reports" { "Next" } }
        }
    }
}

fn group_view(build: &Build, reports: &[Report], f: &Filters) -> Markup {
    let path = href::build(&build.id);
    html! {
        section class="mb-5 rounded-overlay border border-line bg-raised p-4 shadow-sm" {
            div class="flex flex-wrap items-center gap-3" {
                h2 class="mr-auto text-section font-semibold" {
                    @if build.entry.deleted { (build.title()) " (deleted)" }
                    @else { a href=(path) { (build.title()) } }
                }
                @if build.entry.deleted {
                    a href="/log?show=deletions" { "Review deletions" }
                } @else {
                    @if build.entry.visibility != Visibility::Public { (build.entry.visibility.label()) }
                    a class="btn btn-quiet" href={ (path) "/edit" } { "Edit build" }
                }
            }
            @if let Some(user)=&build.entry.uploader {
                p class="text-muted" { "Uploaded by " a href=(href::user(user)) { (user) } }
            }
            @for r in reports {
                div class="mt-3 border-t border-line pt-3" {
                    p { strong { (reason_label(&r.reason)) } " · "
                        @if let Some(user)=&r.reporter { a href=(href::user(user)) { (user) } } @else { "Former user" }
                        " · " (text::long_date(text::day(&r.created_at))) " " (r.created_at.get(11..16).unwrap_or_default()) " UTC"
                    }
                    p class="my-2 whitespace-pre-wrap break-words" { (r.details) }
                    @if let Some(url)=r.evidence.as_deref().and_then(evidence_url) {
                        p class="mb-2 break-words" { a href=(url.as_str()) target="_blank" rel="noreferrer noopener" { "Evidence · " (url.host_str().unwrap_or_default()) } }
                    }
                    @if let Some(at)=&r.reviewed_at {
                        p class="text-muted" { "Reviewed by " (r.reviewer.as_deref().unwrap_or("former user")) " · " (at) }
                        @if let Some(message)=&r.message { p class="mt-1 whitespace-pre-wrap break-words" { (message) } }
                    } @else {
                        @let action=f.link(&format!("/reports/{}",r.id),f.page);
                        form method="post" action=(action) fx-action=(action) fx-method="post" fx-target="#reports" class="flex flex-wrap items-end gap-2" {
                            label class="field basis-full" {
                                span { "Message " span class="font-normal text-muted" { "(optional)" } }
                                textarea name="message" rows="2" maxlength=(notices::MAX_REASON) class="input py-2 leading-prose" {}
                                span class="message" { "Shown to staff here and in the moderation log." }
                            }
                            button type="submit" name="status" value="resolved" class="btn btn-primary" { "Resolve" }
                            button type="submit" name="status" value="dismissed" class="btn btn-quiet" { "Dismiss" }
                        }
                    }
                }
            }
        }
    }
}
