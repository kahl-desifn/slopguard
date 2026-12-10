//! slopguard: check a repository for hallucinated dependencies, dead code and PR bloat.

pub mod cache;
pub mod deadcode;
pub mod error;
pub mod manifest;
pub mod prbloat;
pub mod registry;
pub mod report;

/// User agent sent to registries; crates.io rejects requests without one.
pub const USER_AGENT: &str = concat!("slopguard/", env!("CARGO_PKG_VERSION"));
