# slopguard

Guard a repository against three kinds of AI-generated slop: dependencies that do not exist, code nothing refers to, and pull requests that are mostly noise.

```
slopguard deps .                       # every declared dependency must exist in its registry
slopguard deadcode .                   # source files nothing else refers to
slopguard pr --base main --head HEAD   # diff size, generated files, oversized changes
```

Works with `Cargo.toml`, `package.json`, `requirements.txt`, `pyproject.toml` and `go.mod`. Registry answers are cached on disk (`~/.cache/slopguard`), and `--offline` answers from that cache alone, so CI never depends on a registry being up.

MIT licensed. Built and verified by running the real binary: see `scripts/e2e.sh` and `docs/VERIFICATION.md`.

## Benchmarks

Machine: 1 vCPU, 1 GB RAM, Linux 7.3.4, rustc 1.100.1, release profile. Full method and raw numbers in `docs/bench.txt`.

| what | time |
| --- | --- |
| dead code scan, 208-file repository | 4.4 ms (4.1 MB peak RSS) |
| dependency check, 64 crates, cold cache, 8 in-flight | 1.1 s |
| dependency check, same list, warm cache or `--offline` | 0.002 s |

## Accuracy

Dead code detection was measured on four real repositories (serde, express, ripgrep, flask: 538 source files). The first version flagged 135 files and every single one was a test, example, bench or fuzz target. After exempting those directories the same repositories produce zero flags, and ten orphan files injected on purpose were all found (10 of 10).

## Limitations

- The dead code rule is a filename-stem search, not compiler-grade reachability. Dynamic imports, macro-generated module trees and `#[path]` includes can hide a real reference, and a comment mentioning a file name counts as a reference.
- Registry answers are cached for 7 days by default (`--ttl-hours`); a package deleted from a registry inside that window still looks present.
- npm workspaces, Cargo workspace inheritance and Go `replace` directives are skipped rather than resolved.
- Go module paths are case-encoded for `proxy.golang.org`, but a module that only exists in a private proxy reports `UNKNOWN`.
