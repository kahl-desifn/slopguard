//! Discovery and parsing of dependency manifests.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{io, Error, Result};

/// Package ecosystem a dependency belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Ecosystem {
    /// Rust / crates.io.
    Cargo,
    /// JavaScript / npm.
    Npm,
    /// Python / PyPI.
    Pypi,
    /// Go modules.
    Go,
}

impl Ecosystem {
    /// Short label used in output and cache paths.
    pub fn label(self) -> &'static str {
        match self {
            Self::Cargo => "cargo",
            Self::Npm => "npm",
            Self::Pypi => "pypi",
            Self::Go => "go",
        }
    }

    /// Parse a label produced by [`Ecosystem::label`].
    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "cargo" => Some(Self::Cargo),
            "npm" => Some(Self::Npm),
            "pypi" => Some(Self::Pypi),
            "go" => Some(Self::Go),
            _ => None,
        }
    }

    /// Registry lookup name for a declared dependency.
    pub fn registry_name(self, name: &str) -> String {
        match self {
            Self::Pypi => normalize_pypi(name),
            _ => name.trim().to_string(),
        }
    }
}

/// Normalize a Python distribution name the way PyPI does (PEP 503).
pub fn normalize_pypi(name: &str) -> String {
    let lowered = name.trim().to_lowercase();
    let mut out = String::with_capacity(lowered.len());
    let mut last_dash = false;
    for ch in lowered.chars() {
        if ch == '-' || ch == '_' || ch == '.' {
            if !last_dash {
                out.push('-');
                last_dash = true;
            }
        } else {
            out.push(ch);
            last_dash = false;
        }
    }
    out
}

/// A single declared dependency.
#[derive(Debug, Clone, Serialize)]
pub struct Dependency {
    /// Name as declared.
    pub name: String,
    /// Version requirement as declared, empty when unversioned.
    pub requirement: String,
    /// Ecosystem of the registry to ask.
    pub ecosystem: Ecosystem,
    /// Whether the dependency is only used for development.
    pub dev: bool,
    /// Manifest the dependency was declared in.
    pub manifest: String,
}

/// Manifests slopguard understands.
const MANIFESTS: [&str; 5] = [
    "Cargo.toml",
    "package.json",
    "requirements.txt",
    "pyproject.toml",
    "go.mod",
];

/// Find every supported manifest directly inside `root`.
pub fn discover(root: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let entries = fs::read_dir(root).map_err(|e| io(root, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| io(root, e))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if MANIFESTS.contains(&name) {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

/// Parse one manifest into its declared dependencies.
pub fn parse(path: &Path) -> Result<Vec<Dependency>> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();
    let text = fs::read_to_string(path).map_err(|e| io(path, e))?;
    let manifest = path.display().to_string();
    match name.as_str() {
        "Cargo.toml" => parse_cargo(&text, &manifest),
        "pyproject.toml" => parse_pyproject(&text, &manifest),
        "package.json" => parse_package_json(&text, &manifest),
        "requirements.txt" => Ok(parse_requirements(&text, &manifest)),
        "go.mod" => Ok(parse_go_mod(&text, &manifest)),
        other => Err(Error::Parse {
            path: manifest,
            detail: format!("unsupported manifest {other}"),
        }),
    }
}

fn parse_cargo(text: &str, manifest: &str) -> Result<Vec<Dependency>> {
    let value: toml::Value = toml::from_str(text).map_err(|e| Error::Parse {
        path: manifest.to_string(),
        detail: e.to_string(),
    })?;
    let mut deps = Vec::new();
    for (section, dev) in [
        ("dependencies", false),
        ("dev-dependencies", true),
        ("build-dependencies", true),
    ] {
        let Some(table) = value.get(section).and_then(toml::Value::as_table) else {
            continue;
        };
        for (name, spec) in table {
            match spec {
                toml::Value::String(version) => deps.push(Dependency {
                    name: name.clone(),
                    requirement: version.clone(),
                    ecosystem: Ecosystem::Cargo,
                    dev,
                    manifest: manifest.to_string(),
                }),
                toml::Value::Table(t) => {
                    if t.contains_key("path")
                        || t.contains_key("git")
                        || t.contains_key("workspace")
                    {
                        continue;
                    }
                    let requirement = t
                        .get("version")
                        .and_then(toml::Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    deps.push(Dependency {
                        name: name.clone(),
                        requirement,
                        ecosystem: Ecosystem::Cargo,
                        dev,
                        manifest: manifest.to_string(),
                    });
                }
                _ => continue,
            }
        }
    }
    Ok(deps)
}

fn parse_pyproject(text: &str, manifest: &str) -> Result<Vec<Dependency>> {
    let value: toml::Value = toml::from_str(text).map_err(|e| Error::Parse {
        path: manifest.to_string(),
        detail: e.to_string(),
    })?;
    let mut deps = Vec::new();
    let project = value.get("project");
    if let Some(list) = project
        .and_then(|p| p.get("dependencies"))
        .and_then(toml::Value::as_array)
    {
        for item in list {
            if let Some(spec) = item.as_str() {
                if let Some(dep) = parse_requirement_line(spec, manifest, false) {
                    deps.push(dep);
                }
            }
        }
    }
    if let Some(extras) = project
        .and_then(|p| p.get("optional-dependencies"))
        .and_then(toml::Value::as_table)
    {
        for (_, list) in extras {
            if let Some(items) = list.as_array() {
                for item in items {
                    if let Some(spec) = item.as_str() {
                        if let Some(dep) = parse_requirement_line(spec, manifest, true) {
                            deps.push(dep);
                        }
                    }
                }
            }
        }
    }
    Ok(deps)
}

fn parse_package_json(text: &str, manifest: &str) -> Result<Vec<Dependency>> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| Error::Parse {
        path: manifest.to_string(),
        detail: e.to_string(),
    })?;
    let mut deps = Vec::new();
    for (section, dev) in [("dependencies", false), ("devDependencies", true)] {
        let Some(obj) = value.get(section).and_then(serde_json::Value::as_object) else {
            continue;
        };
        for (name, spec) in obj {
            let requirement = spec.as_str().unwrap_or_default();
            if is_local_npm_spec(requirement) {
                continue;
            }
            deps.push(Dependency {
                name: name.clone(),
                requirement: requirement.to_string(),
                ecosystem: Ecosystem::Npm,
                dev,
                manifest: manifest.to_string(),
            });
        }
    }
    Ok(deps)
}

fn is_local_npm_spec(spec: &str) -> bool {
    let s = spec.trim();
    const LOCAL_PREFIXES: [&str; 8] = [
        "file:",
        "link:",
        "portal:",
        "patch:",
        "workspace:",
        "git+",
        "git:",
        "http",
    ];
    LOCAL_PREFIXES.iter().any(|p| s.starts_with(p))
}

fn parse_requirements(text: &str, manifest: &str) -> Vec<Dependency> {
    text.lines()
        .filter_map(|line| parse_requirement_line(line, manifest, false))
        .collect()
}

fn parse_requirement_line(line: &str, manifest: &str, dev: bool) -> Option<Dependency> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('-') {
        return None;
    }
    if trimmed.starts_with("git+") || trimmed.starts_with("http") || trimmed.starts_with('.') {
        return None;
    }
    let without_comment = trimmed.split('#').next().unwrap_or(trimmed).trim();
    let without_marker = without_comment
        .split(';')
        .next()
        .unwrap_or(without_comment)
        .trim();
    let name_part = without_marker
        .split(|c: char| c.is_whitespace() || matches!(c, '=' | '<' | '>' | '~' | '!' | '[' | '('))
        .next()
        .unwrap_or_default()
        .trim();
    if name_part.is_empty() {
        return None;
    }
    let after_name = &without_marker[name_part.len()..];
    let after_extras = match after_name.strip_prefix('[') {
        Some(rest) => match rest.find(']') {
            Some(index) => &rest[index + 1..],
            None => after_name,
        },
        None => after_name,
    };
    Some(Dependency {
        name: name_part.to_string(),
        requirement: after_extras.trim().to_string(),
        ecosystem: Ecosystem::Pypi,
        dev,
        manifest: manifest.to_string(),
    })
}

