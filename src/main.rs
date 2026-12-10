//! Command-line entry point for slopguard.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};

use slopguard::cache::CacheStore;
use slopguard::deadcode;
use slopguard::manifest;
use slopguard::prbloat;
use slopguard::registry::{Cached, HttpRegistry, Registry};
use slopguard::report::{self, DepReport};

#[derive(Parser)]
#[command(
    name = "slopguard",
    version,
    about = "Guard a repository against hallucinated dependencies, dead code and PR bloat"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check that every declared dependency exists in its registry
    Deps(DepsArgs),
    /// Report source files nothing else in the repository refers to
    Deadcode(DeadcodeArgs),
    /// Summarize a git range for PR bloat
    Pr(PrArgs),
    /// Inspect or clear the registry cache
    Cache(CacheArgs),
}

#[derive(Args)]
struct DepsArgs {
    /// Directory holding the manifests
    #[arg(default_value = ".")]
    path: PathBuf,
    /// Never touch the network; answer from the cache only
    #[arg(long)]
    offline: bool,
    /// Cache directory (defaults to $SLOPGUARD_CACHE or ~/.cache/slopguard)
    #[arg(long)]
    cache_dir: Option<PathBuf>,
    /// Hours a cached registry answer stays fresh
    #[arg(long, default_value_t = 168)]
    ttl_hours: u64,
    /// Per-request timeout in seconds
    #[arg(long, default_value_t = 10)]
    timeout_secs: u64,
    /// Emit JSON instead of text
    #[arg(long)]
    json: bool,
    /// How many registry lookups may be in flight at once
    #[arg(long, default_value_t = 8)]
    concurrency: usize,
    /// Which finding fails the run
    #[arg(long, value_enum, default_value_t = FailOn::Missing)]
    fail_on: FailOn,
}

#[derive(Clone, Copy, ValueEnum)]
enum FailOn {
    /// Fail when a dependency does not exist
    Missing,
    /// Fail when a dependency does not exist or could not be checked
    Unknown,
    /// Never fail on findings
    None,
}

#[derive(Args)]
struct DeadcodeArgs {
    /// Repository root to scan
    #[arg(default_value = ".")]
    path: PathBuf,
    /// Emit JSON instead of text
    #[arg(long)]
    json: bool,
    /// Always exit 0, even when unreferenced files are found
    #[arg(long)]
    allow: bool,
}

#[derive(Args)]
struct PrArgs {
    /// Repository to inspect
    #[arg(default_value = ".")]
    path: PathBuf,
    /// Base revision of the range
    #[arg(long)]
    base: String,
    /// Head revision of the range
    #[arg(long)]
    head: String,
    /// Added hand-written lines allowed before the run fails
    #[arg(long, default_value_t = 800)]
    max_added: u64,
    /// Emit JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct CacheArgs {
    /// Cache directory (defaults to $SLOPGUARD_CACHE or ~/.cache/slopguard)
    #[arg(long)]
    cache_dir: Option<PathBuf>,
    /// Delete every cached answer
    #[arg(long)]
    clear: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("slopguard: {err:#}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: Cli) -> Result<u8> {
    match cli.command {
        Command::Deps(args) => run_deps(&args),
        Command::Deadcode(args) => run_deadcode(&args),
        Command::Pr(args) => run_pr(&args),
        Command::Cache(args) => run_cache(&args),
    }
}

fn run_deps(args: &DepsArgs) -> Result<u8> {
    let manifests = manifest::discover(&args.path)
        .with_context(|| format!("scanning {} for manifests", args.path.display()))?;
    if manifests.is_empty() {
        eprintln!(
            "slopguard: no supported manifest in {}",
            args.path.display()
        );
        return Ok(2);
    }
    let mut dependencies = Vec::new();
    for path in &manifests {
        let parsed =
            manifest::parse(path).with_context(|| format!("parsing {}", path.display()))?;
        dependencies.extend(parsed);
    }
    let store = CacheStore::new(
        args.cache_dir
            .clone()
            .unwrap_or_else(CacheStore::default_dir),
        Duration::from_secs(args.ttl_hours.saturating_mul(3600)),
    );
    let http = HttpRegistry::new(Duration::from_secs(args.timeout_secs))
        .context("building the HTTP registry client")?;
    let registry = Cached::new(http, store, args.offline);
    let findings = check_all(&registry, &dependencies, args.concurrency)?;
    let report = DepReport::from_findings(findings);
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", report.text());
    }
    let failed = match args.fail_on {
        FailOn::None => false,
        FailOn::Missing => !report.missing.is_empty(),
        FailOn::Unknown => !report.missing.is_empty() || !report.unknown.is_empty(),
    };
    Ok(u8::from(failed))
}

/// Check every dependency, spreading registry lookups across worker threads.
///
/// Registry answers are network-bound and independent, so a repository with
/// hundreds of dependencies would otherwise spend most of its time waiting.
/// Results are re-ordered to match the manifest order.
fn check_all(
    registry: &(dyn Registry + Sync),
    dependencies: &[manifest::Dependency],
    concurrency: usize,
) -> Result<Vec<report::DepFinding>> {
    if dependencies.is_empty() {
        return Ok(Vec::new());
    }
    // The work is network-bound, so the worker count is a request budget rather
    // than a CPU count: one core can keep many sockets waiting at once.
    let workers = concurrency.clamp(1, 32).min(dependencies.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let collected = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            handles.push(scope.spawn(|| {
                let mut local: Vec<(usize, Result<report::DepFinding>)> = Vec::new();
                loop {
                    let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(dependency) = dependencies.get(index) else {
                        break;
                    };
                    let outcome = registry
                        .check(dependency)
                        .map(|verdict| report::finding(dependency, verdict))
                        .map_err(|err| anyhow::anyhow!("checking {}: {err}", dependency.name));
                    local.push((index, outcome));
                }
                local
            }));
        }
        let mut merged: Vec<(usize, Result<report::DepFinding>)> = Vec::new();
        for handle in handles {
            match handle.join() {
                Ok(local) => merged.extend(local),
                Err(_) => return Err(anyhow::anyhow!("a registry worker thread panicked")),
            }
        }
        Ok(merged)
    })?;
    let mut ordered = collected;
    ordered.sort_by_key(|(index, _)| *index);
    let mut findings = Vec::with_capacity(ordered.len());
    for (_, outcome) in ordered {
        findings.push(outcome?);
    }
    Ok(findings)
}

fn run_deadcode(args: &DeadcodeArgs) -> Result<u8> {
    let report =
        deadcode::scan(&args.path).with_context(|| format!("scanning {}", args.path.display()))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", report::deadcode_text(&report));
    }
    let failed = !args.allow && !report.unreferenced.is_empty();
    Ok(u8::from(failed))
}

fn run_pr(args: &PrArgs) -> Result<u8> {
    let report = prbloat::analyze(&args.path, &args.base, &args.head)
        .with_context(|| format!("diffing {}...{}", args.base, args.head))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", report::pr_text(&report));
    }
    let failed = report.hand_written_added > args.max_added;
    Ok(u8::from(failed))
}

fn run_cache(args: &CacheArgs) -> Result<u8> {
    let store = CacheStore::new(
        args.cache_dir
            .clone()
            .unwrap_or_else(CacheStore::default_dir),
        Duration::from_secs(168 * 3600),
    );
    if args.clear {
        store.clear().context("clearing the cache")?;
        println!("cache cleared: {}", store.dir().display());
        return Ok(0);
    }
    let count = store.count().context("counting cached answers")?;
    println!("cache {}: {count} entries", store.dir().display());
    Ok(0)
}
