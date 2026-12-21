//! A build's page, or the part of it fixi redraws, with its picture, the
//! builds like it, why it is not recognized, favouriting it, and deleting
//! it.

use std::sync::Arc;

use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use axum_extra::headers::{ETag, HeaderMapExt, IfNoneMatch};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::{
    account::{self, User},
    build::{Build, Visibility},
    ingest::{
        jobs,
        prepare::{self, Purpose},
        read::Analysis,
        results, similar,
    },
    interface::problem::{Problem, Rule},
    leaderboard,
    schem::{self, Blocks},
    stack,
    store::{builds, notices, versions},
    thumbnail,
    web::{
        app_state::AppState,
        back, browse,
        build::{
            actions_view,
            detail_view::{self, BuildPage, ColoursShown, FileRead},
            download::{self, Colours},
            info_view,
        },
        error::AppError,
        extractors::{fixi::Fixi, session::SignedIn},
        href,
        leaderboard::people_view,
        moderation::notices::reason,
        ui::cards,
    },
};

/// An isometric picture of the build. Cards link to it with the file's hash
/// in the query, so a changed file gets a new URL. Each file is drawn
/// once, off the async workers, as drawing takes tens of milliseconds.
pub async fn thumbnail(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
    viewer: Option<User>,
    Query(Thumbnail { colours }): Query<Thumbnail>,
) -> Result<Response, AppError> {
    let s = builds::get_viewable(&state.db, &id, viewer.as_ref())
        .await?
        .ok_or(AppError::NotFound)?;
    // A build is drawn as the 3D viewer shows it: in the viewer's palette,
    // if they chose one, and kept apart from others' pictures of it, else
    // in the site's.
    let chosen = match &viewer {
        Some(user) => crate::store::users::palette(&state.db, user.id).await?,
        None => None,
    };
    let data = download::shown(&state.db, &s, chosen.as_ref(), colours).await?;
    // Kept by what is drawn, so a build whose needs are kept later, its
    // file the same, is drawn again in its theme's building blocks.
    let sha256 = schem::sha256(&data);
    // Validate only after checking access and applying the viewer's palette.
    // This identifies the rendering inputs, not the exact encoded bytes.
    let mut cache = HeaderMap::new();
    if s.entry.visibility == Visibility::Public {
        let tag: ETag = format!(r#"W/"{}-{sha256}""#, thumbnail::RENDERER)
            .parse()
            .expect("renderer version and hex digest form a valid tag");
        let unchanged = headers
            .typed_get::<IfNoneMatch>()
            .is_some_and(|condition| !condition.precondition_passes(&tag));
        cache.typed_insert(tag);
        cache.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-cache"),
        );
        if unchanged {
            return Ok((StatusCode::NOT_MODIFIED, cache).into_response());
        }
    }
    let cached = state.thumbnails.lock().unwrap().get(&sha256);
    // From memory, else as drawn before and kept beside the database, else
    // drawn now, fetching the game's files it needs that aren't kept.
    let kept = std::path::Path::new(thumbnail::DRAWN_DIR)
        .join(format!("{}-{sha256}.webp", thumbnail::RENDERER));
    let picture = if let Some(webp) = cached {
        webp
    } else if let Ok(webp) = tokio::fs::read(&kept).await
        && thumbnail::complete(&webp)
    {
        let webp = Bytes::from(webp);
        state
            .thumbnails
            .lock()
            .unwrap()
            .insert(sha256, webp.clone());
        webp
    } else {
        let blocks = Blocks::read(&data)?;
        let renderer = Arc::clone(&state.renderer);
        let webp = tokio::task::spawn_blocking(move || {
            thumbnail::render_with(&blocks, &renderer)
        })
        .await
        .map_err(anyhow::Error::from)??;
        let _ = tokio::fs::create_dir_all(thumbnail::DRAWN_DIR).await;
        // Concurrent requests must never read a partially written picture.
        let temp = kept.with_extension(uuid::Uuid::new_v4().to_string());
        if tokio::fs::write(&temp, &webp).await.is_err()
            || tokio::fs::rename(&temp, &kept).await.is_err()
        {
            let _ = tokio::fs::remove_file(&temp).await;
        }
        let webp = Bytes::from(webp);
        state
            .thumbnails
            .lock()
            .unwrap()
            .insert(sha256, webp.clone());
        webp
    };
    cache.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/webp"));
    Ok(visibility_headers(&s, (cache, picture).into_response()))
}

#[derive(Deserialize)]
pub struct Thumbnail {
    colours: Option<Colours>,
}

/// Keeps non-public build responses out of caches and search indexes.
pub(super) fn visibility_headers(
    s: &Build,
    mut response: Response,
) -> Response {
    if s.entry.visibility != Visibility::Public {
        let headers = response.headers_mut();
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
        headers.insert("x-robots-tag", HeaderValue::from_static("noindex"));
    }
    response
}

