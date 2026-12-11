# Contributing

## Before you open a PR

```console
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all
cargo build --release
./scripts/e2e.sh
```

All five must pass. CI runs the same commands on Linux.

## Rules

- No `unwrap()`, `expect()` or panics on paths that touch untrusted input. Return `Result`.
- New behaviour needs a test that fails without it, and a real run recorded in `docs/evidence/`.
- Numbers in `docs/bench.txt` must come from an actual run on the machine described there. If you
  cannot measure something, say so instead of estimating.
- Keep the offline path working: `--offline` must never open a socket.
- Registry support for a new ecosystem needs a recorded response fixture and a live check.

## Reporting a false positive

Open an issue with the repository, the file `slopguard` flagged, and why it is reachable. Dead code
precision is the most important number for this tool.
