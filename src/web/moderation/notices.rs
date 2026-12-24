//! The account's private moderation inbox and the reason field staff use.

use axum::{
    Form,
    extract::{Query, State},
    http::header,
    response::{IntoResponse, Redirect, Response},
};
use maud::{Markup, html};
use serde::Deserialize;

use crate::{
    store::notices::{self, Notice},
    web::{
        app_state::AppState,
        error::AppError,
        extractors::session::SignedIn,
        ui::{PAGE_TITLE, layout::base},
    },
};

pub(crate) const MAX_REASON: usize = 500;
const PAGE: i64 = 30;

#[derive(Deserialize)]
pub(crate) struct Reason {
    #[serde(default)]
    pub reason: String,
}

pub(crate) fn reason(raw: &str) -> Option<&str> {
    let raw = raw.trim();
    let end = raw
        .char_indices()
        .nth(MAX_REASON)
        .map_or(raw.len(), |(i, _)| i);
    (!raw.is_empty()).then(|| raw[..end].trim_end())
}

pub(crate) fn reason_field(
    name: &str,
    form: Option<&str>,
    value: &str,
) -> Markup {
    html! {
        label class="field" {
            span { "Moderation reason " span class="font-normal text-muted" { "(optional)" } }
            textarea name=(name) form=[form] rows="2" maxlength=(MAX_REASON)
                class="input py-2 leading-prose" { (value) }
            span class="message" { "Shared with affected uploaders." }
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct Inbox {
    before: Option<i64>,
}

pub(crate) async fn show(
    State(state): State<AppState>,
    SignedIn(user): SignedIn,
    Query(query): Query<Inbox>,
) -> Result<Response, AppError> {
    let notices =
        notices::inbox(&state.db, user.id, query.before, PAGE + 1).await?;
    let page = usize::try_from(PAGE).expect("page size is positive");
    let older = notices.len() > page;
    let content = html! {
        div class="mx-auto max-w-form" {
            h1 class=(PAGE_TITLE) { "Notices" }
            @if let Some(first) = notices.first() {
                @if query.before.is_none() && user.unread_notices {
                    form method="post" action="/notices/read" class="mt-3" {
                        input type="hidden" name="through" value=(first.id);
                        button type="submit" class="btn btn-quiet" { "Mark all as read" }
                    }
                }
                ul class="mt-4" {
                    @for notice in notices.iter().take(page) {
                        (row(notice))
                    }
                }
            } @else {
                p class="mt-3 text-muted" { "You have no notices on this page." }
            }
            nav aria-label="Notice pages" class="mt-4 flex gap-4" {
                @if query.before.is_some() {
                    a href="/notices" { "Newest notices" }
                }
                @if older {
                    a href={ "/notices?before=" (notices[page - 1].id) } { "Older notices" }
                }
            }
        }
    };
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        base(Some(&user), "Notices", "/notices", &content),
    )
        .into_response())
}

#[derive(Deserialize)]
pub(crate) struct Read {
    through: i64,
}

pub(crate) async fn mark_read(
    State(state): State<AppState>,
    SignedIn(user): SignedIn,
    Form(form): Form<Read>,
) -> Result<Redirect, AppError> {
    notices::mark_read(&state.db, user.id, form.through).await?;
    Ok(Redirect::to("/notices"))
}

fn row(notice: &Notice) -> Markup {
    let title = notice.build_title.as_deref().unwrap_or("Your build");
    let summary = match notice.kind.as_str() {
        "visibility" => format!(
            "Staff set {title} to {}.",
            notice
                .visibility
                .map_or("a different visibility", |v| v.label())
        ),
        "delete" => format!("Staff removed {title}."),
        "restore" => format!("Staff restored {title}."),
        "release" => format!("You can change the visibility of {title} again."),
        "restrict_uploads" => "Staff restricted your upload access.".to_owned(),
        "restore_uploads" => "Staff restored your upload access.".to_owned(),
        "many_builds" => "An account is taking many builds.".to_owned(),
        _ => "Moderation notice".to_owned(),
    };
    html! {
        li class="flex flex-col gap-1 border-b border-line py-3" {
            p class="font-semibold" {
                (summary)
                @if notice.unread {
                    span class="ml-2 text-meta text-brand" { "Unread" }
                }
            }
            div class="flex flex-wrap gap-x-3 text-meta text-muted" {
                time datetime=(notice.at) { (notice.at.replace('T', " ").replace('Z', " UTC")) }
                @if let Some(username) = &notice.about {
                    a href=(crate::web::href::user(username)) { "View account" }
                }
                @if let Some(id) = &notice.build_id {
                    @if notice.available {
                        a href=(crate::web::href::build(id)) { "View build" }
                    } @else {
                        span { "Build ID " (id) }
                    }
                }
            }
            @if let Some(reason) = &notice.reason {
                p class="whitespace-pre-wrap break-words" { (reason) }
            }
        }
    }
}
