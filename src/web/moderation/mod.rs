//! The moderation log, for moderators. Admins can also put back an
//! edit's description or credits, and restore a deleted build.

pub(crate) mod notices;
pub(crate) mod view;

use std::collections::HashMap;

use axum::{
    Form, Router,
    extract::{Path, Query, State},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::{
    account::User,
    build::{Change, Restorable, revertible},
    store::{
        activity::{self, Filter, Search},
        builds,
        notices::{self as notice_store, BuildAction},
        versions,
    },
    web::{
        app_state::AppState,
        error::AppError,
        extractors::{
            fixi::Fixi,
            session::{Admin, Moderator},
        },
        moderation::view::ActivityLog,
    },
};

/// The moderation log, and putting back what it lists.
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/log", get(show))
        .route("/log/edits/{id}/revert", post(revert))
        .route("/log/deletions/{id}/restore", post(restore))
        .route("/log/visibility/{id}/release", post(release_visibility))
}

/// How many events a page of the log shows.
const PAGE: i64 = 100;

/// Which events to show, by the filter's name, and from when.
#[derive(Deserialize)]
pub struct Shown {
    #[serde(default)]
    show: String,
    #[serde(flatten)]
    search: Search,
    /// The newest time to show, as a page's Older link gives it.
    before: Option<String>,
}

impl Shown {
    /// The time the page starts from, if it names one.
    fn before(&self) -> Option<&str> {
        self.before.as_deref().filter(|b| !b.is_empty())
    }
}

/// The log, newest first, filtered to one kind of event when its button
/// is chosen.
pub async fn show(
    State(state): State<AppState>,
    Moderator(viewer): Moderator,
    Fixi(fixi): Fixi,
    Query(shown): Query<Shown>,
) -> Result<Response, AppError> {
    render(&state, &viewer, &shown, "", fixi).await
}

/// What a revert sends: the detail to put back, and the log page it was
/// sent from, to return to.
#[derive(Deserialize)]
pub struct Revert {
    detail: String,
    #[serde(flatten)]
    shown: Shown,
}

/// Puts back a detail as it was before edit `id`, then returns to the log
/// page it was sent from; a refusal shows that page saying why.
pub async fn revert(
    Path(id): Path<i64>,
    State(state): State<AppState>,
    Admin(viewer): Admin,
    Form(form): Form<Revert>,
) -> Result<Response, AppError> {
    match put_back(&state.db, id, &form.detail, &viewer).await? {
        Ok(build) => {
            tracing::info!(
                build,
                edit = id,
                detail = form.detail,
                by = viewer.username,
                "reverted an edit"
            );
            let filter = Filter::named(&form.shown.show);
            let back = view::activity_href(
                &form.shown.search,
                filter,
                form.shown.before(),
            );
            Ok(Redirect::to(&back).into_response())
        }
        Err(message) => {
            render(&state, &viewer, &form.shown, message, false).await
        }
    }
}

/// Restores deleted build `id`, then returns to the log page it was sent
/// from. One whose file was uploaded again since stays deleted, as no two
/// builds on the site hold one file.
pub async fn restore(
    Path(id): Path<String>,
    State(state): State<AppState>,
    Admin(viewer): Admin,
    Form(shown): Form<Shown>,
) -> Result<Response, AppError> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let viewer = current_admin(&mut tx, viewer.id).await?;
    if let Some(other) = versions::held_again(&mut *tx, &id).await? {
        let name = builds::get_in(&mut tx, &other)
            .await?
            .map_or(other, |s| s.title());
        tx.rollback().await?;
        let message = format!("File already on the site as {name}");
        return render(&state, &viewer, &shown, &message, false).await;
    }
    let build = builds::get_with_deleted_in(&mut tx, &id).await?;
    let deletion = builds::hide(&mut tx, &id, viewer.id, false).await?;
    let (Some(build), Some(deletion)) = (build, deletion) else {
        tx.rollback().await?;
        return render(&state, &viewer, &shown, "Build not deleted", false)
            .await;
    };
    notice_store::record_build(
        &mut tx,
        &viewer,
        &build,
        BuildAction::Restore(deletion),
        None,
    )
    .await?;
    tx.commit().await?;
    tracing::info!(id, by = viewer.username, "restored a build");
    let back = view::activity_href(
        &shown.search,
        Filter::named(&shown.show),
        shown.before(),
    );
    Ok(Redirect::to(&back).into_response())
}