/// The builds build `id` is similar to that `viewer` may see, with how
/// alike, the most alike first.
async fn similar_to(
    db: &SqlitePool,
    id: &str,
) -> anyhow::Result<Vec<(Build, u32)>> {
    let similar = similar::similar(db, id).await?;
    Ok(browse::similar::builds(db, &similar).await?)
}

/// A record can be held by the original or one of its wider stacks.
async fn records_held(
    db: &SqlitePool,
    s: &Build,
) -> Result<maud::Markup, AppError> {
    if s.entry.visibility != Visibility::Public
        || s.kind().is_none()
        || !s.ranks()
    {
        return Ok(maud::html! {});
    }
    let field = builds::public_category(db, &s.category).await?;
    let stacks = leaderboard::stacked(&field);
    let ranked: Vec<_> = field.iter().chain(&stacks).collect();
    Ok(people_view::build_records(
        &s.id,
        &leaderboard::records(&ranked),
    ))
}

/// Which part of a build's page fixi asks for, to redraw it.
#[derive(Deserialize)]
pub struct Asked {
    panel: Option<String>,
    /// The colours the page shows the build in.
    colours: Option<Colours>,
    /// The listing the page was come to from, as its colour switch carries
    /// it, the page it links to then being the referrer.
    from: Option<String>,
}

/// What build `s`'s page shows of its file, `data`, with `blocks`: as its
/// category reads it, or for one not verified as its category,
/// standardized first, as recognizing it would.
fn read_for_page(s: &Build, data: &[u8], blocks: &Blocks) -> Analysis {
    if s.file.bedrock {
        return Analysis::default();
    }
    if !s.verified()
        && let Ok(standard) = prepare::prepare_for(
            data,
            Purpose::Standard {
                keep_paste: s.file.keeps_paste,
            },
        )
    {
        return Analysis::of(&standard.blocks, &s.category);
    }
    Analysis::of(blocks, &s.category)
}

/// A build's page, or the one part of it fixi asks for, loading only what
/// that part shows.
pub async fn detail(
    Path(id): Path<String>,
    State(state): State<AppState>,
    user_opt: Option<User>,
    Fixi(fixi): Fixi,
    headers: HeaderMap,
    Query(Asked {
        panel,
        colours,
        from,
    }): Query<Asked>,
) -> Result<Response, AppError> {
    let db = &state.db;
    let from = back::came_from(&headers, from.as_deref());
    let s = builds::get_viewable(db, &id, user_opt.as_ref())
        .await?
        .ok_or(AppError::NotFound)?;
    let simulation = results::current(db, &s).await?;
    let report = simulation.as_ref();
    let simulating = jobs::completing(&id);
    let panel = panel.as_deref().filter(|_| fixi);
    if panel == Some("banner") {
        return Ok(visibility_headers(
            &s,
            detail_view::build_banner(&s, simulating).into_response(),
        ));
    }
    let data = versions::current_file(db, &id).await?.unwrap_or_default();
    let unrecognized = why_not_recognized(&s, &data).await;
    let blocks = Blocks::read(&data);
    let viewer_size = blocks.as_ref().ok().map(|blocks| blocks.size);
    let file = blocks
        .map(|blocks| FileRead {
            unrecognized,
            analysis: read_for_page(&s, &data, &blocks),
            block_counts: crate::schem::block::block_counts(&blocks),
            strength_inputs: !s.file.bedrock
                && crate::interface::takes_digits(&blocks),
            kept: Vec::new(),
            stacking: s
                .stacking
                .iter()
                .filter_map(|&direction| {
                    stack::review(&data, direction, s.buses()).ok()
                })
                .collect(),
        })
        .map_err(|err| err.to_string());
    let similar = similar_to(db, &id).await?;
    let records = records_held(db, &s).await?;
    if panel == Some("info") {
        return Ok(visibility_headers(
            &s,
            info_view::build_info(&s, &similar, &file, report, &records)
                .into_response(),
        ));
    }
    let mut versions = versions::list(db, &id).await?;
    super::versions::count_changes(db, &id, &mut versions).await?;
    let favorited = match &user_opt {
        Some(user) => builds::favorited(db, user.id, &id).await?,
        None => false,
    };
    let shown_3d = state.open.shows(db, user_opt.as_ref(), &s).await?;
    // A build under Other shows as its author made it until another is
    // chosen, as nothing checks what its lines are.
    let other = s.category == crate::category::OTHER;
    let coloured = s.coloured();
    // A theme or an author's colours give the page a choice of colours; a
    // theme only for a build recognized, verified, and passing, whose
    // blocks the site knows the needs of, as any other's blocks are its
    // author's own.
    let themeable =
        coloured && crate::store::versions::needs(db, &id).await?.is_some();
    let theme = themeable
        && match &user_opt {
            Some(user) => {
                crate::store::users::palette(db, user.id).await?.is_some()
            }
            None => false,
        };
    // Its author's colours are its versions' own, each shown as uploaded
    // from its versions list; the choice here is of themes.
    let colours = ColoursShown {
        chosen: match colours {
            None if other => Colours::Original,
            Some(Colours::Theme) | None if theme => Colours::Theme,
            _ => Colours::Default,
        },
        theme,
        themeable,
    };
    Ok(visibility_headers(
        &s,
        detail_view::schematic_page(
            user_opt.as_ref(),
            &BuildPage {
                s: &s,
                similar: &similar,
                records: &records,
                file: &file,
                simulation: &simulation,
                simulating,
                versions: &versions,
                favorited,
                colours,
                viewer_size,
                shown_3d,
                from: from.as_deref(),
            },
        )
        .into_response(),
    ))
}

