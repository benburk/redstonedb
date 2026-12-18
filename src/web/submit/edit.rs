//! Editing a build's details and tags, with a new version when one is
//! chosen.

use axum::{
    extract::{Multipart, Path, State},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sqlx::SqlitePool;

use crate::{
    account::{self, User},
    build::{self, Build, Prepared, Ready, Visibility},
    category::{self, Category},
    ingest::{
        details, jobs, prepare, publish, results, similar,
        version::{Checked, check as check_version},
    },
    schem::Blocks,
    store::{
        activity, builds,
        notices::{self, BuildAction},
        versions::{self, Replacing},
    },
    web::{
        app_state::AppState,
        error::AppError,
        extractors::{
            client_ip::ClientIp,
            session::{SignedIn, Uploader},
        },
        href,
        moderation::notices::reason,
        submit::{
            analysis,
            details_view::{File, Reply},
            form::{self, Form},
            upload, upload_view,
        },
    },
};

/// The page where a mod, or one of the build's confirmed authors, edits
/// its details and tags.
pub async fn edit(
    Path(id): Path<String>,
    State(state): State<AppState>,
    SignedIn(user): SignedIn,
) -> Result<Response, AppError> {
    let s = editable(&state.db, &user, &id).await?;
    show_edit(&state.db, &user, &s, EditView::default()).await
}

/// Build `id`, when `user` may edit it: a mod, one of its confirmed
/// authors, or its uploader. A 404 for no build, or a deleted one, and a
/// 403 for anyone else.
pub(in crate::web) async fn editable(
    db: &SqlitePool,
    user: &User,
    id: &str,
) -> Result<Build, AppError> {
    let s = builds::get_viewable(db, id, Some(user))
        .await?
        .ok_or(AppError::NotFound)?;
    if user.may_edit(&s) {
        Ok(s)
    } else {
        Err(AppError::Forbidden)
    }
}

/// Saves an edit of a build's details and tags, by a mod or one of its
/// authors, then shows its page; a refusal shows the edit page again with
/// the values sent.
pub async fn save(
    Path(id): Path<String>,
    State(state): State<AppState>,
    SignedIn(user): SignedIn,
    ClientIp(ip): ClientIp,
    mut multipart: Multipart,
) -> Result<Response, AppError> {
    let db = &state.db;
    let s = editable(db, &user, &id).await?;
    let mut posted = match upload::posted(&mut multipart).await {
        Ok(posted) => posted,
        Err(message) => {
            let view = EditView {
                reply: Reply::Choosing(Some(&message)),
                ..EditView::default()
            };
            return show_edit(db, &user, &s, view).await;
        }
    };
    let form = Form::read(&posted.pairs);
    let note: String = posted.get("note").trim().chars().take(500).collect();
    // A new version, when the page carried one, is checked again first.
    let sent = (posted.get("data"), posted.get("original"));
    if !user.can_upload() && (posted.choosing() || !sent.0.is_empty()) {
        return Err(AppError::UploadRestricted);
    }
    let checked = match attached(db, &s, sent).await {
        Ok(checked) => checked,
        Err(message) => {
            let view = EditView {
                sent: Some(&form),
                reply: Reply::Choosing(Some(&message)),
                ..EditView::default()
            };
            return show_edit(db, &user, &s, view).await;
        }
    };
    // A file chosen is checked in the background, its page showing how far
    // that has got, and then the edit page with it waiting.
    if posted.choosing() {
        let chosen = match posted.fetch_own(db, &user).await {
            Ok(()) => posted.chosen().await,
            Err(message) => Err(message),
        };
        let file = match chosen {
            Ok(chosen) => chosen.file.to_vec(),
            // A file that could not be read leaves the one waiting, if any.
            Err(message) => {
                let view = EditView {
                    sent: Some(&form),
                    new_file: checked.as_ref().map(|checked| NewFile {
                        checked,
                        note: &note,
                    }),
                    reply: Reply::Choosing(Some(&message)),
                };
                return show_edit(db, &user, &s, view).await;
            }
        };
        let (db, build) = (db.clone(), s.clone());
        let check = analysis::start_version(
            &state,
            &user,
            id.clone(),
            posted.pairs,
            async move { chosen_version(&db, &build, &file).await },
        );
        return Ok(Redirect::to(&format!(
            "/schematics/{id}/versions/check/{check}"
        ))
        .into_response());
    }
    let (ready, kept) =
        match check_edit(db, &user, &s, &form, checked.as_ref()).await? {
            Ok(edit) => edit,
            Err(message) => {
                let view = EditView {
                    sent: Some(&form),
                    new_file: checked.as_ref().map(|checked| NewFile {
                        checked,
                        note: &note,
                    }),
                    reply: Reply::NotSaved(&message),
                };
                return show_edit(db, &user, &s, view).await;
            }
        };
    let new_prepared = kept.as_ref().or(checked.as_ref().map(|c| &c.prepared));
    let how = Replacing::NextVersion {
        added_by: Some(user.id),
        added_from: ip.as_deref(),
        note: Some(note.as_str()).filter(|note| !note.is_empty()),
        restores: None,
    };
    let version = new_prepared.map(|prepared| (prepared, how));
    let reason = reason(&form.moderation_reason);
    let added = store_edit(db, &user, &s, &ready, version, reason).await?;
    if let (Some(added), Some(checked)) = (added, &checked) {
        versions::set_uploaded(db, &id, added, &checked.uploaded).await?;
        tracing::info!(id, by = user.username, ip, "new version");
    }
    // A new file, category, or width may call for a test, or another.
    if !s.file.bedrock {
        jobs::complete_soon(db, &id);
    }
    similar::refresh_soon(db);
    Ok(after_edit(&user, &s, ready.details.visibility).into_response())
}

/// Return to the list when an edit hides someone else's build.
fn after_edit(
    user: &User,
    s: &Build,
    visibility: Option<Visibility>,
) -> Redirect {
    if visibility.is_some_and(|v| v != Visibility::Public)
        && !user.manages_hidden(s)
    {
        Redirect::to("/builds")
    } else {
        Redirect::to(&href::build(&s.id))
    }
}

/// Stores an edit with its audit entry and any new version. A refused
/// version rolls back the whole edit.
async fn store_edit(
    db: &SqlitePool,
    user: &User,
    s: &Build,
    ready: &Ready,
    version: Option<(&Prepared, Replacing<'_>)>,
    reason: Option<&str>,
) -> Result<Option<i64>, AppError> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let user = User::get_by_id(&mut *tx, user.id)
        .await?
        .ok_or(AppError::SignedOut)?;
    let current = builds::get_in(&mut tx, &s.id)
        .await?
        .filter(|s| account::can_view(Some(&user), s))
        .ok_or(AppError::NotFound)?;
    if !user.may_edit(&current) {
        return Err(AppError::Forbidden);
    }
    check_visibility(&user, &current, ready.details.visibility)?;
    builds::set_details_in(&mut tx, &s.id, ready).await?;
    // Log just the details changed, before the new file changes its facts.
    if let Some(after) = builds::get_in(&mut tx, &s.id).await? {
        let changed = build::changed(&current, &after);
        let edit =
            activity::log_edit(&mut *tx, &s.id, user.id, &changed).await?;
        let to = after.entry.visibility;
        if let Some(edit) = edit.filter(|_| current.entry.visibility != to) {
            notices::record_build(
                &mut tx,
                &user,
                &current,
                BuildAction::Visibility { to, edit },
                reason,
            )
            .await?;
        }
    }
    let added = match version {
        Some((prepared, how)) => {
            Some(versions::replace_in(&mut tx, &s.id, prepared, how).await?)
        }
        None => None,
    };
    tx.commit().await?;
    Ok(added)
}

/// `file`, newly chosen on build `s`'s edit page, checked as its next
/// version, or why it could not be read.
async fn chosen_version(
    db: &SqlitePool,
    s: &Build,
    file: &[u8],
) -> Result<Checked, String> {
    // A listed build that follows the conventions is kept standardized, as
    // is one failing its test; one otherwise unverified, or off the list,
    // as built, until a version it is recognized by verifies it.
    let listed = s.kind().is_some();
    let standardize = !s.file.bedrock
        && s.file.conventional
        && listed
        && s.unverified.as_ref().is_none_or(|why| why.wrong);
    check_version(db, s, file, standardize)
        .await
        .map_err(|err| format!("File can't be read: {err:#}"))
}

/// The value of `key` among a form's `pairs`, as sent; empty when it was
/// not.
fn sent<'a>(pairs: &'a [(String, String)], key: &str) -> &'a str {
    pairs
        .iter()
        .find(|(k, _)| k == key)
        .map_or("", |(_, value)| value.as_str())
}

