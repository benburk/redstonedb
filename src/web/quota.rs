//! Holds requests for builds' files to the account's quota; see
//! [`crate::store::quota`].

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use sqlx::SqlitePool;
use tokio::sync::OwnedMutexGuard;
use uuid::Uuid;

use crate::{
    account::User,
    store::quota::{self, Spent, Way},
    web::error::AppError,
};

/// Each account's turn to download, taken one at a time: a download is
/// logged once its file is made, so others started meanwhile wouldn't see
/// it counted.
#[derive(Clone, Default)]
pub struct Turns(Arc<Mutex<HashMap<Uuid, Arc<tokio::sync::Mutex<()>>>>>);

impl Turns {
    async fn wait(&self, account: Uuid) -> OwnedMutexGuard<()> {
        let turn = {
            let mut turns =
                self.0.lock().unwrap_or_else(PoisonError::into_inner);
            // One no request holds is no one's turn.
            turns.retain(|_, turn| Arc::strong_count(turn) > 1);
            Arc::clone(turns.entry(account).or_default())
        };
        turn.lock_owned().await
    }

    /// Lets `user` download the builds `ids`, or says why not. The caller
    /// holds the turn until it has logged them.
    pub(in crate::web) async fn download(
        &self,
        db: &SqlitePool,
        user: &User,
        ids: &[&str],
    ) -> Result<Result<OwnedMutexGuard<()>, Spent>, AppError> {
        let turn = self.wait(user.id).await;
        Ok(quota::take(db, user, Way::Download, ids)
            .await?
            .map(|()| turn))
    }
}

/// Counts build `id` as seen in 3D by `viewer`, or refuses it. Someone
/// signed out sees only the few open to them, so has no quota.
pub(in crate::web) async fn view(
    db: &SqlitePool,
    viewer: Option<&User>,
    id: &str,
) -> Result<(), AppError> {
    let Some(user) = viewer else {
        return Ok(());
    };
    quota::take(db, user, Way::View, &[id])
        .await?
        .map_err(AppError::QuotaSpent)
}
