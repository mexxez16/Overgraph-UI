#!/usr/bin/env bash
# Full verification before every "done": language lint + compile gates + real browser check.
#
#   ./scripts/verify.sh            # everything
#   ./scripts/verify.sh --fast     # compile gates only, no browser
#
# The browser part needs DISPLAY (real browser, otherwise headless with a warning).
# ogsmoke starts its own sidecar with a synthetic graph on a scratch root — no external
# sidecar or test data needed (OGUI_CONNECT overrides with an external sidecar).
# It is a Rust binary (`ogsmoke`), not Node.
set -euo pipefail
cd "$(dirname "$0")/.."

FAST=0
[[ "${1:-}" == "--fast" ]] && FAST=1

step() { printf '\n=== %s ===\n' "$1"; }

step "language check (English-only repo)"
python3 scripts/check_language.py

step "clippy wasm32"
cargo clippy --target wasm32-unknown-unknown -- -D warnings

step "clippy host"
cargo clippy --target x86_64-unknown-linux-gnu -- -D warnings

step "clippy host (smoke binary)"
cargo clippy --target x86_64-unknown-linux-gnu --features smoke --bin ogsmoke -- -D warnings

step "tests (host)"
cargo test --target x86_64-unknown-linux-gnu

step "trunk build --release"
# own dist dir: does not collide with a running `trunk serve` (dist/)
rm -rf target/verify-dist
trunk build --release --dist target/verify-dist

if [[ $FAST -eq 1 ]]; then
  printf '\nCompile gates green (--fast: browser part skipped).\n'
  exit 0
fi

step "UI smoke in a real browser"
# The sidecar binary sits next to ogsmoke: the empty-root check starts its own instance and
# walks the way out of "connected, but no database".
cargo build --release --target x86_64-unknown-linux-gnu --bin overgraphd
cargo build --release --target x86_64-unknown-linux-gnu --features smoke --bin ogsmoke
SMOKE_ARGS=(--dist target/verify-dist)
[[ -n "${OGUI_CONNECT:-}" ]] && SMOKE_ARGS+=(--connect "$OGUI_CONNECT")
./target/x86_64-unknown-linux-gnu/release/ogsmoke "${SMOKE_ARGS[@]}"

printf '\nAll green.\n'
