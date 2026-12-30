use std::sync::Arc;

use sqlx::SqlitePool;

use crate::{
    external::discord, store::builds::Listed, thumbnail::Thumbnails,
    web::submit::analysis,
};

pub use crate::web::{browse::open::Open, quota::Turns};

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    /// The public builds, as the pages that list them share them.
    pub listed: Listed,
    /// `None` when the Discord settings are missing, which turns login off.
    pub discord: Option<discord::Config>,
    pub http: reqwest::Client,
    /// What draws thumbnails, and those drawn.
    pub thumbnails: Arc<Thumbnails>,
    /// Uploads being analyzed, and those analyzed lately.
    pub analyses: analysis::Analyses,
    /// The builds someone signed out may see in 3D.
    pub open: Open,
    /// Each account's turn to download.
    pub turns: Turns,
}
