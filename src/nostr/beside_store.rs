// SPDX-License-Identifier: MIT

//! Small files kept in the event store's directory: what is known about
//! the store, or was learned along with what is in it, that is no event
//! and so has no place in it.
//!
//! Each is one value, written as JSON. What can't be read is as good as
//! nothing: every one of them holds what can be asked for again. And a
//! file is written whole or not at all, so that a run that ends in the
//! middle of writing leaves the one that was there.
//!
//! Being in the store's directory, they go when the store does.

use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// What `path` says, or nothing if it says nothing that can be read.
pub async fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    match tokio::fs::read(path).await {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            tracing::warn!("{} could not be read, and is started over: {e}", path.display());
            T::default()
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => T::default(),
        Err(e) => {
            tracing::warn!("{} could not be read: {e}", path.display());
            T::default()
        }
    }
}

/// Write `kept` to `path`, whole or not at all.
pub async fn save<T: Serialize>(kept: &T, path: &Path) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(kept).map_err(std::io::Error::other)?;
    let partial = path.with_extension("json.partial");
    tokio::fs::write(&partial, bytes).await?;
    tokio::fs::rename(&partial, path).await
}
