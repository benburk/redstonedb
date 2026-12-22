//! A build's file to download: in the colours asked for, as one of the
//! parts the stacking procedure pastes, stacked, or with stacking markers.

use std::collections::HashMap;

use axum::{
    extract::{Path, Query, State},
    http::Method,
    response::Response,
};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::{
    account::User,
    build::{Build, file_stem},
    recognize::palette::{self, Palette},
    schem, stack,
    store::{
        builds::{self, DownloadKind},
        versions,
    },
    web::{
        self, account::settings::PaletteFields, app_state::AppState,
        build::detail::visibility_headers, error::AppError,
        extractors::client_ip::ClientIp, limit, quota,
    },
};

/// What a download of a build's file asks for: from the download dialog,
/// the stacking guide's links, and the 3D viewer.
#[derive(Deserialize, Default)]
pub(in crate::web) struct Download {
    /// Set when the 3D viewer fetches the file, which is no download.
    preview: Option<String>,
    /// The direction, by name, to put glass at two opposite corners of
    /// the box `//rstack` stacks, for `WorldEdit` to select it by.
    markers: Option<String>,
    /// One of the files the in-game stacking procedure pastes, for the
    /// `direction` it stacks.
    part: Option<Part>,
    direction: Option<String>,
    /// Copies each way the build stacks.
    west: Option<usize>,
    up: Option<usize>,
    #[serde(rename = "west-up")]
    west_up: Option<usize>,
    /// The colours to show it in: the site's own, its author's, the
    /// viewer's theme, which is what shows when none is asked for, or a
    /// palette of the download's own, its fields sent beside these.
    pub(crate) colours: Option<Colours>,
    /// The file's name, less `.schem`, when it is to be named otherwise
    /// than the build is.
    name: Option<String>,
}

/// The colours a build is shown and downloaded in.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Colours {
    /// The site's own: its roles in the site's colours and, for a
    /// recognized build, its building blocks white.
    Default,
    /// The colours its author gave it, as stored.
    Original,
    /// The viewer's theme.
    Theme,
    /// A palette made for one download, kept nowhere.
    Custom,
}

impl Colours {
    /// Its name in an address, such as `original`.
    pub fn name(self) -> &'static str {
        match self {
            Colours::Default => "default",
            Colours::Original => "original",
            Colours::Theme => "theme",
            Colours::Custom => "custom",
        }
    }
}

/// A file the in-game stacking procedure pastes.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Part {
    /// The build without the parts only its first copy keeps.
    Without,
    /// Those parts alone.
    First,
}

impl Download {
    /// The copies asked for each way, by direction name, leaving out one
    /// copy, which is the build itself.
    fn copies(&self) -> HashMap<String, usize> {
        [
            ("west", self.west),
            ("up", self.up),
            ("west-up", self.west_up),
        ]
        .into_iter()
        .filter_map(|(name, copies)| Some((name.to_owned(), copies?)))
        .filter(|&(_, copies)| copies != 1)
        .collect()
    }

    /// The palette to colour the file in, if any: for custom colours, the
    /// one `fields` make, refused unless every block is one a palette may
    /// use and its roles can be told apart; else, or with none given,
    /// `theme`, the viewer's.
    pub(in crate::web) fn palette(
        &self,
        fields: PaletteFields,
        theme: Option<Palette>,
    ) -> Result<Option<Palette>, AppError> {
        // Custom with no fields, as when its editor never came in, is
        // what that editor starts from.
        if self.colours != Some(Colours::Custom) || !fields.given() {
            return Ok(theme);
        }
        let custom = fields.palette();
        if !custom.known() {
            return Err(AppError::BadRequest(
                "Custom colour isn't a theme block".to_owned(),
            ));
        }
        Ok(Some(custom))
    }

    /// The name, less `.schem`, given in place of `filename`, the build's
    /// own: `None` when none is given, or it is the build's own, so a
    /// stack keeps the name it is given for its width.
    fn renamed(&self, filename: &str) -> Option<String> {
        let stem = file_stem(self.name.as_deref()?);
        let own = filename.trim_end_matches(".schem");
        (!stem.is_empty() && stem != own).then_some(stem)
    }
}

/// The stored `.schem` file, named by the naming scheme. The viewer fetches
/// the same URL.
pub async fn download(
    Path(id): Path<String>,
    State(state): State<AppState>,
    viewer: Option<User>,
    ClientIp(ip): ClientIp,
    method: Method,
    Query(asked): Query<Download>,
    Query(fields): Query<PaletteFields>,
) -> Result<Response, AppError> {
    // The 3D viewer's fetch, and a HEAD request, is no download. Anything
    // else takes an account.
    let preview = asked.preview.is_some();
    if !preview && viewer.is_none() {
        return Err(AppError::SignedOut);
    }
    let s = builds::get_viewable(&state.db, &id, viewer.as_ref())
        .await?
        .ok_or(AppError::NotFound)?;
    if preview && !state.open.shows(&state.db, viewer.as_ref(), &s).await? {
        return Err(AppError::ViewerSignedOut);
    }
    let counted = !preview && method == Method::GET;
    // Held until the download is logged.
    let _turn = match &viewer {
        _ if preview => {
            limit::preview(viewer.as_ref(), ip.as_deref())?;
            quota::view(&state.db, viewer.as_ref(), &id).await?;
            None
        }
        Some(user) if counted => {
            limit::files(user, 1)?;
            let turn = state.turns.download(&state.db, user, &[&id]).await?;
            Some(turn.map_err(AppError::QuotaSpent)?)
        }
        _ => None,
    };
    let theme = match &viewer {
        Some(user) => crate::store::users::palette(&state.db, user.id).await?,
        None => None,
    };
    let palette = asked.palette(fields, theme)?;
    let (filename, data) =
        export(&state.db, &s, &asked, counted, palette.as_ref()).await?;
    if let (true, Some(user)) = (counted, &viewer) {
        let kind = if asked.part.is_some() {
            DownloadKind::Part
        } else {
            DownloadKind::File
        };
        builds::log_download(&state.db, &id, user.id, None, kind).await?;
    }
    // Only readable files are stored, so the viewer's copy falls back to
    // the file as it is only if that changes.
    let data = if preview {
        schem::for_viewer(&data).unwrap_or(data)
    } else {
        data
    };
    Ok(visibility_headers(&s, web::attachment(&filename, data)))
}