/// Returns control of the current visibility setting to the uploader.
async fn release_visibility(
    Path(id): Path<String>,
    State(state): State<AppState>,
    Admin(viewer): Admin,
    Form(form): Form<notices::Reason>,
) -> Result<Redirect, AppError> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let viewer = current_admin(&mut tx, viewer.id).await?;
    let s = builds::get_in(&mut tx, &id)
        .await?
        .ok_or(AppError::NotFound)?;
    let changed = sqlx::query("DELETE FROM visibility_hold WHERE build_id = ?")
        .bind(&id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if changed != 0 {
        notice_store::record_build(
            &mut tx,
            &viewer,
            &s,
            BuildAction::Release,
            notices::reason(&form.reason),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(Redirect::to(&crate::web::href::build(&id)))
}

async fn current_admin(
    db: &mut sqlx::SqliteConnection,
    id: uuid::Uuid,
) -> Result<User, AppError> {
    User::get_by_id(db, id)
        .await?
        .filter(User::is_admin)
        .ok_or(AppError::Forbidden)
}

/// The log page `shown` names, saying `message` if it isn't empty.
async fn render(
    state: &AppState,
    viewer: &User,
    shown: &Shown,
    message: &str,
    fixi: bool,
) -> Result<Response, AppError> {
    let db = &state.db;
    let filter = Filter::named(&shown.show);
    let search = &shown.search;
    if [&search.from, &search.to]
        .into_iter()
        .any(|d| !d.is_empty() && !crate::ingest::details::is_date(d))
    {
        return Err(AppError::BadRequest(
            "Enter dates as YYYY-MM-DD.".to_owned(),
        ));
    }
    if !search.to.is_empty() && search.from > search.to {
        return Err(AppError::BadRequest(
            "The start date must be on or before the end date.".to_owned(),
        ));
    }
    let page = activity::page(db, viewer, filter, search, shown.before(), PAGE)
        .await?;
    let mut users: HashMap<_, _> = User::all(db)
        .await?
        .into_iter()
        .map(|user| (user.id, user))
        .collect();
    // Accounts listed among no others, as RedstoneDB is.
    for id in page.events.iter().filter_map(|e| e.user) {
        if !users.contains_key(&id)
            && let Some(user) = User::get_by_id(db, id).await?
        {
            users.insert(id, user);
        }
    }
    let mut ids: Vec<&str> = page
        .events
        .iter()
        .filter_map(|e| e.schematic.as_deref())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let builds = builds::get_many_with_deleted(db, &ids)
        .await?
        .into_iter()
        .map(|s| (s.id.clone(), s))
        .collect();
    let log = ActivityLog {
        viewer,
        filter,
        search,
        before: shown.before(),
        message,
        page: &page,
        users: &users,
        builds: &builds,
    };
    if fixi {
        let url = view::activity_href(search, filter, shown.before());
        return Ok(
            ([("FX-Replace-Url", url)], view::panel(&log)).into_response()
        );
    }
    Ok(view::activity(&log).into_response())
}

/// Puts back `detail` as it was before edit `edit`, by `by`, keeping that
/// as an edit of its own; the build's id, or a sentence saying why it
/// cannot be put back.
async fn put_back(
    db: &SqlitePool,
    edit: i64,
    detail: &str,
    by: &User,
) -> Result<Result<String, &'static str>, sqlx::Error> {
    let Some((build_id, changes)) = activity::edit(db, edit).await? else {
        return Ok(Err("Edit not in the log"));
    };
    let Some(change) = changes.into_iter().find(|c| c.detail == detail) else {
        return Ok(Err("Edit didn't change that"));
    };
    let Some(restorable) = Restorable::named(detail) else {
        return Ok(Err(
            "Can only restore a description, authors, or contributors",
        ));
    };
    let Some(s) = builds::get(db, &build_id).await? else {
        return Ok(Err("Build no longer exists"));
    };
    if !revertible(&s, &change) {
        return Ok(Err("Changed since that edit"));
    }
    builds::restore(db, &s.id, restorable, change.from.as_deref()).await?;
    let undone = Change {
        detail: change.detail,
        from: change.to,
        to: change.from,
    };
    activity::log_edit(db, &s.id, by.id, &[undone]).await?;
    Ok(Ok(s.id))
}
