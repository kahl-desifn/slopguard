//! Heuristic detection of source files nothing else refers to.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{io, Result};

/// A source file that no other file mentions.
#[derive(Debug, Clone, Serialize)]
pub struct DeadFile {
    /// Path relative to the scanned root.
    pub path: String,
    /// File size in bytes.
    pub bytes: u64,
}

/// Result of scanning a tree.
#[derive(Debug, Clone, Serialize)]
pub struct DeadCodeReport {
    /// Number of source files examined.
    pub scanned: usize,
    /// Files that look unreferenced.
    pub unreferenced: Vec<DeadFile>,
}

const SOURCE_EXTENSIONS: [&str; 7] = ["rs", "ts", "tsx", "js", "jsx", "py", "go"];
const SKIP_DIRS: [&str; 9] = [
    ".git",
    "target",
    "node_modules",
    "dist",
    "build",
    "vendor",
    "venv",
    ".venv",
    "__pycache__",
];
const ENTRY_FILES: [&str; 11] = [
    "main.rs",
    "lib.rs",
    "mod.rs",
    "build.rs",
    "index.js",
    "index.ts",
    "index.tsx",
    "main.go",
    "setup.py",
    "conftest.py",
    "__init__.py",
];
const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Directory names whose contents are entry points by construction: each file
/// there is compiled or executed on its own rather than imported by another file.
const TEST_DIRS: [&str; 8] = [
    "test",
    "tests",
    "examples",
    "benches",
    "fuzz",
    "fuzz_targets",
    "__tests__",
    "fixtures",
];
/// File suffixes that mark a test or example regardless of its directory.
const TEST_FILE_SUFFIXES: [&str; 9] = [
    "_test.rs",
    "_tests.rs",
    "_test.py",
    "_spec.rs",
    ".test.ts",
    ".test.tsx",
    ".test.js",
    ".spec.js",
    ".spec.ts",
];

/// Scan `root` for source files that no other source file refers to.
///
/// The rule is a filename-stem search across the repository: a file counts as
/// referenced when another file contains its stem. Entry points, tests,
/// examples and benches are exempt.
pub fn scan(root: &Path) -> Result<DeadCodeReport> {
    let mut files = Vec::new();
    collect(root, &mut files)?;
    let mut contents: BTreeMap<PathBuf, String> = BTreeMap::new();
    for path in &files {
        if let Ok(text) = fs::read_to_string(path) {
            contents.insert(path.clone(), text);
        }
    }
    let mut unreferenced = Vec::new();
    for path in &files {
        let rel = relative(root, path);
        if is_exempt(&rel) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if stem.len() < 3 {
            continue;
        }
        let referenced = contents
            .iter()
            .any(|(other, text)| other != path && text.contains(stem));
        if !referenced {
            let bytes = fs::metadata(path).map(|m| m.len()).unwrap_or_default();
            unreferenced.push(DeadFile { path: rel, bytes });
        }
    }
    Ok(DeadCodeReport {
        scanned: files.len(),
        unreferenced,
    })
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let entries = fs::read_dir(dir).map_err(|e| io(dir, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| io(dir, e))?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|e| io(&path, e))?;
        if file_type.is_dir() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if SKIP_DIRS.contains(&name) {
                continue;
            }
            collect(&path, out)?;
        } else if file_type.is_file() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            if !SOURCE_EXTENSIONS.contains(&ext) {
                continue;
            }
            let size = entry.metadata().map(|m| m.len()).unwrap_or_default();
            if size > MAX_FILE_BYTES {
                continue;
            }
            out.push(path);
        }
    }
    Ok(())
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn is_exempt(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if ENTRY_FILES.contains(&name) {
        return true;
    }
    if TEST_FILE_SUFFIXES
        .iter()
        .any(|suffix| name.ends_with(suffix))
    {
        return true;
    }
    if name.starts_with("test_") {
        return true;
    }
    rel.split('/').any(|segment| TEST_DIRS.contains(&segment))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_unreferenced_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let src = dir.path().join("src");
        fs::create_dir_all(&src).expect("mkdir");
        fs::write(
            src.join("main.rs"),
            "mod used;\nfn main() { used::go(); }\n",
        )
        .expect("write");
        fs::write(src.join("used.rs"), "pub fn go() {}\n").expect("write");
        fs::write(src.join("orphan_module.rs"), "pub fn nothing() {}\n").expect("write");
        let report = scan(dir.path()).expect("scan");
        let paths: Vec<&str> = report
            .unreferenced
            .iter()
            .map(|f| f.path.as_str())
            .collect();
        assert_eq!(paths, ["src/orphan_module.rs"]);
    }

    #[test]
    fn ignores_nested_test_directories() {
        let dir = tempfile::tempdir().expect("temp dir");
        let nested = dir.path().join("crate/tests/regression");
        fs::create_dir_all(&nested).expect("mkdir");
        fs::write(nested.join("issue2565.rs"), "#[test] fn t() {}\n").expect("write");
        fs::create_dir_all(dir.path().join("crate/benches")).expect("mkdir");
        fs::write(
            dir.path().join("crate/benches/workloads.rs"),
            "fn main() {}\n",
        )
        .expect("write");
        let report = scan(dir.path()).expect("scan");
        assert!(report.unreferenced.is_empty());
    }

    #[test]
    fn ignores_entry_points_and_tests() {
        let dir = tempfile::tempdir().expect("temp dir");
        fs::write(dir.path().join("main.rs"), "fn main() {}\n").expect("write");
        fs::create_dir_all(dir.path().join("tests")).expect("mkdir");
        fs::write(dir.path().join("tests/it.rs"), "#[test] fn t() {}\n").expect("write");
        let report = scan(dir.path()).expect("scan");
        assert!(report.unreferenced.is_empty());
    }
}
