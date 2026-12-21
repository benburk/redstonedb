//! The About pages: what the site is, how it recognizes builds, what to
//! submit, how to ask for many builds at once, and the work it is built on.

mod guidelines;
mod scraping;
pub(crate) mod view;

use axum::{Router, response::IntoResponse, routing::get};

use crate::{account::User, web::app_state::AppState};

/// The About pages.
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/about", get(about))
        .route("/about/guidelines", get(submission_guidelines))
        .route("/about/recognized", get(recognized))
        .route("/about/scraping", get(scraping_guidelines))
        .route("/about/credits", get(credits))
}

pub async fn about(user_opt: Option<User>) -> impl IntoResponse {
    view::about(user_opt.as_ref())
}

/// What to submit and how to report a problem with a submission.
async fn submission_guidelines(user_opt: Option<User>) -> impl IntoResponse {
    guidelines::page(user_opt.as_ref())
}

/// What the site asks of anyone after many of its builds.
async fn scraping_guidelines(user_opt: Option<User>) -> impl IntoResponse {
    scraping::page(user_opt.as_ref())
}

/// How builds are recognized: each category's input and output contract,
/// and how stacking is found.
pub async fn recognized(user_opt: Option<User>) -> impl IntoResponse {
    view::recognized(user_opt.as_ref())
}

/// The open-source work the site is built on, and its licenses.
pub async fn credits(user_opt: Option<User>) -> impl IntoResponse {
    view::credits(user_opt.as_ref())
}
