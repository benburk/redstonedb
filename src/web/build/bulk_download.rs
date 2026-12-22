//! The current files of a selection of builds, together in one ZIP.

use std::{
    collections::HashSet,
    io::{Cursor, Write as _},
};

use axum::{
    extract::{RawForm, State},
    http::{HeaderValue, header},
    response::Response,
};
use sqlx::SqliteConnection;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{
    account::{User, can_view},
    build::{Build, file_stem},
    schem,
    store::{builds, versions},
    web::{
        self, app_state::AppState, error::AppError,
        extractors::session::SignedIn, limit,
    },
};

pub(crate) const MAX_BUILDS: usize = 50;
const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_STEM_BYTES: usize = 180;

pub(super) async fn download(
    State(state): State<AppState>,
    SignedIn(user): SignedIn,
    RawForm(form): RawForm,
) -> Result<Response, AppError> {
    let selected = selection(&form)?;
    let ids: Vec<_> = selected.iter().map(String::as_str).collect();

    // Held until the downloads are logged, and asked for before the reading
    // below, as it writes. A build not found is refused there, unlogged.
    let _turn = state
        .turns
        .download(&state.db, &user, &ids)
        .await?
        .map_err(AppError::QuotaSpent)?;

    let mut tx = state.db.begin().await?;
    let found = viewable(&mut tx, &user, &ids).await?;
    limit::files(&user, ids.len())?;
    let (files, numbers) = files(&mut tx, found).await?;
    tx.commit().await?;
    let data = tokio::task::spawn_blocking(move || archive(files)).await??;

    // The builds and the viewer's role can change while the archive is made.
    // Recheck before recording all downloads together, using the versions in it.
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let user = User::get_by_id(&mut *tx, user.id)
        .await?
        .ok_or(AppError::SignedOut)?;
    viewable(&mut tx, &user, &ids).await?;
    for (id, version) in ids.into_iter().zip(numbers) {
        builds::count_download(&mut *tx, id).await?;
        builds::log_download(
            &mut *tx,
            id,
            user.id,
            Some(version),
            builds::DownloadKind::File,
        )
        .await?;
    }
    tx.commit().await?;

    let mut response = web::attachment("RedstoneDB.zip", data);
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(response)
}

/// The submitted builds in selection order, once each.
fn selection(form: &[u8]) -> Result<Vec<String>, AppError> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for (field, id) in form_urlencoded::parse(form) {
        if field == "id" && seen.insert(id.clone()) {
            ids.push(id.into_owned());
            if ids.len() > MAX_BUILDS {
                return Err(AppError::BadRequest(format!(
                    "Choose at most {MAX_BUILDS} builds to download together"
                )));
            }
        }
    }
    if ids.is_empty() {
        return Err(AppError::BadRequest(
            "Choose builds to download".to_owned(),
        ));
    }
    Ok(ids)
}

async fn viewable(
    db: &mut SqliteConnection,
    user: &User,
    ids: &[&str],
) -> Result<Vec<Build>, AppError> {
    let found = builds::get_many_in(db, ids).await?;
    if found.len() != ids.len()
        || found.iter().any(|s| !can_view(Some(user), s))
    {
        return Err(AppError::NotFound);
    }
    Ok(found)
}

struct File {
    bedrock: bool,
    filename: String,
    data: Vec<u8>,
}

/// Reads the selected current files and their version numbers in one snapshot.
async fn files(
    db: &mut SqliteConnection,
    selected: Vec<Build>,
) -> Result<(Vec<File>, Vec<i64>), AppError> {
    let mut files = Vec::with_capacity(selected.len());
    let mut numbers = Vec::with_capacity(selected.len());
    let mut remaining = MAX_BYTES;
    for s in selected {
        let (number, size) = versions::current_size(&mut *db, &s.id)
            .await?
            .ok_or(AppError::NotFound)?;
        remaining = remaining
            .checked_sub(usize::try_from(size).map_err(|_| too_large())?)
            .ok_or_else(too_large)?;
        let data = versions::data(&mut *db, &s.id, number)
            .await?
            .ok_or(AppError::NotFound)?;
        files.push(File {
            bedrock: s.file.bedrock,
            filename: s.filename(),
            data,
        });
        numbers.push(number);
    }
    Ok((files, numbers))
}

fn too_large() -> AppError {
    AppError::BadRequest("Choose fewer builds for a smaller ZIP".to_owned())
}

fn archive(files: Vec<File>) -> Result<Vec<u8>, AppError> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut seen = HashSet::new();
    let mut remaining = MAX_BYTES;
    for file in files {
        let data = if file.bedrock {
            file.data
        } else {
            schem::dust::complete(&file.data)?
        };
        let data = schem::lines::without(&data)?;
        remaining = remaining.checked_sub(data.len()).ok_or_else(too_large)?;
        zip.start_file(entry_name(&file.filename, &mut seen), options)?;
        zip.write_all(&data)?;
    }
    let data = zip.finish()?.into_inner();
    if data.len() > MAX_BYTES {
        return Err(too_large());
    }
    Ok(data)
}

/// A flat filename that is unique even on a case-insensitive filesystem.
fn entry_name(name: &str, seen: &mut HashSet<String>) -> String {
    let stem = file_stem(name);
    let stem = &stem[..stem.len().min(MAX_STEM_BYTES)];
    let stem = if stem.is_empty() { "Build" } else { stem };
    let lower = stem.to_ascii_lowercase();
    let device = matches!(lower.as_str(), "con" | "prn" | "aux" | "nul")
        || lower
            .strip_prefix("com")
            .or_else(|| lower.strip_prefix("lpt"))
            .is_some_and(|digit| {
                digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit()
            });
    let filename = if device {
        format!("{stem}_Build.schem")
    } else {
        format!("{stem}.schem")
    };
    if seen.insert(filename.to_ascii_lowercase()) {
        return filename;
    }
    (2..=MAX_BUILDS)
        .map(|n| format!("{stem}_{n}.schem"))
        .find(|name| seen.insert(name.to_ascii_lowercase()))
        .expect("a new name for at most fifty files")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_filenames_are_flat_portable_and_unique() {
        let mut seen = HashSet::new();
        assert_eq!(entry_name("../a\\b.schem", &mut seen), "a_b.schem");
        assert_eq!(entry_name("A_B.schem", &mut seen), "A_B_2.schem");
        assert_eq!(entry_name("NUL.schem", &mut seen), "NUL_Build.schem");
        assert_eq!(entry_name("..", &mut seen), "Build.schem");
        let long = "a".repeat(300);
        let filename = entry_name(&long, &mut seen);
        assert_eq!(filename.len(), MAX_STEM_BYTES + ".schem".len());
    }
}
