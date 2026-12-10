# slopguard

Guard a repository against three kinds of AI-generated slop: dependencies that do not exist, code nothing refers to, and pull requests that are mostly noise.

```
slopguard deps .                       # every declared dependency must exist in its registry
slopguard deadcode .                   # source files nothing else refers to
slopguard pr --base main --head HEAD   # diff size, generated files, oversized changes
```

Works with `Cargo.toml`, `package.json`, `requirements.txt`, `pyproject.toml` and `go.mod`. Registry answers are cached on disk (`~/.cache/slopguard`), and `--offline` answers from that cache alone, so CI never depends on a registry being up.

MIT licensed. Built and verified by running the real binary: see `scripts/e2e.sh` and `docs/VERIFICATION.md`.