/// Build `s`'s file as `asked`, with its name, counted as a download if
/// `counted`, in `palette` unless another is asked for, without the roles
/// it carries. The caller checks who may open `s` first.
pub(in crate::web) async fn export(
    db: &SqlitePool,
    s: &Build,
    asked: &Download,
    counted: bool,
    palette: Option<&Palette>,
) -> Result<(String, Vec<u8>), AppError> {
    let id = &s.id;
    let data = versions::current_file(db, id)
        .await?
        .ok_or(AppError::NotFound)?;
    if s.file.bedrock {
        return shaped(db, s, data, asked, counted).await;
    }
    // In its author's colours, as stored, for a build the site keeps as
    // built; and so always for a build the site can't read, see [`Build::coloured`], or
    // whose file carries no roles; and for a build under Other
    // unless another is asked for, as nothing checks what its lines are.
    let other = s.category == crate::category::OTHER;
    if asked.colours == Some(Colours::Original)
        || (other && asked.colours.is_none())
        || !s.coloured()
        || !crate::ingest::results::carries_roles(&data)
    {
        let (filename, data) = shaped(db, s, data, asked, counted).await?;
        let data = schem::dust::complete(&data)?;
        return Ok((filename, schem::lines::without(&data)?));
    }
    // The site's own palette, unless the viewer's theme or a custom one is
    // asked for.
    let palette = match asked.colours {
        Some(Colours::Default) => None,
        None | Some(Colours::Theme | Colours::Custom) => palette.cloned(),
        Some(Colours::Original) => unreachable!("downloaded above"),
    }
    .unwrap_or_default();
    // Its building blocks before any stacking, by position; its roles'
    // colours after, as stacked copies carry their roles.
    let needs = crate::store::versions::needs(db, id).await?;
    let data = match &needs {
        Some(needs) => palette::blocks_in(&data, needs, &palette)?,
        None => data,
    };
    let (filename, data) = shaped(db, s, data, asked, counted).await?;
    let data = palette::colour(&data, &palette)?;
    let data = schem::dust::complete(&data)?;
    Ok((filename, schem::lines::without(&data)?))
}

/// Build `s`'s file as the site shows it, on its card and in the 3D viewer
/// alike: in `palette`, or with none the site's own, and for a build the
/// site can't read, in its author's colours; a 404 for no build.
pub(in crate::web) async fn shown(
    db: &SqlitePool,
    s: &Build,
    palette: Option<&Palette>,
    colours: Option<Colours>,
) -> Result<Vec<u8>, AppError> {
    let asked = Download {
        colours,
        ..Download::default()
    };
    let (_, data) = export(db, s, &asked, false, palette).await?;
    Ok(data)
}

/// Build `s`'s file `data` as `asked`: a part, copies stacked, or as it is,
/// with stacking markers if asked; counted as a download if `counted`.
async fn shaped(
    db: &SqlitePool,
    s: &Build,
    data: Vec<u8>,
    asked: &Download,
    counted: bool,
) -> Result<(String, Vec<u8>), AppError> {
    let renamed = asked.renamed(&s.filename());
    if let Some(part) = asked.part {
        let direction = s
            .stacking
            .iter()
            .find(|d| asked.direction.as_deref() == Some(d.name().as_str()))
            .ok_or_else(|| AppError::BadRequest("Unknown part".to_owned()))?;
        let first = part == Part::First;
        let data = stack::part(&data, *direction, first)?;
        let suffix = if first {
            "_first_copy_parts"
        } else {
            "_without_first_copy_parts"
        };
        let stem = renamed.unwrap_or_else(|| {
            s.filename().trim_end_matches(".schem").to_owned()
        });
        return Ok((format!("{stem}{suffix}.schem"), data));
    }
    let copies = asked.copies();
    let markers = match asked.markers.as_deref() {
        None | Some("") => None,
        Some(name) => Some(
            s.stacking
                .iter()
                .copied()
                .find(|d| d.name() == name)
                .ok_or_else(|| {
                    AppError::BadRequest(
                        "Unknown stacking direction".to_owned(),
                    )
                })?,
        ),
    };
    if markers.is_some() && !copies.is_empty() {
        return Err(AppError::BadRequest(
            "Too many copies for stacking markers".to_owned(),
        ));
    }
    let (data, filename) = if copies.is_empty() {
        (data, s.filename())
    } else {
        let stacked = stack::plan(&s.stacking, &copies).and_then(|plan| {
            let buses = s.buses();
            let (data, size) = stack::stack(&data, &plan, buses)?;
            Ok((data, s.stacked(&plan, size).filename()))
        });
        stacked.map_err(|err| AppError::BadRequest(err.to_string()))?
    };
    if counted {
        builds::count_download(db, &s.id).await?;
    }
    let data = match markers {
        Some(direction) => {
            stack::with_markers(&data, direction)?.ok_or_else(|| {
                AppError::BadRequest("No room for stacking markers".to_owned())
            })?
        }
        None => data,
    };
    let filename = renamed.map_or(filename, |stem| format!("{stem}.schem"));
    Ok((filename, data))
}