/// Build `id`'s new version check `check`: how far it has got while it
/// runs, then the edit page with the details as sent and the version
/// waiting, or, for a file that can't be one, why, the one waiting before
/// it, if any, waiting still. A check gone, or someone else's, goes back
/// to choosing a file.
pub async fn checked(
    Path((id, check)): Path<(String, String)>,
    State(state): State<AppState>,
    Uploader(user): Uploader,
) -> Result<Response, AppError> {
    let db = &state.db;
    let s = editable(db, &user, &id).await?;
    let choose = || {
        Ok(Redirect::to(&format!("/schematics/{id}/versions/new"))
            .into_response())
    };
    let Some((_, done)) = check
        .parse()
        .ok()
        .and_then(|check| analysis::get(&state, check, &user))
    else {
        return choose();
    };
    let Some(done) = done else {
        return Ok(
            upload_view::checking_version(&user, &s, &check).into_response()
        );
    };
    let analysis::Done::Version(done) = done else {
        return choose();
    };
    if done.schematic != id {
        return choose();
    }
    let pairs = &done.pairs;
    let form = Form::read(pairs);
    let note: String = sent(pairs, "note").trim().chars().take(500).collect();
    let carried = (sent(pairs, "data"), sent(pairs, "original"));
    let waiting = match &done.checked {
        Ok(_) => None,
        Err(_) => attached(db, &s, carried).await.ok().flatten(),
    };
    let (checked, refused) = match &done.checked {
        Ok(checked) => (Some(checked), None),
        Err(message) => (waiting.as_ref(), Some(message.as_str())),
    };
    let view = EditView {
        sent: Some(&form),
        new_file: checked.map(|checked| NewFile {
            checked,
            note: &note,
        }),
        reply: Reply::Choosing(refused),
    };
    show_edit(db, &user, &s, view).await
}

