//! Registry existence checks with timeouts, caching and an offline mode.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::cache::CacheStore;
use crate::error::{Error, Result};
use crate::manifest::{Dependency, Ecosystem};
use crate::USER_AGENT;

/// Whether a declared dependency exists in its registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// The registry knows this name.
    Exists,
    /// The registry answered 404/410: the name does not exist.
    Missing,
    /// No answer was available (offline, no cache, or a registry error).
    Unknown,
}

impl Status {
    /// Stable machine-readable label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Exists => "exists",
            Self::Missing => "missing",
            Self::Unknown => "unknown",
        }
    }
}

/// Where a verdict came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Fresh registry lookup over the network.
    Network,
    /// Cached registry answer.
    Cache,
    /// Offline mode with no cached answer.
    Offline,
}

/// A verdict plus where it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Verdict {
    /// The answer.
    pub status: Status,
    /// How the answer was obtained.
    pub source: Source,
}

/// Anything that can answer "does this dependency exist?".
pub trait Registry {
    /// Check one dependency.
    fn check(&self, dependency: &Dependency) -> Result<Verdict>;
}

/// Registry backed by live HTTP calls.
#[derive(Debug, Clone)]
pub struct HttpRegistry {
    agent: ureq::Agent,
    base: Option<String>,
}

impl HttpRegistry {
    /// Build a registry that talks to the real registries.
    pub fn new(timeout: Duration) -> Result<Self> {
        Ok(Self {
            agent: build_agent(timeout)?,
            base: None,
        })
    }

    /// Build a registry that talks to `base` (used by tests and recorded fixtures).
    pub fn with_base(base: impl Into<String>, timeout: Duration) -> Result<Self> {
        Ok(Self {
            agent: build_agent(timeout)?,
            base: Some(base.into()),
        })
    }

    /// URL that answers whether `dependency` exists.
    pub fn url(&self, dependency: &Dependency) -> String {
        let name = dependency.ecosystem.registry_name(&dependency.name);
        if let Some(base) = &self.base {
            return format!(
                "{}/{}/{}",
                base.trim_end_matches('/'),
                dependency.ecosystem.label(),
                name
            );
        }
        match dependency.ecosystem {
            Ecosystem::Cargo => format!("https://crates.io/api/v1/crates/{name}"),
            Ecosystem::Npm => format!("https://registry.npmjs.org/{name}"),
            Ecosystem::Pypi => format!("https://pypi.org/pypi/{name}/json"),
            Ecosystem::Go => format!("https://proxy.golang.org/{}/@latest", encode_go_path(&name)),
        }
    }
}

/// Case-encode a Go module path the way `proxy.golang.org` expects: every
/// uppercase ASCII letter becomes `!` plus its lowercase form.
pub fn encode_go_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for ch in path.chars() {
        if ch.is_ascii_uppercase() {
            out.push('!');
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn build_agent(timeout: Duration) -> Result<ureq::Agent> {
    Ok(ureq::AgentBuilder::new()
        .timeout_connect(timeout)
        .timeout_read(timeout)
        .user_agent(USER_AGENT)
        .build())
}

impl Registry for HttpRegistry {
    fn check(&self, dependency: &Dependency) -> Result<Verdict> {
        let url = self.url(dependency);
        let status = match self.agent.get(&url).call() {
            Ok(_) => Status::Exists,
            Err(ureq::Error::Status(code, _)) if code == 404 || code == 410 => Status::Missing,
            Err(ureq::Error::Status(code, _)) => {
                return Err(Error::Http {
                    url,
                    detail: format!("unexpected HTTP {code}"),
                })
            }
            Err(ureq::Error::Transport(err)) => {
                return Err(Error::Network {
                    url,
                    detail: err.to_string(),
                })
            }
        };
        Ok(Verdict {
            status,
            source: Source::Network,
        })
    }
}

/// Wraps a registry with an on-disk cache and an offline switch.
#[derive(Debug, Clone)]
pub struct Cached<R: Registry> {
    inner: R,
    store: CacheStore,
    offline: bool,
}

impl<R: Registry> Cached<R> {
    /// Wrap `inner`, reading and writing answers through `store`.
    pub fn new(inner: R, store: CacheStore, offline: bool) -> Self {
        Self {
            inner,
            store,
            offline,
        }
    }

    /// Whether the wrapper refuses to touch the network.
    pub fn is_offline(&self) -> bool {
        self.offline
    }
}

impl<R: Registry> Registry for Cached<R> {
    fn check(&self, dependency: &Dependency) -> Result<Verdict> {
        let ecosystem = dependency.ecosystem;
        if let Some(entry) = self.store.get(ecosystem, &dependency.name)? {
            if self.offline || !self.store.is_stale(&entry) {
                return Ok(Verdict {
                    status: entry.status,
                    source: Source::Cache,
                });
            }
        }
        if self.offline {
            return Ok(Verdict {
                status: Status::Unknown,
                source: Source::Offline,
            });
        }
        let verdict = self.inner.check(dependency)?;
        if verdict.status != Status::Unknown {
            self.store
                .put(ecosystem, &dependency.name, verdict.status)?;
        }
        Ok(verdict)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(Status);

    impl Registry for Fixed {
        fn check(&self, _dependency: &Dependency) -> Result<Verdict> {
            Ok(Verdict {
                status: self.0,
                source: Source::Network,
            })
        }
    }

    fn dep(name: &str) -> Dependency {
        Dependency {
            name: name.to_string(),
            requirement: "1".to_string(),
            ecosystem: Ecosystem::Cargo,
            dev: false,
            manifest: "Cargo.toml".to_string(),
        }
    }

    #[test]
    fn encodes_uppercase_go_module_paths() {
        assert_eq!(
            encode_go_path("github.com/BurntSushi/toml"),
            "github.com/!burnt!sushi/toml"
        );
        assert_eq!(
            encode_go_path("github.com/spf13/cobra"),
            "github.com/spf13/cobra"
        );
    }

    #[test]
    fn offline_without_cache_is_unknown() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = CacheStore::new(dir.path().to_path_buf(), Duration::from_secs(60));
        let registry = Cached::new(Fixed(Status::Exists), store, true);
        let verdict = registry.check(&dep("serde")).expect("check");
        assert_eq!(verdict.status, Status::Unknown);
        assert_eq!(verdict.source, Source::Offline);
    }

    #[test]
    fn offline_with_cache_returns_cached_answer() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = CacheStore::new(dir.path().to_path_buf(), Duration::from_secs(60));
        store
            .put(Ecosystem::Cargo, "ghost-crate", Status::Missing)
            .expect("seed cache");
        let registry = Cached::new(Fixed(Status::Exists), store, true);
        let verdict = registry.check(&dep("ghost-crate")).expect("check");
        assert_eq!(verdict.status, Status::Missing);
        assert_eq!(verdict.source, Source::Cache);
    }
}
