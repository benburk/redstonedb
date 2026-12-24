//! Uploading a build: choose a file, preview what the site reads from it,
//! fill in its details, and publish. The preview carries the file as its
//! author made it in a hidden field, so nothing is stored until
//! publishing, which checks the file again.
//!
//! A build the site recognizes, passing its category's test, is kept
//! standardized, as every such build lies the same way, its roles kept with
//! it; any other is kept with its own blocks, under a category of its own
//! named for what it seems meant to be, until a new version that passes
//! moves it up.

use axum::{
    body::Bytes,
    extract::{Multipart, Path, State},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};

use crate::{
    account::User,
    build::{Build, Visibility},
    category::{self, Category, Guessed},
    external::schemati,
    ingest::{
        details, jobs,
        prepare::Upload,
        publish::{self, Kept},
        similar,
    },
    interface, recognize,
    schem::{Blocks, Pos},
    standard::standardize,
    store::{builds, versions},
    web::{
        self,
        app_state::AppState,
        error::AppError,
        extractors::{client_ip::ClientIp, session::Uploader},
        href,
        submit::{
            analysis,
            details_view::{File, Reply},
            form::{self, Form},
            upload_view,
        },
    },
};

/// The file behind a Schemati download link, or why it could not be had.
async fn from_schemati(link: &str) -> Result<Bytes, String> {
    let key = schemati::download_key(link)?;
    Ok(Bytes::from(schemati::fetch(&key).await?))
}

/// A file sent with the upload form, or a new version's: chosen, or
/// fetched from a Schemati link.
pub(crate) struct Sent {
    pub file: Bytes,
}

/// A multipart form as sent: its text fields, in order, and the file
/// chosen in it, if one was.
pub(crate) struct Posted {
    pub pairs: Vec<(String, String)>,
    file: Option<Bytes>,
    /// The chosen file's name, as the browser sent it.
    file_name: Option<String>,
}

/// Reads a multipart form, or says it broke off partway, as a body over
/// the server's limit, 2 MB, does.
pub(crate) async fn posted(
    multipart: &mut Multipart,
) -> Result<Posted, String> {
    let mut posted = Posted {
        pairs: Vec::new(),
        file: None,
        file_name: None,
    };
    let broken = loop {
        match multipart.next_field().await {
            Ok(Some(field)) => match field.name().map(str::to_owned) {
                Some(name) if name == "file" => {
                    let file_name = field.file_name().map(str::to_owned);
                    match field.bytes().await {
                        Ok(bytes) => {
                            posted.file = Some(bytes).filter(|b| !b.is_empty());
                            if posted.file.is_some() {
                                posted.file_name = file_name;
                            }
                        }
                        Err(_) => break true,
                    }
                }
                Some(name) => match field.text().await {
                    Ok(text) => posted.pairs.push((name, text)),
                    Err(_) => break true,
                },
                None => {}
            },
            Ok(None) => break false,
            Err(_) => break true,
        }
    };
    if broken {
        return Err("File arrived incomplete or over 2 MB".to_owned());
    }
    Ok(posted)
}

impl Posted {
    /// The first value sent under `key`, or empty.
    pub fn get(&self, key: &str) -> &str {
        form::first(&self.pairs, key)
    }

    /// The file chosen in the form: its `file`, or else the file behind
    /// its `schemati` link. Says what went wrong when there is no file.
    pub async fn chosen(&self) -> Result<Sent, String> {
        // A file chosen wins over a link pasted.
        let link = self.get("schemati").trim();
        let file = match &self.file {
            Some(file) => file.clone(),
            None if !link.is_empty() => from_schemati(link).await?,
            None => {
                return Err(
                    "Choose a .schem file, or paste a link from //download."
                        .to_owned(),
                );
            }
        };
        Ok(Sent { file })
    }

    /// Takes as the form's file the one its `schemati_file` names in
    /// `user`'s own Schemati folder, as the Schemati page's Publish button
    /// and the file choosers' Schemati list send, unless a file was chosen
    /// or a link pasted, which win over it.
    pub async fn fetch_own(
        &mut self,
        db: &sqlx::SqlitePool,
        user: &User,
    ) -> Result<(), String> {
        let own = self.get("schemati_file").to_owned();
        if self.file.is_none()
            && self.get("schemati").trim().is_empty()
            && !own.is_empty()
        {
            let data = web::schemati::own_file(db, user, &own).await?;
            self.file = Some(Bytes::from(data));
        }
        Ok(())
    }