/// How far build `id`'s version check `check` has got, for its page to
/// redraw as it polls; once it is done, or gone, an `FX-Redirect` to its
/// page.
pub async fn check_progress(
    Path((id, check)): Path<(String, String)>,
    State(state): State<AppState>,
    Uploader(user): Uploader,
) -> Result<Response, AppError> {
    let running = check
        .parse()
        .ok()
        .and_then(|check| analysis::get(&state, check, &user))
        .is_some_and(|(_, done)| done.is_none());
    if !running {
        let page = format!("/schematics/{id}/versions/check/{check}");
        return Ok(
            (StatusCode::NO_CONTENT, [("FX-Redirect", page)]).into_response()
        );
    }
    Ok(upload_view::version_steps().into_response())
}

/// The new version an edit page carried in `data`, base64, checked against
/// build `s`, keeping `original`, base64, the file as its uploader chose
/// it, when carried; none for an empty `data`. The `Err` says the file
/// cannot be read, for the page to ask for it again.
async fn attached(
    db: &SqlitePool,
    s: &Build,
    (data, original): (&str, &str),
) -> Result<Option<Checked>, String> {
    if data.is_empty() {
        return Ok(None);
    }
    let checked = match STANDARD.decode(data) {
        Ok(data) => check_version(db, s, &data, false).await,
        Err(_) => Err(anyhow::anyhow!("file arrived incomplete")),
    };
    let mut checked =
        checked.map_err(|err| format!("New version can't be read: {err:#}"))?;
    // Checked again from the file prepared, it keeps the one chosen.
    if !s.file.bedrock
        && let Ok(original) = STANDARD.decode(original)
        && !original.is_empty()
    {
        checked.uploaded = original;
    }
    Ok(Some(checked))
}

/// Checks an edit with any waiting version, and prepares the file as it
/// should be kept when it differs from the one checked.
async fn check_edit(
    db: &SqlitePool,
    user: &User,
    s: &Build,
    form: &Form,
    checked: Option<&Checked>,
) -> Result<Result<(Ready, Option<Prepared>), String>, AppError> {
    if checked.is_some_and(|c| !c.refusals.is_empty()) {
        let why = "New version can't replace the build";
        return Ok(Err(why.to_owned()));
    }
    let kept = match checked {
        Some(checked) => {
            version_kept(s, &form.category, &checked.prepared).await?
        }
        None => None,
    };
    let new = kept.as_ref().or(checked.map(|c| &c.prepared));
    Ok(ready_details(db, user, s, form, new)
        .await?
        .map(|ready| (ready, kept)))
}

/// The file a new version, `prepared`, of build `s` is kept as, when that
/// differs from the one given: standardized and turned to lie the standard
/// way, as an upload's is, for a build unverified as its category whose
/// new version is recognized as one, and kept as it stands for a build
/// recognized already. Only a build whose category, as `category` gives
/// it, is unchanged is verified by its version.
async fn version_kept(
    s: &Build,
    category: &str,
    prepared: &Prepared,
) -> anyhow::Result<Option<Prepared>> {
    if s.file.bedrock {
        return Ok(None);
    }
    let categories = Category::all();
    let Some(listed) = Category::find(&categories, category) else {
        return Ok(None);
    };
    if listed.name == s.category
        && !s.verified()
        && let Some(verified) =
            publish::verified_by(listed, prepared, s.file.keeps_paste).await?
    {
        return Ok(Some(verified));
    }
    let evaluated = category::behaviour(&listed.name).evaluated;
    if evaluated
        && prepared.conventional
        && s.unverified.as_ref().is_none_or(|why| why.wrong)
    {
        return Ok(Some(prepare::rewrapped(prepared)?));
    }
    Ok(None)
}

