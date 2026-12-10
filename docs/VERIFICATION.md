# Verification log

Every claim below comes from a command that was actually run in this environment. Raw output lives in `docs/evidence/`.

## What was verified

| Claim | How | Evidence |
| --- | --- | --- |
| A hallucinated dependency is reported and fails the run | release binary, `--offline` against a seeded cache, exit code 1 | `docs/evidence/e2e.txt` checks 03-06 |
| A real dependency passes | same run, exit code 0 | `docs/evidence/e2e.txt` checks 01-02 |
| Offline mode never touches the network | integration test pointing the client at a closed port | `tests/registry_http.rs::offline_never_calls_the_network` |
| Live registry lookups work against crates.io | release binary with a cold cache and no `--offline` | `docs/evidence/live-registry.txt` |
| Cache hit avoids the second request | loopback mock server that serves exactly one request | `tests/registry_http.rs::second_lookup_comes_from_cache` |
| 404/410 means missing, other statuses are errors | loopback mock server | `tests/registry_http.rs::distinguishes_real_from_hallucinated_packages` |
| Dead code scan flags an orphan file and spares entry points | fixture tree plus unit tests | `docs/evidence/e2e.txt` checks 11-13 |
| PR analysis reads a real git range | temporary repository with two commits | `docs/evidence/e2e.txt` checks 14-17 |
| Manifest parsing for Cargo, npm, PyPI and Go | unit tests with real manifest snippets | `cargo test --all` in `docs/evidence/tests.txt` |

## Research Protocol notes

- **Network-dependent paths in CI.** The registry checks need the internet. They are exercised twice: against a loopback HTTP server in the integration tests (deterministic, no network) and once against crates.io in `scripts/e2e.sh`. If the machine has no network the script prints `skip live registry lookup` instead of claiming a pass.
- **GitHub Action packaging.** The action metadata is written but not yet executed on GitHub's infrastructure; the first real run will happen in CI after the repository is published. Until then it is **UNVERIFIED**.
- **Go module proxy case encoding.** Module paths with uppercase letters must be case-encoded (`!x`) for `proxy.golang.org`. That is not implemented yet, so such modules will report `UNKNOWN` rather than `MISSING`. Documented as a limitation.

## Known limits

- The dead-code rule is a filename-stem search, not a compiler-grade reachability analysis. Its false-positive rate on real repositories is not measured yet; measuring it is the first item of the HARDEN phase.

## HARDEN pass (day 2)

| Change | Why | Evidence |
| --- | --- | --- |
| Dead code exemption now covers any `test/`, `tests/`, `examples/`, `benches/`, `fuzz/`, `fuzz_targets/`, `__tests__/`, `fixtures/` directory and test file suffixes | The first version only exempted those directories at the repository root, so 135 files in four real repositories were flagged and all 135 were tests or examples | `docs/evidence/deadcode-real-repos.txt`, `docs/bench.txt` |
| Requirement parsing splits on any whitespace, not just spaces | Property testing found a manifest line with a tab inside the name produced a dependency name containing a tab | `tests/properties.rs`, `src/manifest.rs` |
| Go module paths are case-encoded (`!x`) before hitting `proxy.golang.org` | The proxy rejects uppercase paths, so those modules silently reported `UNKNOWN` | `src/registry.rs::encode_uppercase_go_module_paths` |
| Registry lookups run concurrently, `--concurrency` (default 8) | Cold checks were network-bound: 64 crates took 9.3 s one at a time | `docs/bench.txt` |
| Property tests for every manifest parser | Untrusted manifest text must never panic the parser | `tests/properties.rs` (6 properties) |

### What is still not verified

- The GitHub Action metadata has not been executed on GitHub's infrastructure. It will run for the first time in CI after publication; until a real workflow run is observed it stays **UNVERIFIED**.
- Dead code recall on real dead code: the only measured recall is on ten orphans injected into a real repository. A repository with genuinely dead modules has not been tested.
- Windows and macOS behaviour of the CLI is unverified; only Linux was exercised.
