//! Finding builds: the home page and its listing, and the search for
//! builds like a file.

mod bulk;
pub(crate) mod home_view;
pub(crate) mod list;
pub(crate) mod list_view;
pub(crate) mod open;
pub(crate) mod query;
mod selection_view;
pub(crate) mod similar;
pub(crate) mod similar_view;

use axum::{
    Router,
    http::Uri,
    response::Redirect,
    routing::{get, post},
};

use crate::web::app_state::AppState;

/// The home page, the listing, and the search for builds like a file.
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list::home).post(picked))
        .route("/builds", get(list::list).post(picked))
        .route("/builds/{category}", get(list::category).post(picked))
        .route("/builds/edit", post(bulk::edit))
        .route("/similar", get(similar::form).post(similar::search))
}

/// Leads to the list a choice was sent to. A list's choices are buttons
/// that post to the address of the list they lead to, so that address is
/// no link for a crawler to follow; see [`crate::web::ui::pick`].
pub(crate) async fn picked(to: Uri) -> Redirect {
    Redirect::to(to.path_and_query().map_or("/", |to| to.as_str()))
}
