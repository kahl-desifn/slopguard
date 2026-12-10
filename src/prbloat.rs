//! PR size and bloat analysis from git history.

use std::process::Command;

use serde::Serialize;

use crate::error::{Error, Result};

/// One changed file with its line counts.
#[derive(Debug, Clone, Serialize)]
pub struct ChangedFile {
    /// Path relative to the repository root.
    pub path: String,
    /// Added lines.
    pub added: u64,
    /// Deleted lines.
    pub deleted: u64,
    /// Whether the file looks generated or vendored.
    pub generated: bool,
}

/// Aggregate diff statistics for a range.
#[derive(Debug, Clone, Serialize)]
pub struct PrReport {
    /// Base revision that was compared against.
    pub base: String,
    /// Head revision that was compared.
    pub head: String,
    /// Files changed in the range.
    pub files_changed: usize,
    /// Total added lines.
    pub added: u64,
    /// Total deleted lines.
    pub deleted: u64,
    /// Added lines outside generated and vendored files.
    pub hand_written_added: u64,
    /// Every changed file, in git's order.
    pub files: Vec<ChangedFile>,
    /// Files exceeding the per-file threshold.
    pub oversized: Vec<ChangedFile>,
    /// Generated or vendored files in the range.
    pub generated: Vec<ChangedFile>,
}

const OVERSIZED_ADDED_LINES: u64 = 400;

const GENERATED_NAMES: [&str; 8] = [
    "Cargo.lock",
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "poetry.lock",
    "go.sum",
    "uv.lock",
    "composer.lock",
];

/// Compare `base...head` in `repo` and summarize the diff.
pub fn analyze(repo: &std::path::Path, base: &str, head: &str) -> Result<PrReport> {
    let range = format!("{base}...{head}");
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["diff", "--numstat", &range])
        .output()
        .map_err(|e| Error::Git {
            repo: repo.display().to_string(),
            detail: e.to_string(),
        })?;
    if !output.status.success() {
        return Err(Error::Git {
            repo: repo.display().to_string(),
            detail: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut report = PrReport {
        base: base.to_string(),
        head: head.to_string(),
        files_changed: 0,
        added: 0,
        deleted: 0,
        hand_written_added: 0,
        files: Vec::new(),
        oversized: Vec::new(),
        generated: Vec::new(),
    };
    for line in stdout.lines() {
        let mut parts = line.split('\t');
        let added = parts.next().unwrap_or_default();
        let deleted = parts.next().unwrap_or_default();
        let path = parts.next().unwrap_or_default();
        if path.is_empty() {
            continue;
        }
        let added = added.parse::<u64>().unwrap_or_default();
        let deleted = deleted.parse::<u64>().unwrap_or_default();
        let generated = is_generated(path);
        let file = ChangedFile {
            path: path.to_string(),
            added,
            deleted,
            generated,
        };
        report.files_changed += 1;
        report.added += added;
        report.deleted += deleted;
        if generated {
            report.generated.push(file.clone());
        } else {
            report.hand_written_added += added;
            if added > OVERSIZED_ADDED_LINES {
                report.oversized.push(file.clone());
            }
        }
        report.files.push(file);
    }
    Ok(report)
}

fn is_generated(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    if GENERATED_NAMES.contains(&name) {
        return true;
    }
    if name.ends_with(".min.js") || name.ends_with(".min.css") || name.ends_with(".snap") {
        return true;
    }
    [
        "vendor/",
        "node_modules/",
        "dist/",
        "target/",
        "third_party/",
    ]
    .iter()
    .any(|dir| path.starts_with(dir) || path.contains(&format!("/{dir}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_generated_files() {
        assert!(is_generated("Cargo.lock"));
        assert!(is_generated("web/app.min.js"));
        assert!(is_generated("vendor/lib/foo.c"));
        assert!(!is_generated("src/main.rs"));
    }
}