    /// What to call the file chosen: its name, the Schemati file named,
    /// or the link pasted, in the order `chosen` takes them.
    pub fn chosen_name(&self) -> String {
        let link = self.get("schemati").trim();
        let own = self.get("schemati_file");
        match &self.file_name {
            Some(name) if self.file.is_some() => name.clone(),
            _ if !link.is_empty() => link.to_owned(),
            _ if !own.is_empty() => own.to_owned(),
            _ => "the file".to_owned(),
        }
    }

    /// Whether the form was sent to check a newly chosen file rather than
    /// to publish or save.
    pub fn choosing(&self) -> bool {
        self.get("action") == "file"
    }
}

/// Reads a form for choosing a file, as `Posted::chosen` does, or a file
/// from `user`'s own Schemati folder; see `Posted::fetch_own`.
async fn received(
    state: &AppState,
    user: &User,
    multipart: &mut Multipart,
) -> Result<(Sent, bool), String> {
    let mut posted = posted(multipart).await?;
    posted.fetch_own(&state.db, user).await?;
    Ok((posted.chosen().await?, posted.get("bedrock") == "yes"))
}

pub async fn form(
    State(state): State<AppState>,
    Uploader(user): Uploader,
) -> Result<Response, AppError> {
    upload_page(&state, &user, "").await
}

/// The upload page for `user`, with their Schemati folder's files to
/// choose from if they gave a session, loading once the page is in, and
/// `message` saying why the last try was refused.
async fn upload_page(
    state: &AppState,
    user: &User,
    message: &str,
) -> Result<Response, AppError> {
    let link = User::schemati_link(&state.db, user.id).await?;
    Ok(upload_view::upload(user, message, link.as_ref()).into_response())
}

/// Takes the chosen file and starts analyzing it, then goes to the page
/// that shows how far that has got, and the preview once it is done.
pub async fn preview(
    State(state): State<AppState>,
    Uploader(user): Uploader,
    mut multipart: Multipart,
) -> Result<Response, AppError> {
    let (Sent { file }, bedrock) =
        match received(&state, &user, &mut multipart).await {
            Ok(sent) => sent,
            Err(message) => return upload_page(&state, &user, &message).await,
        };
    if bedrock {
        let form = Form {
            visibility: Visibility::Public.name().to_owned(),
            ..Form::default()
        };
        return bedrock_preview(&state, &user, &file, &form).await;
    }
    let id = analysis::start(&state, &user, file.to_vec(), None);
    Ok(Redirect::to(&format!("/upload/{id}")).into_response())
}

async fn bedrock_preview(
    state: &AppState,
    user: &User,
    file: &[u8],
    form: &Form,
) -> Result<Response, AppError> {
    match Upload::bedrock(file) {
        Ok(upload) => {
            show_preview(state, user, &upload, form, Said::default()).await
        }
        Err(err) => {
            upload_page(state, user, &format!("File can't be read: {err:#}"))
                .await
        }
    }
}

/// Analysis `id`'s page: how far it has got while it runs, then what the
/// site makes of the file, with a details form to fill in. An analysis
/// that is gone, or someone else's, goes back to choosing a file.
pub async fn analyzed(
    Path(id): Path<String>,
    State(state): State<AppState>,
    Uploader(user): Uploader,
) -> Result<Response, AppError> {
    let found = id
        .parse()
        .ok()
        .and_then(|id| analysis::get(&state, id, &user));
    let Some((step, done)) = found else {
        return Ok(Redirect::to("/upload").into_response());
    };
    let Some(done) = done else {
        return Ok(upload_view::analyzing(&user, &id, &step).into_response());
    };
    let analysis::Done::Upload(done) = done else {
        return Ok(Redirect::to("/upload").into_response());
    };
    let analyzed = match &*done {
        Ok(analyzed) => analyzed,
        Err(message) => return upload_page(&state, &user, message).await,
    };
    let upload = &analyzed.upload;
    // What it seems to be starts the category and design, under what was
    // filled in for a file it took the place of.
    let suggested = Form::suggested(
        analyzed.guess.as_ref(),
        &interface::read(&upload.read_as().blocks),
        &upload.read_as().size,
    );
    let form = match &analyzed.sent {
        Some(sent) => Form::read(sent).keeping_sent(suggested),
        None => suggested,
    };
    let raw = STANDARD.encode(&analyzed.raw);
    let said = Said {
        recognition: Some(&analyzed.recognition),
        original: &raw,
        ..Said::default()
    };
    show_preview(&state, &user, upload, &form, said).await
}

