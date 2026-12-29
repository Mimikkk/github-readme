//! Remembers what has been read, so that every run reads only what the agents added since the last one.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::collect::Found;

const FILE: &str = "collect.cache";
/// Change it whenever logs are read differently: a cache with another header is ignored, and everything is read again.
const HEADER: &[u8] = b"github-readme cache 1\n";
/// Agents copy responses into resumed sessions. Older ones are forgotten; their days are already saved.
const KEPT_SECONDS: i64 = 60 * 24 * 60 * 60;

#[derive(Default, Deserialize, Serialize)]
pub struct Cache {
    /// How many bytes of every log have been read.
    pub read: HashMap<PathBuf, u64>,
    pub found: Found,
}

impl Cache {
    pub fn load() -> Self {
        let bytes = fs::read(FILE).unwrap_or_default();
        bytes.strip_prefix(HEADER).and_then(|bytes| postcard::from_bytes(bytes).ok()).unwrap_or_default()
    }

    pub fn save(mut self, now: i64) -> Result<()> {
        self.read.retain(|path, _| path.exists());
        self.found.forget_before(now - KEPT_SECONDS);
        let bytes = postcard::to_extend(&self, HEADER.to_vec())?;
        // Renaming replaces the file at once, so an interrupted run cannot leave half of it.
        let unfinished = Path::new(FILE).with_extension("tmp");
        fs::write(&unfinished, bytes).and_then(|()| fs::rename(&unfinished, FILE)).context("cannot write the cache")
    }
}
