//! Error type shared by every module.

use thiserror::Error;

/// Everything that can go wrong while guarding a repository.
#[derive(Debug, Error)]
pub enum Error {
    /// Filesystem failure, carrying the path that failed.
    #[error("io error on {path}: {source}")]
    Io {
        /// Path that could not be read or written.
        path: String,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// A manifest or cache file could not be parsed.
    #[error("parse error in {path}: {detail}")]
    Parse {
        /// File that failed to parse.
        path: String,
        /// What the parser complained about.
        detail: String,
    },
    /// The transport failed (DNS, TLS, timeout, connection refused).
    #[error("network error for {url}: {detail}")]
    Network {
        /// URL that failed.
        url: String,
        /// Transport message.
        detail: String,
    },
    /// The registry answered with an unexpected status.
    #[error("http error for {url}: {detail}")]
    Http {
        /// URL that failed.
        url: String,
        /// Status or body summary.
        detail: String,
    },
    /// A git subprocess failed.
    #[error("git failed in {repo}: {detail}")]
    Git {
        /// Repository path.
        repo: String,
        /// Combined stderr.
        detail: String,
    },
}

/// Convenience alias used across the crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Build an [`Error::Io`] from a path and an io error.
pub fn io(path: impl AsRef<std::path::Path>, source: std::io::Error) -> Error {
    Error::Io {
        path: path.as_ref().display().to_string(),
        source,
    }
}