/// How far analysis `id` has got, for its page to redraw as it polls;
/// once it is done, or gone, an `FX-Redirect` to its page, which is then
/// its preview or the upload page.
pub async fn progress(
    Path(id): Path<String>,
    State(state): State<AppState>,
    Uploader(user): Uploader,
) -> Result<Response, AppError> {
    let found = id
        .parse()
        .ok()
        .and_then(|id| analysis::get(&state, id, &user));
    let Some((step, None)) = found else {
        let page = format!("/upload/{id}");
        return Ok(
            (StatusCode::NO_CONTENT, [("FX-Redirect", page)]).into_response()
        );
    };
    Ok(upload_view::analysis_steps(step.place(), Some(&step)).into_response())
}

/// The public build most like an upload's `blocks`, if any is similar.
async fn closest(
    db: &sqlx::SqlitePool,
    blocks: &Blocks,
    size: (i64, i64, i64),
) -> anyhow::Result<Option<(Build, u32)>> {
    let Some((id, permille)) = similar::closest(db, blocks, size).await? else {
        return Ok(None);
    };
    Ok(builds::get(db, &id)
        .await?
        .filter(|s| s.entry.visibility == Visibility::Public)
        .map(|s| (s, permille)))
}

/// Publishes the previewed file with the details filled in, or, when the
/// form asks, swaps its hoppers or takes a newly chosen file in its place
/// and shows it again with the details as sent.
pub async fn publish(
    State(state): State<AppState>,
    Uploader(user): Uploader,
    ClientIp(ip): ClientIp,
    mut multipart: Multipart,
) -> Result<Response, AppError> {
    let mut posted = match posted(&mut multipart).await {
        Ok(posted) => posted,
        Err(message) => return upload_page(&state, &user, &message).await,
    };
    let mut form = Form::read(&posted.pairs);
    // A preview opened before the visibility menu had a Public checkbox.
    // An unchecked box sent no field at all and meant link sharing.
    if form.visibility.is_empty() {
        let legacy = if posted.get("public").is_empty() {
            Visibility::Unlisted
        } else {
            Visibility::Public
        };
        legacy.name().clone_into(&mut form.visibility);
    }
    // The preview carries the prepared file, and how it was prepared.
    let Ok(data) = STANDARD.decode(posted.get("data")) else {
        return upload_page(
            &state,
            &user,
            "The upload expired. Choose the file again.",
        )
        .await;
    };
    // A swap changes the file and shows it again, keeping the details.
    let bedrock = posted.get("bedrock") == "yes";
    let swapping = !bedrock && posted.get("swap") == "hopper";
    let data = if swapping {
        match standardize::barrels(&data, &["hopper"]) {
            Ok(swapped) => swapped,
            Err(err) => {
                let message = format!("Swap failed: {err:#}");
                return upload_page(&state, &user, &message).await;
            }
        }
    } else {
        data
    };
    let upload = match if bedrock {
        Upload::bedrock(&data)
    } else {
        Upload::read(&data)
    } {
        Ok(upload) => upload,
        Err(err) => {
            let message = format!("File can't be read: {err:#}");
            return upload_page(&state, &user, &message).await;
        }
    };
    let original = posted.get("original").to_owned();
    if posted.choosing() {
        return chosen_instead(&state, &user, &mut posted, upload, form).await;
    }
    if swapping {
        let said = Said {
            original: &original,
            ..Said::default()
        };
        return show_preview(&state, &user, &upload, &form, said).await;
    }
    let raw = STANDARD.decode(&original).unwrap_or_default();
    let published =
        publish_checked(&state.db, &user, ip.as_deref(), &upload, &form, &raw)
            .await?;
    let refused = match published {
        Ok(id) => {
            tracing::info!(id, by = user.username, ip, "upload");
            if !bedrock {
                jobs::complete_soon(&state.db, &id);
            }
            similar::refresh_soon(&state.db);
            return Ok(Redirect::to(&href::build(&id)).into_response());
        }
        Err(message) => message,
    };
    let said = Said {
        reply: Reply::NotSaved(&refused),
        original: &original,
        ..Said::default()
    };
    show_preview(&state, &user, &upload, &form, said).await
}