fn parse_go_mod(text: &str, manifest: &str) -> Vec<Dependency> {
    let mut deps = Vec::new();
    let mut in_require = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("require (") {
            in_require = true;
            continue;
        }
        if in_require && line == ")" {
            in_require = false;
            continue;
        }
        let (candidate, indirect) = if let Some(rest) = line.strip_prefix("require ") {
            (rest.trim(), false)
        } else if in_require {
            let indirect = line.contains("// indirect");
            (line.split("//").next().unwrap_or(line).trim(), indirect)
        } else {
            continue;
        };
        if candidate.is_empty() || candidate.starts_with('(') || candidate.starts_with(')') {
            continue;
        }
        let mut parts = candidate.split_whitespace();
        let Some(name) = parts.next() else {
            continue;
        };
        let requirement = parts.next().unwrap_or_default().to_string();
        if name == "require" {
            continue;
        }
        deps.push(Dependency {
            name: name.to_string(),
            requirement,
            ecosystem: Ecosystem::Go,
            dev: indirect,
            manifest: manifest.to_string(),
        });
    }
    deps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_pypi_names() {
        assert_eq!(normalize_pypi("Zope.Interface"), "zope-interface");
        assert_eq!(normalize_pypi("my__pkg"), "my-pkg");
    }

    #[test]
    fn parses_cargo_tables_and_strings() {
        let text = r#"
[dependencies]
serde = "1"
reqwest = { version = "0.12", features = ["json"] }
local = { path = "../local" }
fromgit = { git = "https://example.com/x.git" }

[dev-dependencies]
tempfile = "3"
"#;
        let deps = parse_cargo(text, "Cargo.toml").expect("cargo manifest parses");
        let names: Vec<&str> = deps.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["reqwest", "serde", "tempfile"]);
        assert!(deps[2].dev);
    }

    #[test]
    fn parses_npm_and_skips_local_specs() {
        let text = r#"{"dependencies":{"left-pad":"1.3.0","local":"file:../local"},"devDependencies":{"vitest":"^1"}}"#;
        let deps = parse_package_json(text, "package.json").expect("package json parses");
        let names: Vec<&str> = deps.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["left-pad", "vitest"]);
    }

    #[test]
    fn parses_requirements_with_extras_and_markers() {
        let text = "# comment\nrequests[socks]==2.31.0\nFlask>=2.0 ; python_version>'3.8'\n-e .\n";
        let deps = parse_requirements(text, "requirements.txt");
        let names: Vec<&str> = deps.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["requests", "Flask"]);
        assert_eq!(deps[0].requirement, "==2.31.0");
    }

    #[test]
    fn parses_go_require_block() {
        let text = "module example.com/app\n\ngo 1.22\n\nrequire (\n\tgithub.com/spf13/cobra v1.8.0\n\tgolang.org/x/text v0.14.0 // indirect\n)\n";
        let deps = parse_go_mod(text, "go.mod");
        assert_eq!(deps.len(), 2);
        assert_eq!(deps[1].name, "golang.org/x/text");
        assert!(deps[1].dev);
    }
}