fn check_visibility(
    user: &User,
    s: &Build,
    visibility: Option<Visibility>,
) -> Result<(), AppError> {
    if visibility.is_some_and(|v| !user.may_set_visibility(s, v)) {
        if s.entry.visibility_held && !user.moderates(s) {
            return Err(AppError::Forbidden);
        }
        return Err(AppError::UploadRestricted);
    }
    Ok(())
}

/// Checks the edited details. A waiting new version is what the stacking
/// must fit.
async fn ready_details(
    db: &SqlitePool,
    user: &User,
    s: &Build,
    form: &Form,
    new: Option<&Prepared>,
) -> Result<Result<Ready, String>, AppError> {
    let mut given = match form.parse() {
        Ok(given) => given,
        Err(message) => return Ok(Err(message)),
    };
    check_visibility(user, s, given.visibility)?;
    let categories = Category::all();
    let same = Category::name_of(&categories, &form.category) == s.category;
    // Its details saved alone, under its category, leave it as verified as
    // it was; a new version, or another category, is recognized afresh.
    if new.is_none() && same {
        given.unverified.clone_from(&s.unverified);
    }
    let stored;
    let build = if let Some(new) = new {
        details::Candidate::of(new)
    } else {
        stored = versions::current_file(db, &s.id).await?.unwrap_or_default();
        // Its file, kept under its category, passed its test already,
        // which a save of its details needn't run again.
        details::Candidate {
            data: &stored,
            conventional: s.file.conventional,
            bedrock: s.file.bedrock,
            passes: same
                && results::current(db, s)
                    .await?
                    .is_some_and(|report| report.passed()),
        }
    };
    Ok(details::check(db, given, build, user.can_create_tags()).await?)
}

/// A new version waiting on the edit page, to save with the details.
pub(in crate::web) struct NewFile<'a> {
    pub checked: &'a Checked,
    pub note: &'a str,
}

/// What a build's edit page shows of what was last sent from it.
#[derive(Default)]
pub(in crate::web) struct EditView<'a> {
    /// The details as sent; `None` shows them as stored.
    pub sent: Option<&'a Form>,
    /// The file a new version would replace the build's with, if one is
    /// waiting.
    pub new_file: Option<NewFile<'a>>,
    pub reply: Reply<'a>,
}

/// The edit page for build `s`, showing `view`.
pub(in crate::web) async fn show_edit(
    db: &SqlitePool,
    user: &User,
    s: &Build,
    view: EditView<'_>,
) -> Result<Response, AppError> {
    let EditView {
        sent,
        new_file,
        reply,
    } = view;
    let versions = versions::list(db, &s.id).await?;
    let simulation = results::current(db, s).await?;
    let stored = Form::of(s);
    // What the page shows is the new file's, when one is waiting.
    let (encoded, original, stored_blocks);
    let (file, blocks) = if let Some(new) = &new_file {
        encoded = STANDARD.encode(&new.checked.prepared.data);
        original = STANDARD.encode(&new.checked.uploaded);
        let file = File::Version {
            s,
            data: &encoded,
            comparison: new.checked.comparison,
            refusals: &new.checked.refusals,
            warnings: &new.checked.warnings,
            version: versions.first().map_or(1, |v| v.version) + 1,
            note: new.note,
            original: &original,
        };
        (file, Some(&new.checked.prepared.blocks))
    } else {
        let data = versions::current_file(db, &s.id).await?.unwrap_or_default();
        stored_blocks = Blocks::read(&data).ok();
        let file = File::Stored {
            s,
            simulation: simulation.as_ref(),
        };
        (file, stored_blocks.as_ref())
    };
    let shown = form::Shown {
        file,
        blocks,
        reply,
    };
    form::page(db, user, sent.unwrap_or(&stored), shown).await
}

/// The edit page, its form for choosing a new version open.
pub async fn new_version(
    Path(id): Path<String>,
    State(state): State<AppState>,
    Uploader(user): Uploader,
) -> Result<Response, AppError> {
    let s = editable(&state.db, &user, &id).await?;
    let view = EditView {
        reply: Reply::Choosing(None),
        ..EditView::default()
    };
    show_edit(&state.db, &user, &s, view).await
}