/// A file chosen on a preview in place of `current`, with the details as
/// sent, `form`: analyzed in the background as a new upload is, its page
/// showing how far that has got, then its preview keeping what was filled
/// in; or the preview again saying why it could not be read.
async fn chosen_instead(
    state: &AppState,
    user: &User,
    posted: &mut Posted,
    current: Upload,
    form: Form,
) -> Result<Response, AppError> {
    let chosen = match posted.fetch_own(&state.db, user).await {
        Ok(()) => posted.chosen().await,
        Err(message) => Err(message),
    };
    match chosen {
        Ok(chosen) if current.original.bedrock => {
            bedrock_preview(state, user, &chosen.file, &form).await
        }
        Ok(chosen) => {
            let sent = Some(posted.pairs.clone());
            let id = analysis::start(state, user, chosen.file.to_vec(), sent);
            Ok(Redirect::to(&format!("/upload/{id}")).into_response())
        }
        Err(message) => {
            let kept = posted.get("original").to_owned();
            let said = Said {
                reply: Reply::Choosing(Some(&message)),
                original: &kept,
                ..Said::default()
            };
            show_preview(state, user, &current, &form, said).await
        }
    }
}

/// Publishes the file `raw` as `user` uploading it and leaving every
/// detail as its preview suggests, as `rsdb seed` fills a new database
/// from the test fixtures, simulated and stored whole as an upload is, and
/// returns its id, or says why it was refused.
pub async fn publish_suggested(
    db: &sqlx::SqlitePool,
    user: &User,
    raw: &[u8],
) -> anyhow::Result<Result<String, String>> {
    let restricted = "This account’s uploads are restricted.";
    if !user.can_upload() {
        return Ok(Err(restricted.to_owned()));
    }
    let upload = Upload::read(&recognized(raw).await)?;
    let guess = guessed(&upload.read_as().data).await;
    let form = Form::suggested(
        guess.as_ref(),
        &interface::read(&upload.read_as().blocks),
        &upload.read_as().size,
    );
    match publish_checked(db, user, None, &upload, &form, raw).await {
        Ok(Ok(id)) => {
            jobs::complete(db, &id).await?;
            Ok(Ok(id))
        }
        Ok(refused) => Ok(refused),
        Err(AppError::UploadRestricted) => Ok(Err(restricted.to_owned())),
        Err(AppError::Internal(err)) => Err(err),
        Err(other) => Err(anyhow::anyhow!("{other:?}")),
    }
}

/// What the site will keep of an upload, shown before it is published,
/// beside the file its author sent, base64 each.
struct AsKept {
    /// The file as kept, in the site's default theme, or as a diff's newer
    /// side when `uploaded` is had.
    shown: String,
    /// The author's file, turned to lie as the kept one does, as a diff's
    /// older side, what keeping it takes out in red, sharing the kept
    /// side's box so the viewer swaps one for the other in place; `None`
    /// when the form carries no file of the author's.
    uploaded: Option<String>,
    /// The shared box when the viewer compares both files.
    diff_size: Option<Pos>,
}

/// What the site will keep of an upload, shown before it is published,
/// so its uploader sees the build as it will be: its file as recognized,
/// its signs and trapdoors out but those its test reads, its lamps solid,
/// its unused blocks out once its lines are read, passing or not, beside
/// `original`, the file its author sent, if had. Its checks' File stage
/// says what came out. `None` for a build the site can't read, whose roles
/// are only its shape's, which is shown as it came, in its author's
/// colours.
async fn as_kept(
    recognition: &recognize::Recognition,
    original: &[u8],
) -> Option<AsKept> {
    if !recognition.read {
        return None;
    }
    let read = recognition.file.clone();
    let original = original.to_vec();
    tokio::task::spawn_blocking(move || {
        if !crate::ingest::results::carries_roles(&read) {
            return None;
        }
        let buses = crate::stack::Buses::own();
        let file = crate::recognize::roles::prune(&read, &[], buses)
            .ok()
            .flatten()
            .map_or(read, |pruned| pruned.file);
        if let Some(sides) = sides(&original, &file) {
            return Some(sides);
        }
        let palette = crate::recognize::palette::Palette::default();
        crate::recognize::palette::themed(&file, &[], buses, &palette)
            .ok()
            .map(|file| AsKept {
                shown: STANDARD.encode(file),
                uploaded: None,
                diff_size: None,
            })
    })
    .await
    .ok()
    .flatten()
}