/// For build `s`, not verified as its category, one the site recognizes
/// builds of, what keeps it from being recognized as one by the check by
/// function on its file `data`: one line for each fault. Empty for any
/// other build.
async fn why_not_recognized(s: &Build, data: &[u8]) -> Vec<Problem> {
    // Probing doesn't read hex inputs, so a hex adder's faults are its
    // test's.
    if s.file.bedrock
        || s.verified()
        || !crate::category::listed(&s.category)
        || s.category == "hex_adder"
    {
        return Vec::new();
    }
    let meant = s.category.clone();
    let data = data.to_vec();
    // Probing simulates, so off the async threads.
    let recognized = tokio::task::spawn_blocking(move || {
        crate::recognize::probe::recognize_as(&data, Some(&meant))
    })
    .await;
    match recognized {
        Ok(Ok(recognition)) => recognition.problems,
        Ok(Err(err)) => vec![Problem::said(Rule::Other, err.to_string())],
        Err(err) => vec![Problem::said(Rule::Other, err.to_string())],
    }
}

/// Whether a form favourites a build or takes it back.
#[derive(Deserialize)]
pub struct Favorite {
    on: Option<String>,
    /// Sent by a card's star, which is redrawn rather than the page's.
    card: Option<String>,
}

/// Favourites build `id` for the signed-in user, or takes it back, then
/// shows its page again, or through fixi redraws the star pressed: a
/// card's, or the page's.
pub async fn favorite(
    Path(id): Path<String>,
    State(state): State<AppState>,
    SignedIn(user): SignedIn,
    Fixi(fixi): Fixi,
    axum::Form(Favorite { on, card }): axum::Form<Favorite>,
) -> Result<Response, AppError> {
    builds::get_viewable(&state.db, &id, Some(&user))
        .await?
        .ok_or(AppError::NotFound)?;
    builds::set_favorite(&state.db, user.id, &id, on.is_some()).await?;
    let path = href::build(&id);
    if fixi && card.is_some() {
        return Ok(cards::card_star(&id, on.is_some()).into_response());
    }
    if fixi {
        let count = builds::favorite_count(&state.db, &id).await?;
        return Ok(actions_view::favorite_button(&path, on.is_some(), count)
            .into_response());
    }
    Ok(Redirect::to(&path).into_response())
}

/// Build `id`'s simulation, for its page to ask after while storing it
/// simulates it in the background: 204 until that is done, then the page
/// again, its checks drawn from what was stored.
pub async fn poll(
    Path(id): Path<String>,
    State(state): State<AppState>,
    viewer: Option<User>,
) -> Result<Response, AppError> {
    let s = builds::get_viewable(&state.db, &id, viewer.as_ref())
        .await?
        .ok_or(AppError::NotFound)?;
    if jobs::completing(&id) {
        return Ok(visibility_headers(
            &s,
            StatusCode::NO_CONTENT.into_response(),
        ));
    }
    let page = format!("/schematics/{id}#checks");
    Ok(visibility_headers(
        &s,
        (StatusCode::NO_CONTENT, [("FX-Redirect", page)]).into_response(),
    ))
}

/// Where a deleted build's page goes back to.
#[derive(serde::Deserialize)]
pub struct Deleting {
    /// The listing its page was come to from, if any.
    #[serde(default)]
    next: String,
    #[serde(default)]
    reason: String,
}

/// Deletes a build, by its uploader, or a mod or admin: it is hidden, and
/// the moderation log shows the delete, for an admin to restore. A 404 for
/// no build, or one deleted already, and a 403 for anyone else. It goes
/// back to the listing its page was come to from, else home.
pub async fn delete(
    Path(id): Path<String>,
    State(state): State<AppState>,
    SignedIn(by): SignedIn,
    axum::Form(deleting): axum::Form<Deleting>,
) -> Result<Response, AppError> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let by = User::get_by_id(&mut *tx, by.id)
        .await?
        .ok_or(AppError::SignedOut)?;
    let s = builds::get_in(&mut tx, &id)
        .await?
        .filter(|s| account::can_view(Some(&by), s))
        .ok_or(AppError::NotFound)?;
    if !by.may_delete(&s) {
        return Err(AppError::Forbidden);
    }
    notices::delete_build(&mut tx, &by, &s, reason(&deleting.reason)).await?;
    tx.commit().await?;
    tracing::info!(id, by = by.username, "deleted a build");
    let next = back::listing(&deleting.next).unwrap_or("/");
    Ok(Redirect::to(next).into_response())
}
