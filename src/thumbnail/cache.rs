//! The thumbnails already drawn, so each is drawn once: the latest in
//! memory, and every one on disk beside the database.

use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::{Arc, Mutex},
};

use anyhow::Result;
use bytes::Bytes;

use super::{Assets, RENDERER, Renderer, render_with};
use crate::schem::Blocks;

/// Where drawn thumbnails are kept, beside the database, so a restart
/// draws none again.
const DRAWN_DIR: &str = "thumbnails";

/// Draws thumbnails and keeps them, by the SHA-256 of the file drawn.
pub struct Thumbnails {
    renderer: Renderer,
    latest: Mutex<Latest>,
}

impl Thumbnails {
    /// Must be called within a Tokio runtime, as `Assets::new` must.
    pub fn new(http: reqwest::Client) -> Self {
        Thumbnails {
            renderer: Renderer::new(Assets::new(http)),
            latest: Mutex::default(),
        }
    }

    /// The picture of the schematic file `data`, whose hash is `sha256`:
    /// from memory, else from disk, else drawn now, fetching the game's
    /// files it needs that aren't kept. Drawing takes tens of
    /// milliseconds, so it is done off the async workers.
    pub async fn picture(
        self: &Arc<Self>,
        data: &[u8],
        sha256: &str,
    ) -> Result<Bytes> {
        let latest = self.latest.lock().unwrap().get(sha256);
        if let Some(webp) = latest {
            return Ok(webp);
        }
        let kept =
            Path::new(DRAWN_DIR).join(format!("{RENDERER}-{sha256}.webp"));
        let webp = match tokio::fs::read(&kept).await {
            Ok(webp) if complete(&webp) => webp,
            _ => {
                let blocks = Blocks::read(data)?;
                let this = Arc::clone(self);
                let webp = tokio::task::spawn_blocking(move || {
                    render_with(&blocks, &this.renderer)
                })
                .await??;
                write(&kept, &webp).await;
                webp
            }
        };
        let webp = Bytes::from(webp);
        self.keep(sha256.to_owned(), webp.clone());
        Ok(webp)
    }

    /// Keeps `webp` in memory as the picture of the file hashed `sha256`.
    pub fn keep(&self, sha256: String, webp: Bytes) {
        self.latest.lock().unwrap().insert(sha256, webp);
    }
}

/// Writes `webp` to `kept`. A failure only means drawing it again later.
async fn write(kept: &Path, webp: &[u8]) {
    let _ = tokio::fs::create_dir_all(DRAWN_DIR).await;
    // Concurrent requests must never read a partially written picture.
    let temp = kept.with_extension(uuid::Uuid::new_v4().to_string());
    if tokio::fs::write(&temp, webp).await.is_err()
        || tokio::fs::rename(&temp, kept).await.is_err()
    {
        let _ = tokio::fs::remove_file(&temp).await;
    }
}

/// The RIFF length excludes the first eight bytes. Redraw truncated files
/// left in the cache by interrupted writes.
fn complete(bytes: &[u8]) -> bool {
    if bytes.len() <= 12
        || !bytes.starts_with(b"RIFF")
        || &bytes[8..12] != b"WEBP"
    {
        return false;
    }
    let size = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    bytes.len() - 8 == size as usize
}

/// The thumbnails drawn last, at most `Latest::MOST`, about 30 KB each: one
/// for each build and palette viewed would grow without end as people
/// choose palettes of their own, so the oldest go first and are read from
/// disk if asked for again.
#[derive(Default)]
struct Latest {
    pictures: HashMap<String, Bytes>,
    order: VecDeque<String>,
}

impl Latest {
    const MOST: usize = 1000;

    fn get(&self, sha256: &str) -> Option<Bytes> {
        self.pictures.get(sha256).cloned()
    }

    fn insert(&mut self, sha256: String, webp: Bytes) {
        if self.pictures.insert(sha256.clone(), webp).is_none() {
            self.order.push_back(sha256);
        }
        while self.order.len() > Self::MOST {
            if let Some(oldest) = self.order.pop_front() {
                self.pictures.remove(&oldest);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use tiny_skia::Pixmap;

    use super::*;

    #[test]
    fn rejects_incomplete_thumbnails() {
        let picture = super::super::webp(&Pixmap::new(8, 8).unwrap());
        assert!(complete(&picture));
        assert!(!complete(&picture[..picture.len() - 1]));
        assert!(!complete(&[]));
    }

    #[test]
    fn the_oldest_thumbnail_goes_first() {
        let mut latest = Latest::default();
        for i in 0..=Latest::MOST {
            latest.insert(i.to_string(), Bytes::from_static(b"webp"));
        }
        assert!(latest.get("0").is_none());
        assert!(latest.get("1").is_some());
        assert!(latest.get(&Latest::MOST.to_string()).is_some());
    }
}