/// The author's file `original` and the file `kept` as the site keeps it,
/// as a diff's two sides, each ready for the viewer; `None` for no
/// original, or one that can't be read.
fn sides(original: &[u8], kept: &[u8]) -> Option<AsKept> {
    if original.is_empty() {
        return None;
    }
    let kept = crate::schem::lines::without(kept).ok()?;
    let laid = crate::recognize::colouring::laid_like(original, &kept).ok()?;
    let diff = crate::compare::diff::diff(&laid, &kept).ok()?;
    let ready = |data: Vec<u8>| {
        STANDARD.encode(crate::schem::for_viewer(&data).unwrap_or(data))
    };
    Some(AsKept {
        shown: ready(diff.after),
        uploaded: Some(ready(diff.before)),
        diff_size: Some(diff.size),
    })
}

async fn recognition(data: &[u8]) -> anyhow::Result<recognize::Recognition> {
    let data = data.to_vec();
    tokio::task::spawn_blocking(move || recognize::recognize(&data)).await?
}

/// The file `data` carrying the roles of its inputs and outputs, when the
/// check by function recognizes it, so the rest of the site reads them;
/// else as it came.
async fn recognized(data: &[u8]) -> Vec<u8> {
    recognition(data)
        .await
        .map_or_else(|_| data.to_vec(), |r| r.file)
}

/// What a file seems to be, from a quick run of the tests it fits.
async fn guessed(data: &[u8]) -> Option<Guessed> {
    let data = data.to_vec();
    tokio::task::spawn_blocking(move || {
        category::guess(&Blocks::read(&data).ok()?)
    })
    .await
    .ok()
    .flatten()
}

/// Stores the upload, from IP address `ip`, and returns its id, or says
/// why it was refused. A build not recognized as the category it is given
/// goes up with its own blocks: unverified under that category when the
/// site recognizes builds of it, saying why, as `details::unrecognized`
/// does; else under a category of its own, named for what it is.
async fn publish_checked(
    db: &sqlx::SqlitePool,
    user: &User,
    ip: Option<&str>,
    upload: &Upload,
    form: &Form,
    raw: &[u8],
) -> Result<Result<String, String>, AppError> {
    let categories = Category::all();
    let mut given = match form.parse() {
        Ok(given) => given,
        Err(message) => return Ok(Err(message)),
    };
    let kept = match publish::kept(&categories, &given.category, upload).await?
    {
        Ok(kept) => kept,
        Err(message) => return Ok(Err(message)),
    };
    let prepared = match &kept {
        Kept::Standard(file) => file,
        Kept::Failing(why, file) => {
            given.unverified = Some(why.clone());
            file
        }
        Kept::Unverified(why) => {
            given.unverified = Some(why.clone());
            &upload.original
        }
        Kept::Original => &upload.original,
    };
    let build = details::Candidate::of(prepared);
    let ready =
        match details::check(db, given, build, user.can_create_tags()).await? {
            Ok(ready) => ready,
            Err(message) => return Ok(Err(message)),
        };
    let stored =
        publish::store(db, prepared, &ready, Some(user.id), ip, None, None)
            .await?;
    // The file as its author sent it, or as near as the form carries,
    // kept as an archive.
    if let Ok(id) = &stored {
        let sent = if prepared.bedrock || raw.is_empty() {
            &upload.original.data
        } else {
            raw
        };
        versions::set_uploaded(db, id, 1, sent).await?;
    }
    Ok(stored)
}

/// What the preview says beside the form: what it says back to the last
/// thing sent.
#[derive(Default)]
struct Said<'a> {
    reply: Reply<'a>,
    /// What the check by function made of the file, when already known.
    recognition: Option<&'a recognize::Recognition>,
    /// The file as its author made it, base64, carried for its colours.
    original: &'a str,
}

