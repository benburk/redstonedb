//! Edits to the builds selected on a listing.

use axum::{
    extract::{RawForm, State},
    response::{IntoResponse, Redirect, Response},
};

use crate::{
    account::{self, User},
    build::{Build, Change, Visibility},
    store::{
        activity, builds,
        notices::{self, BuildAction},
    },
    web::{
        app_state::AppState,
        browse::query::HomeQuery,
        error::AppError,
        extractors::{fixi::Fixi, session::SignedIn},
        moderation::notices::reason,
    },
};

pub(super) const MAX_EDITS: usize = 100;

enum Edit {
    Visibility(Visibility),
    Delete,
}

/// Changes visibility or deletes the selected builds in a single transaction,
/// with the same permissions and moderation log as an edit of one build.
pub(super) async fn edit(
    State(state): State<AppState>,
    SignedIn(by): SignedIn,
    Fixi(fixi): Fixi,
    RawForm(body): RawForm,
) -> Result<Response, AppError> {
    let mut ids = Vec::new();
    let mut action = None;
    let mut visibility = None;
    let mut delete_reason = None;
    let mut visibility_reason = None;
    let mut shared_reason = None;
    let mut next = HomeQuery::default();
    for (name, value) in form_urlencoded::parse(&body) {
        match name.as_ref() {
            "id" => ids.push(value),
            "action" => action = Some(value),
            "visibility" => visibility = Visibility::parse(&value),
            "reason" => shared_reason = Some(value),
            "delete_reason" => delete_reason = Some(value),
            "visibility_reason" => visibility_reason = Some(value),
            "next" => {
                if let Some((_, query)) = value.split_once('?') {
                    next = HomeQuery::parse(query);
                }
            }
            _ => {}
        }
    }
    let action = match action.as_deref() {
        Some("visibility") => visibility.map(Edit::Visibility),
        Some("delete") => Some(Edit::Delete),
        _ => None,
    }
    .ok_or_else(|| AppError::BadRequest("Choose a bulk action.".to_owned()))?;
    let supplied_reason = match action {
        Edit::Visibility(_) => visibility_reason,
        Edit::Delete => delete_reason,
    }
    .or(shared_reason);
    let reason = supplied_reason.as_deref().and_then(reason);
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Err(AppError::BadRequest(
            "Select at least one build.".to_owned(),
        ));
    }
    if ids.len() > MAX_EDITS {
        return Err(AppError::BadRequest(format!(
            "Select up to {MAX_EDITS} builds to edit at once."
        )));
    }
    let ids: Vec<&str> = ids.iter().map(AsRef::as_ref).collect();

    // Hold the write lock across the permission checks, the changes, and their
    // logs, so a concurrent edit or delete cannot change what was checked.
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let by = User::get_by_id(&mut *tx, by.id)
        .await?
        .ok_or(AppError::SignedOut)?;
    let selected = builds::get_many_in(&mut tx, &ids).await?;
    if selected.len() != ids.len()
        || selected.iter().any(|s| !account::can_view(Some(&by), s))
    {
        return Err(AppError::NotFound);
    }
    if selected.iter().any(|s| match action {
        Edit::Visibility(to) => !by.may_set_visibility(s, to),
        Edit::Delete => !by.may_delete(s),
    }) {
        return Err(AppError::Forbidden);
    }
    let mut changed = 0;
    for s in selected {
        match action {
            Edit::Visibility(to) if s.entry.visibility != to => {
                changed += 1;
                change_visibility(&mut tx, &by, &s, to, reason).await?;
            }
            Edit::Delete => {
                notices::delete_build(&mut tx, &by, &s, reason).await?;
            }
            Edit::Visibility(_) => {}
        }
    }
    tx.commit().await?;
    if fixi && let Edit::Visibility(to) = action {
        let response =
            super::list::listing(&state, next, true, Some(&by)).await?;
        let message = if changed == 0 {
            format!("Already {}", to.label())
        } else {
            format!(
                "Set {} to {}.",
                crate::web::ui::text::count(changed, "build"),
                to.label()
            )
        };
        return Ok(([("FX-Notice", crate::web::notice(&message))], response)
            .into_response());
    }
    Ok(Redirect::to(&next.href()).into_response())
}

async fn change_visibility(
    db: &mut sqlx::SqliteConnection,
    by: &User,
    s: &Build,
    to: Visibility,
    reason: Option<&str>,
) -> Result<(), AppError> {
    builds::set_visibility(&mut *db, &s.id, to).await?;
    let change = Change {
        detail: "visibility".to_owned(),
        from: Some(s.entry.visibility.name().to_owned()),
        to: Some(to.name().to_owned()),
    };
    if let Some(edit) =
        activity::log_edit(&mut *db, &s.id, by.id, &[change]).await?
    {
        notices::record_build(
            db,
            by,
            s,
            BuildAction::Visibility { to, edit },
            reason,
        )
        .await?;
    }
    Ok(())
}
