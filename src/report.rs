//! Rendering of findings for humans and machines.

use serde::Serialize;

use crate::deadcode::DeadCodeReport;
use crate::manifest::Dependency;
use crate::prbloat::PrReport;
use crate::registry::{Source, Status, Verdict};

/// One dependency and the verdict for it.
#[derive(Debug, Clone, Serialize)]
pub struct DepFinding {
    /// Dependency name as declared.
    pub name: String,
    /// Ecosystem label.
    pub ecosystem: &'static str,
    /// Declared version requirement.
    pub requirement: String,
    /// Whether the dependency is development-only.
    pub dev: bool,
    /// Manifest it came from.
    pub manifest: String,
    /// Registry verdict.
    pub status: Status,
    /// How the verdict was obtained.
    pub source: Source,
}

/// Everything the dependency check found.
#[derive(Debug, Clone, Serialize)]
pub struct DepReport {
    /// Dependencies checked.
    pub checked: usize,
    /// Dependencies confirmed by their registry.
    pub exists: usize,
    /// Dependencies the registry does not know.
    pub missing: Vec<DepFinding>,
    /// Dependencies with no answer.
    pub unknown: Vec<DepFinding>,
}

impl DepReport {
    /// Build a report from findings.
    pub fn from_findings(findings: Vec<DepFinding>) -> Self {
        let checked = findings.len();
        let mut exists = 0;
        let mut missing = Vec::new();
        let mut unknown = Vec::new();
        for finding in findings {
            match finding.status {
                Status::Exists => exists += 1,
                Status::Missing => missing.push(finding),
                Status::Unknown => unknown.push(finding),
            }
        }
        Self {
            checked,
            exists,
            missing,
            unknown,
        }
    }

    /// Human-readable rendering, one line per finding.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for finding in &self.missing {
            out.push_str(&format!(
                "MISSING  {:<5}  {:<32}  declared in {}\n",
                finding.ecosystem, finding.name, finding.manifest
            ));
        }
        for finding in &self.unknown {
            out.push_str(&format!(
                "UNKNOWN  {:<5}  {:<32}  no registry answer ({})\n",
                finding.ecosystem,
                finding.name,
                source_label(finding.source)
            ));
        }
        out.push_str(&format!(
            "checked {} dependencies: {} exist, {} missing, {} unknown\n",
            self.checked,
            self.exists,
            self.missing.len(),
            self.unknown.len()
        ));
        out
    }
}

/// Label for where a verdict came from.
pub fn source_label(source: Source) -> &'static str {
    match source {
        Source::Network => "network",
        Source::Cache => "cache",
        Source::Offline => "offline",
    }
}

/// Build a finding for one dependency.
pub fn finding(dependency: &Dependency, verdict: Verdict) -> DepFinding {
    DepFinding {
        name: dependency.name.clone(),
        ecosystem: dependency.ecosystem.label(),
        requirement: dependency.requirement.clone(),
        dev: dependency.dev,
        manifest: dependency.manifest.clone(),
        status: verdict.status,
        source: verdict.source,
    }
}

/// Text rendering for a dead-code report.
pub fn deadcode_text(report: &DeadCodeReport) -> String {
    let mut out = String::new();
    for file in &report.unreferenced {
        out.push_str(&format!(
            "UNREFERENCED  {} ({} bytes)\n",
            file.path, file.bytes
        ));
    }
    out.push_str(&format!(
        "scanned {} source files: {} unreferenced\n",
        report.scanned,
        report.unreferenced.len()
    ));
    out
}

/// Text rendering for a PR report.
pub fn pr_text(report: &PrReport) -> String {
    let mut out = format!(
        "diff {}...{}: {} files, +{} -{} ({} added outside generated files)\n",
        report.base,
        report.head,
        report.files_changed,
        report.added,
        report.deleted,
        report.hand_written_added
    );
    for file in &report.oversized {
        out.push_str(&format!(
            "OVERSIZED     {} (+{} lines)\n",
            file.path, file.added
        ));
    }
    for file in &report.generated {
        out.push_str(&format!(
            "GENERATED     {} (+{} -{})\n",
            file.path, file.added, file.deleted
        ));
    }
    out
}