/// The preview page for an upload, with the details form as `form` has it.
async fn show_preview(
    state: &AppState,
    user: &User,
    upload: &Upload,
    form: &Form,
    said: Said<'_>,
) -> Result<Response, AppError> {
    let prepared = &upload.original;
    // Either file may be the one kept.
    let mut duplicate = versions::holder(&state.db, &prepared.sha256)
        .await?
        .map(|(id, _)| id);
    if let (None, Ok(standard)) = (&duplicate, &upload.standard) {
        duplicate = versions::holder(&state.db, &standard.sha256)
            .await?
            .map(|(id, _)| id);
    }
    if let Some(id) = &duplicate
        && !builds::get(&state.db, id).await?.is_some_and(|s| {
            s.entry.visibility == Visibility::Public || user.manages_hidden(&s)
        })
    {
        duplicate = None;
    }
    // Its roles, if recognized, are found already; this says so.
    let checked;
    let recognition = if prepared.bedrock {
        None
    } else if said.recognition.is_some() {
        said.recognition
    } else {
        checked = recognition(&prepared.data).await?;
        Some(&checked)
    };
    let size = &prepared.size;
    let similar = closest(
        &state.db,
        &prepared.blocks,
        (size.x.into(), size.y.into(), size.z.into()),
    )
    .await?;
    let raw = STANDARD.decode(said.original).unwrap_or_default();
    let kept = match recognition {
        Some(r) => as_kept(r, &raw).await,
        None => None,
    };
    let file = File::Upload {
        bedrock: prepared.bedrock,
        shown: kept.as_ref().map(|kept| kept.shown.as_str()),
        uploaded: kept.as_ref().and_then(|kept| kept.uploaded.as_deref()),
        viewer_size: kept
            .as_ref()
            .and_then(|kept| kept.diff_size)
            .unwrap_or(prepared.blocks.size),
        data: &STANDARD.encode(&prepared.data),
        original: said.original,
        duplicate: duplicate.as_deref(),
        similar: similar.as_ref().map(|(s, permille)| (s, *permille)),
        unconventional: !upload.read_as().conventional,
        hoppers: if prepared.bedrock {
            0
        } else {
            standardize::swappable(&prepared.blocks).hoppers
        },
        recognized: recognition.and_then(|r| r.found.as_deref()),
        problems: recognition.map_or(&[], |r| r.problems.as_slice()),
    };
    let shown = form::Shown {
        file,
        blocks: Some(&upload.read_as().blocks),
        reply: said.reply,
    };
    form::page(&state.db, user, form, shown).await
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::schem::{
        self, Blocks,
        lines::Role,
        turn::{self, Turn},
    };

    /// The role of the operand in the file `data` that holds its one bit
    /// whose lever no longer drives dust: the one cut.
    fn cut_in(data: &[u8]) -> Option<Role> {
        let blocks = Blocks::read(data).unwrap();
        interface::read(&blocks)
            .inputs
            .into_iter()
            .find(|port| {
                port.bits.len() > 1 && port.bits.iter().any(|b| !b.hard)
            })
            .and_then(|port| port.role)
    }

    /// A build not recognized, made in game so carrying no roles and lying
    /// turned from the standard way, keeps A and B where its test reads
    /// them, though read by shape as it lies and again as its standard file
    /// lies, they would be the other way round: probing gives it the roles
    /// of its shape once, which turning moves with it. Its roles only its
    /// shape's guess, it is shown as it came, in its author's colours.
    #[tokio::test]
    async fn an_unrecognized_upload_keeps_its_shape_s_roles_uncoloured() {
        let fixture =
            std::fs::read("tests/fixtures/inverted-adder-8-cca.schem").unwrap();
        let standard = Upload::read(&fixture).unwrap().standard.unwrap().data;
        let turned = turn::turned(
            &standard,
            Turn {
                mirrored: false,
                quarters: 2,
            },
        )
        .unwrap();
        let built = schem::lines::with(&turned, None).unwrap();
        // Cut the dust beside the lever of B's second bit, so that lever
        // drives nothing and probing stops before it tries any kind.
        let blocks = Blocks::read(&built).unwrap();
        let read = interface::read(&blocks);
        let b = read.inputs.iter().find(|port| port.name == "B").unwrap();
        let bit = &b.bits[1];
        let cut = schem::step(bit.pos, bit.entry.unwrap().opposite());
        let changes = BTreeMap::from([(cut, "minecraft:glass".to_owned())]);
        let built = schem::edit(&built, &changes).unwrap();
        let recognition = recognize::recognize(&built).unwrap();
        assert!(recognition.found.is_none());
        assert!(!recognition.read);
        assert!(as_kept(&recognition, &[]).await.is_none());
        let upload = Upload::read(&recognition.file).unwrap();
        let tested = &upload.standard.as_ref().unwrap().data;
        assert_eq!(cut_in(tested), Some(Role::Operand(1)));
    }
}
