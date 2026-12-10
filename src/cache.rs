//! On-disk registry response cache.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{io, Error, Result};
use crate::manifest::Ecosystem;
use crate::registry::Status;

/// One cached registry answer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    /// Answer recorded by the registry.
    pub status: Status,
    /// Unix seconds when the answer was recorded.
    pub checked_at: u64,
}

/// Directory-backed cache of registry answers.
#[derive(Debug, Clone)]
pub struct CacheStore {
    dir: PathBuf,
    ttl: Duration,
}

impl CacheStore {
    /// Create a store rooted at `dir` whose entries older than `ttl` are stale.
    pub fn new(dir: PathBuf, ttl: Duration) -> Self {
        Self { dir, ttl }
    }

    /// Default cache location: `$SLOPGUARD_CACHE`, else `$HOME/.cache/slopguard`.
    pub fn default_dir() -> PathBuf {
        if let Some(dir) = std::env::var_os("SLOPGUARD_CACHE") {
            return PathBuf::from(dir);
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".cache").join("slopguard");
        }
        PathBuf::from(".slopguard-cache")
    }

    /// Root directory of the cache.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, ecosystem: Ecosystem, name: &str) -> PathBuf {
        self.dir
            .join(ecosystem.label())
            .join(format!("{}.json", sanitize(name)))
    }

    /// Read a cached answer, if one exists and is parseable.
    pub fn get(&self, ecosystem: Ecosystem, name: &str) -> Result<Option<Entry>> {
        let path = self.path(ecosystem, name);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(io(&path, err)),
        };
        match serde_json::from_str::<Entry>(&text) {
            Ok(entry) => Ok(Some(entry)),
            Err(err) => Err(Error::Parse {
                path: path.display().to_string(),
                detail: err.to_string(),
            }),
        }
    }

    /// Record an answer for a dependency.
    pub fn put(&self, ecosystem: Ecosystem, name: &str, status: Status) -> Result<()> {
        let path = self.path(ecosystem, name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| io(parent, e))?;
        }
        let entry = Entry {
            status,
            checked_at: now_unix(),
        };
        let body = serde_json::to_string_pretty(&entry).map_err(|e| Error::Parse {
            path: path.display().to_string(),
            detail: e.to_string(),
        })?;
        fs::write(&path, body).map_err(|e| io(&path, e))
    }

    /// Whether an entry is older than the configured time-to-live.
    pub fn is_stale(&self, entry: &Entry) -> bool {
        now_unix().saturating_sub(entry.checked_at) > self.ttl.as_secs()
    }

    /// Number of cached answers.
    pub fn count(&self) -> Result<usize> {
        let mut total = 0;
        for ecosystem in [
            Ecosystem::Cargo,
            Ecosystem::Npm,
            Ecosystem::Pypi,
            Ecosystem::Go,
        ] {
            let dir = self.dir.join(ecosystem.label());
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => return Err(io(&dir, err)),
            };
            for entry in entries {
                let entry = entry.map_err(|e| io(&dir, e))?;
                if entry.path().extension().and_then(|e| e.to_str()) == Some("json") {
                    total += 1;
                }
            }
        }
        Ok(total)
    }

    /// Delete every cached answer.
    pub fn clear(&self) -> Result<()> {
        match fs::remove_dir_all(&self.dir) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(io(&self.dir, err)),
        }
    }
}

fn sanitize(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push('_');
    }
    out
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_entries() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = CacheStore::new(dir.path().to_path_buf(), Duration::from_secs(60));
        store
            .put(Ecosystem::Cargo, "serde", Status::Exists)
            .expect("write entry");
        let entry = store
            .get(Ecosystem::Cargo, "serde")
            .expect("read entry")
            .expect("entry exists");
        assert_eq!(entry.status, Status::Exists);
        assert!(!store.is_stale(&entry));
        assert_eq!(store.count().expect("count"), 1);
        store.clear().expect("clear");
        assert!(store
            .get(Ecosystem::Cargo, "serde")
            .expect("read")
            .is_none());
    }

    #[test]
    fn sanitizes_go_module_paths() {
        assert_eq!(sanitize("github.com/spf13/cobra"), "github.com_spf13_cobra");
    }
}
