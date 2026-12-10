#!/usr/bin/env bash
# End-to-end checks that run the real release binary against real fixtures.
set -uo pipefail

BIN="${BIN:-target/release/slopguard}"
CACHE_DIR="$(mktemp -d)"
WORK="$(mktemp -d)"
CHECKS=0
FAILS=0
STATUS=0
OUT=""

run() {
  set +e
  OUT="$("$@" 2>&1)"
  STATUS=$?
  set -e
}

check() {
  CHECKS=$((CHECKS + 1))
  if eval "$2"; then
    printf 'ok %02d  %s\n' "$CHECKS" "$1"
  else
    printf 'FAIL %02d  %s\n' "$CHECKS" "$1"
    printf '        exit=%s output=%s\n' "$STATUS" "$(printf '%s' "$OUT" | head -5 | tr '\n' '|')"
    FAILS=$((FAILS + 1))
  fi
}

set -e
echo "binary: $("$BIN" --version)"

run "$BIN" deps fixtures/project-clean --offline --cache-dir fixtures/cache
check "clean project exits 0" '[ "$STATUS" -eq 0 ]'
check "clean project reports 2 existing" 'printf "%s" "$OUT" | grep -q "2 exist, 0 missing"'

run "$BIN" deps fixtures/project-hallucinated --offline --cache-dir fixtures/cache
check "hallucinated project exits 1" '[ "$STATUS" -eq 1 ]'
check "hallucinated project names the package" 'printf "%s" "$OUT" | grep -q "MISSING  cargo  totally-not-a-real-crate-xyzzy"'

run "$BIN" deps fixtures/project-hallucinated --offline --cache-dir fixtures/cache --json
check "json output reports two dependencies" 'printf "%s" "$OUT" | grep -q "\"checked\": 2"'
check "json lists the missing package" 'printf "%s" "$OUT" | grep -q "\"name\": \"totally-not-a-real-crate-xyzzy\""'

run "$BIN" deps fixtures/project-unknown --offline --cache-dir fixtures/cache
check "uncached offline dependency is unknown and does not fail the run" '[ "$STATUS" -eq 0 ] && printf "%s" "$OUT" | grep -q "UNKNOWN"'
run "$BIN" deps fixtures/project-unknown --offline --cache-dir fixtures/cache --fail-on unknown
check "--fail-on unknown fails the run" '[ "$STATUS" -eq 1 ]'

run "$BIN" deps fixtures/project-hallucinated --cache-dir "$CACHE_DIR" --timeout-secs 20
if printf '%s' "$OUT" | grep -q "network error"; then
  echo "skip     live registry lookup (no network available)"
else
  check "live lookup confirms the real crate" 'printf "%s" "$OUT" | grep -q "1 exist, 1 missing"'
  check "live lookup rejects the fake crate" 'printf "%s" "$OUT" | grep -q "totally-not-a-real-crate-xyzzy"'
fi

run "$BIN" deadcode fixtures/deadcode
check "dead code scan exits 1" '[ "$STATUS" -eq 1 ]'
check "dead code scan names the orphan" 'printf "%s" "$OUT" | grep -q "src/orphan.rs"'
run "$BIN" deadcode fixtures/deadcode --allow --json
check "--allow keeps the run green" '[ "$STATUS" -eq 0 ] && printf "%s" "$OUT" | grep -q "\"scanned\": 3"'

REPO="$WORK/repo"
mkdir -p "$REPO"
git -C "$REPO" init -q
git -C "$REPO" config user.email e2e@example.com
git -C "$REPO" config user.name e2e
printf 'fn main() {}\n' > "$REPO/main.rs"
printf '{"name":"x","version":"1.0.0"}\n' > "$REPO/package.json"
git -C "$REPO" add -A && git -C "$REPO" commit -qm first
printf 'fn helper() {}\n' > "$REPO/helper.rs"
printf '{\n  "name": "x",\n  "version": "1.0.1"\n}\n' > "$REPO/package.json"
git -C "$REPO" add -A && git -C "$REPO" commit -qm second
run "$BIN" pr "$REPO" --base HEAD~1 --head HEAD --json
check "pr analysis exits 0" '[ "$STATUS" -eq 0 ]'
check "pr counts two changed files" 'printf "%s" "$OUT" | grep -q "\"files_changed\": 2"'
check "pr names the changed manifest" 'printf "%s" "$OUT" | grep -q "package.json"'
run "$BIN" pr "$REPO" --base HEAD~1 --head HEAD --max-added 0
check "pr fails when hand-written lines exceed the limit" '[ "$STATUS" -eq 1 ]'

run "$BIN" cache --cache-dir "$CACHE_DIR"
check "cache reports its entry count" 'printf "%s" "$OUT" | grep -q "entries"'
run "$BIN" cache --cache-dir "$CACHE_DIR" --clear
check "cache clears" 'printf "%s" "$OUT" | grep -q "cache cleared"'

echo "----"
echo "e2e: $CHECKS checks, $FAILS failures"
rm -rf "$CACHE_DIR" "$WORK"
[ "$FAILS" -eq 0 ]
