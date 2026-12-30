//! Maintenance access to public builds. Only these routes accept the key.
//! It never signs in a user or authorizes a request to a page.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use subtle::ConstantTimeEq as _;

use super::{app_state::AppState, attachment, error::AppError};
use crate::{
    build::{Build, Visibility},
    ingest::results,
    search,
    store::{builds, versions},
};

pub(super) fn routes(key: Option<String>) -> Router<AppState> {
    let Some(key) = key
        .filter(|k| k.len() >= 32 && k.bytes().all(|b| b.is_ascii_graphic()))
    else {
        return Router::new();
    };
    Router::new()
        .route("/api/builds", get(list))
        .route("/api/builds/{id}", get(detail))
        .route("/api/builds/{id}/schem", get(schematic))
        .route("/api/builds/{id}/original", get(original))
        .route("/api/builds/{id}/refresh", post(refresh))
        .route_layer(middleware::from_fn_with_state(
            Arc::<str>::from(key),
            authorize,
        ))
}

async fn authorize(
    State(key): State<Arc<str>>,
    request: Request,
    next: Next,
) -> Response {
    let mut headers = request.headers().get_all(header::AUTHORIZATION).iter();
    let valid = headers
        .next()
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.split_once(' '))
        .is_some_and(|(scheme, token)| {
            scheme.eq_ignore_ascii_case("Bearer")
                && bool::from(key.as_bytes().ct_eq(token.as_bytes()))
        });
    if !valid || headers.next().is_some() {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
        )
            .into_response();
    }
    next.run(request).await
}

#[derive(Deserialize)]
struct Search {
    #[serde(default)]
    q: String,
}

fn summary(s: &Build) -> Value {
    json!({
        "id": s.id,
        "title": s.title(),
        "category": s.category,
        "width": s.specs.width,
        "status": s.status.label(),
        "latency": s.specs.latency,
        "throughput": s.specs.throughput,
    })
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<Search>,
) -> Result<Json<Vec<Value>>, AppError> {
    let all = state.listed.public(&state.db).await?;
    let found = search::matching(&search::parse(&query.q), &all);
    Ok(Json(found.into_iter().map(summary).collect()))
}

async fn public(db: &SqlitePool, id: &str) -> Result<Build, AppError> {
    builds::get(db, id)
        .await?
        .filter(|s| s.entry.visibility == Visibility::Public)
        .ok_or(AppError::NotFound)
}

async fn version(db: &SqlitePool, id: &str) -> Result<i64, AppError> {
    versions::current_size(db, id)
        .await?
        .map(|(number, _)| number)
        .ok_or(AppError::NotFound)
}

async fn detail(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, AppError> {
    let s = public(&state.db, &id).await?;
    let mut info = summary(&s);
    info["version"] = json!(version(&state.db, &id).await?);
    info["filename"] = json!(s.filename());
    info["sha256"] = json!(s.file.sha256);
    info["size"] = json!(s.file.size);
    info["description"] = json!(s.description);
    info["authors"] = json!(s.credits.authors);
    info["unverified"] = json!(s.unverified.as_deref());
    info["report"] = json!(results::current(&state.db, &s).await?);
    Ok(Json(info))
}

async fn schematic(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let s = public(&state.db, &id).await?;
    let data = versions::data(&state.db, &id, version(&state.db, &id).await?)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(attachment(&s.filename(), data))
}

async fn original(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let s = public(&state.db, &id).await?;
    let number = version(&state.db, &id).await?;
    let data = versions::uploaded(&state.db, &id, number)
        .await?
        .ok_or(AppError::NotFound)?;
    let name = s
        .filename()
        .replace(".schem", &format!("_v{number}_uploaded.schem"));
    Ok(attachment(&name, data))
}

async fn refresh(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, AppError> {
    public(&state.db, &id).await?;
    tracing::info!(id, "refreshing a build through the API");
    results::measure(&state.db, &id, true).await?;
    detail(State(state), Path(id)).await
}
