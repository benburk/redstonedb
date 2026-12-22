//! The one error type handlers answer with.

use axum::{
    http::{StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use tracing::error;

use crate::store::quota::{Spent, Way};

/// Why a request got no ordinary answer. Handlers return it with `?`; a
/// refusal a person can fix, such as a bad form field, is no error here but
/// a message on the page they sent it from.
#[derive(Debug)]
pub enum AppError {
    /// Something broke on the server. The details go to the log, never to
    /// the visitor.
    Internal(anyhow::Error),
    /// No such build, version, account, or page.
    NotFound,
    /// Signed in, but not allowed to do this.
    Forbidden,
    /// The account's upload access was restricted by staff.
    UploadRestricted,
    /// Not signed in, for something that needs an account: off to the
    /// login page.
    SignedOut,
    /// Not signed in, for a build's file in 3D, which a script fetches, not
    /// a person: a 403 saying so, as a login page would tell it nothing.
    ViewerSignedOut,
    /// A request no page of the site sends, with a sentence saying what is
    /// wrong with it.
    BadRequest(String),
    /// Past an allowance of [`crate::web::limit`], with how long until
    /// there is room again.
    TooManyRequests(std::time::Duration),
    /// Past the account's quota of builds: a page for a download, which a
    /// person clicked, and the sentences alone for the 3D viewer to show.
    QuotaSpent(Spent),
}

/// Which page a 404, 403, or 429 answer still needs. The page shows the header
/// for whoever is viewing it, which only the request can say, so
/// `web::error_pages` fills it in.
#[derive(Clone, Copy)]
pub enum ErrorPage {
    NotFound,
    Forbidden,
    UploadRestricted,
    QuotaSpent(Spent),
}

impl<E: Into<anyhow::Error>> From<E> for AppError {
    fn from(err: E) -> Self {
        let err = err.into();
        if err.chain().any(|cause| {
            matches!(cause.downcast_ref::<sqlx::Error>(),
                Some(sqlx::Error::Database(db)) if db.message() == "upload restricted")
        }) {
            return AppError::UploadRestricted;
        }
        AppError::Internal(err)
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let page = |status: StatusCode, page: ErrorPage| {
            let mut response = status.into_response();
            response.extensions_mut().insert(page);
            response
        };
        match self {
            AppError::Internal(err) => {
                error!("internal server error: {err:#}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Something went wrong on the server.",
                )
                    .into_response()
            }
            AppError::NotFound => {
                page(StatusCode::NOT_FOUND, ErrorPage::NotFound)
            }
            AppError::Forbidden => {
                page(StatusCode::FORBIDDEN, ErrorPage::Forbidden)
            }
            AppError::UploadRestricted => {
                page(StatusCode::FORBIDDEN, ErrorPage::UploadRestricted)
            }
            AppError::SignedOut => {
                Redirect::to("/sessions/new").into_response()
            }
            AppError::ViewerSignedOut => (
                StatusCode::FORBIDDEN,
                "Seeing this build in 3D takes an account. If you want many \
                 of the builds, please don't scrape them: message @embizone \
                 on Discord and ask for a dump. See \
                 https://redstonedb.com/about/scraping",
            )
                .into_response(),
            AppError::BadRequest(why) => {
                (StatusCode::BAD_REQUEST, why).into_response()
            }
            AppError::QuotaSpent(spent) => {
                let mut response = match spent.way {
                    Way::Download => page(
                        StatusCode::TOO_MANY_REQUESTS,
                        ErrorPage::QuotaSpent(spent),
                    ),
                    Way::View => {
                        (StatusCode::TOO_MANY_REQUESTS, spent.message())
                            .into_response()
                    }
                };
                if let Some(wait) = spent.wait {
                    response
                        .headers_mut()
                        .insert(header::RETRY_AFTER, wait.as_secs().into());
                }
                response
            }
            AppError::TooManyRequests(wait) => super::limit::too_many(wait),
        }
    }
}
