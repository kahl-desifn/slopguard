# slopguard

AI coding agents invent things. They declare dependencies that do not exist on any registry, leave
modules nothing imports, and open pull requests that are 90% lockfile. `slopguard` catches all three
in one pass, offline when you need it, and fails CI with a real exit code.

```console
$ slopguard deps .
MISSING  cargo  serde_json_helpers_rs   declared in Cargo.toml
checked 64 dependencies: 63 exist, 1 missing, 0 unknown
$ echo $?
1
```

## Quick start

```console
$ cargo install --path .
$ slopguard deps .                       # every declared dependency must exist in its registry
$ slopguard deadcode .                   # source files nothing else refers to
$ slopguard pr --base main --head HEAD   # diff size, generated files, oversized changes
```

Prebuilt binaries for Linux (static, musl) and Windows are on the
[releases page](https://github.com/kahl-desifn/slopguard/releases).

## What it checks

- **Hallucinated dependencies.** Reads `Cargo.toml`, `package.json`, `requirements.txt`,
  `pyproject.toml` and `go.mod`, then asks the matching registry (crates.io, npm, PyPI,
  `proxy.golang.org`). A 404 or 410 means the package does not exist; anything else is an error, not
  a pass. Path, git and workspace dependencies are skipped because no registry owns them.
- **Dead code.** Walks the tree, collects source files, and reports the ones no other source file
  mentions. Entry points, tests, examples, benches, fuzz targets and fixtures are exempt.
- **PR bloat.** Diffs a git range and separates hand-written lines from generated ones (lockfiles,
  `.min.js`, vendored trees), flags oversized files, and fails when hand-written additions pass a
  limit you set.

Registry answers are cached on disk for 7 days by default, so a normal CI run makes no network calls
at all. `--offline` answers from the cache only and reports `UNKNOWN` instead of guessing.

## Benchmarks

Machine: 1 vCPU, 1 GB RAM, Linux 7.3.4, rustc 1.100.1, release profile (`lto = "thin"`,
`codegen-units = 1`). Best of 3 runs, peak RSS from `VmHWM`. Full method and raw numbers in
[`docs/bench.txt`](docs/bench.txt).

| what | time | peak RSS |
| --- | --- | --- |
| dead code scan, 208-file repository (serde) | 4.4 ms | 4.1 MB |
| dead code scan, 105-file repository (ripgrep) | 4.6 ms | 4.8 MB |
| dependency check, 64 crates, cold cache, `--concurrency 8` | 1.1 s | |
| dependency check, 64 crates, cold cache, `--concurrency 1` | 9.3 s | |
| dependency check, warm cache or `--offline` | 0.002 s | |

## Accuracy

Dead code detection was measured on four real repositories: serde (208 files), express (142),
ripgrep (105) and flask (83). The first version flagged 135 files and every single one was a test,
example, bench or fuzz target. After exempting those directories and file suffixes the same four
repositories produce zero flags. Ten orphan Rust files injected into a copy of ripgrep were all
reported (10 of 10) with no other flags.

Dependency checks are validated three ways: a loopback HTTP server that answers 200 or 404
(deterministic, no network), a seeded offline cache, and one live run against crates.io in
`scripts/e2e.sh`.

## CLI

| command | what it does |
| --- | --- |
| `slopguard deps [path]` | Check every declared dependency against its registry |
| `slopguard deadcode [path]` | Report source files nothing else refers to |
| `slopguard pr --base <ref> --head <ref>` | Summarize a git range for bloat |
| `slopguard cache [--clear]` | Show or clear the registry cache |

| flag | commands | default | meaning |
| --- | --- | --- | --- |
| `--offline` | deps | off | Never touch the network; answer from the cache |
| `--cache-dir <path>` | deps, cache | `$SLOPGUARD_CACHE` or `~/.cache/slopguard` | Where registry answers live |
| `--ttl-hours <n>` | deps | 168 | How long a cached answer stays fresh |
| `--timeout-secs <n>` | deps | 10 | Per-request timeout |
| `--concurrency <n>` | deps | 8 | Registry lookups in flight at once |
| `--fail-on <missing\|unknown\|none>` | deps | missing | Which finding fails the run |
| `--allow` | deadcode | off | Always exit 0 |
| `--max-added <n>` | pr | 800 | Hand-written added lines allowed |
| `--json` | all | off | Machine-readable output |

Exit codes: `0` clean, `1` findings, `2` error (bad manifest, git failure, network failure).

## Architecture

```mermaid
flowchart LR
    CLI[main.rs<br/>clap] --> M[manifest.rs<br/>discover + parse]
    CLI --> D[deadcode.rs<br/>stem scan]
    CLI --> P[prbloat.rs<br/>git numstat]
    M --> R[registry.rs<br/>Cached&lt;HttpRegistry&gt;]
    R --> C[cache.rs<br/>disk cache]
    R --> HTTP[(crates.io<br/>npm / PyPI / Go)]
    R --> REP[report.rs<br/>text + JSON]
    D --> REP
    P --> REP
```

`Registry` is a trait: `HttpRegistry` talks to the network, `Cached` wraps any registry with the disk
cache and the offline switch, and the tests substitute a loopback server for the real registries.

## Use as a GitHub Action

```yaml
- uses: kahl-desifn/slopguard@v0.1.0
  with:
    path: .
    fail-on: missing
```

The action is **UNVERIFIED**: its metadata has not yet run on GitHub's infrastructure.

## Examples

Check a repository before committing, using only the cache:

```console
$ slopguard deps . --offline --fail-on unknown
```

Gate a pull request on hand-written size:

```console
$ slopguard pr --base origin/main --head HEAD --max-added 400
```

Find modules nothing imports in a Rust workspace:

```console
$ slopguard deadcode . --json | jq -r '.unreferenced[].path'
```

## Roadmap

- Resolve Cargo workspace inheritance and npm workspaces instead of skipping them.
- Compiler-grade dead code detection for Rust behind a `--precise` flag (cargo check output).
- GitHub Action with inline PR annotations.
- Per-ecosystem rate limiting so huge monorepos stay polite to public registries.

## Limitations

- The dead code rule is a filename-stem search, not compiler-grade reachability. Dynamic imports,
  macro-generated module trees and `#[path]` includes can hide a real reference, and a comment
  mentioning a file name counts as a reference.
- Registry answers are cached for 7 days by default (`--ttl-hours`); a package deleted from a registry
  inside that window still looks present.
- npm workspaces, Cargo workspace inheritance and Go `replace` directives are skipped rather than
  resolved.
- Go module paths are case-encoded for `proxy.golang.org`, but a module that only exists in a private
  proxy reports `UNKNOWN`.
- Windows and macOS builds of the CLI are unverified; only Linux was exercised end to end.

## UNVERIFIED

- The GitHub Action metadata (`action.yml`) has not been executed on GitHub.
- Dead code recall on real dead code: measured only on injected orphans, not on a repository with
  genuinely abandoned modules.

## License

MIT. See [LICENSE](LICENSE).
