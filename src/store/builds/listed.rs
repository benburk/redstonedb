//! The public builds, kept loaded between the pages that list them.

use std::sync::Arc;

use sqlx::{SqliteConnection, SqlitePool};
use tokio::sync::Mutex;

use super::public;
use crate::build::Build;

/// The public builds as last loaded, for as long as the database stays as
/// it was: every list reads every build, which costs far more than
/// choosing among them does.
#[derive(Clone, Default)]
pub struct Listed(Arc<Mutex<Kept>>);

#[derive(Default)]
struct Kept {
    /// A connection that writes nothing, so its `data_version` changes with
    /// every write there is: the site's own, on its other connections, and
    /// `rsdb`'s, from another process.
    watch: Option<SqliteConnection>,
    /// The builds, and the `data_version` they were loaded at.
    loaded: Option<(i64, Arc<Vec<Build>>)>,
}

impl Listed {
    /// As [`public`], loading them again only once something was written.
    /// Requests that find them stale together wait for one load.
    pub async fn public(
        &self,
        db: &SqlitePool,
    ) -> Result<Arc<Vec<Build>>, sqlx::Error> {
        let mut kept = self.0.lock().await;
        // Taken out while it is asked, so one that fails is not kept.
        let mut watch = if let Some(watch) = kept.watch.take() {
            watch
        } else {
            // Versions compare only as one connection gives them.
            kept.loaded = None;
            db.acquire().await?.detach()
        };
        // Read before the builds are, so a write meanwhile loads them anew
        // the next time.
        let version: i64 = sqlx::query_scalar("PRAGMA data_version")
            .fetch_one(&mut watch)
            .await?;
        kept.watch = Some(watch);
        if let Some((at, builds)) = &kept.loaded
            && *at == version
        {
            return Ok(Arc::clone(builds));
        }
        let builds = Arc::new(public(db).await?);
        kept.loaded = Some((version, Arc::clone(&builds)));
        Ok(builds)
    }
}
