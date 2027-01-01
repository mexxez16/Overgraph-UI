#!/usr/bin/env bash
# Mirrors the upstream documentation into `docs/` — the files are embedded into the
# WASM binary via `include_str!` and served to the assistant as local reference.
#
# The only source is the read-only upstream clone under `../Sources/Github Repos/overgraph/`.
# The clone is not part of this repo, so a marked copy lives here. Re-run this script
# after an upstream update — the header comment is rewritten every time.
#
#   ./scripts/sync-docs.sh
set -euo pipefail
cd "$(dirname "$0")/.."

SRC="../Sources/Github Repos/overgraph"
OUT="docs"
mkdir -p "$OUT"

copy() {
  local from="$1" to="$2" title="$3"
  if [[ ! -f "$SRC/$from" ]]; then
    printf 'missing: %s — check the upstream clone under Sources/\n' "$SRC/$from" >&2
    return 1
  fi
  local commit date
  commit="$(git -C "$SRC" rev-parse --short HEAD 2>/dev/null || echo unknown)"
  date="$(date -u +%Y-%m-%d)"
  {
    printf '<!--\n'
    printf '  %s\n' "$title"
    printf '  Copy from the upstream clone: overgraph/%s\n' "$from"
    printf '  Upstream commit: %s · mirrored on %s (UTC)\n' "$commit" "$date"
    printf '  This file is a copy, not a source. Changes belong upstream.\n'
    printf '  Generate/update: scripts/sync-docs.sh\n'
    printf '%s\n\n' '-->'
    cat "$SRC/$from"
  } > "$OUT/$to"
  printf '%-28s %7s Bytes (Upstream-Commit %s)\n' "$to" "$(wc -c < "$OUT/$to")" "$commit"
}

copy "docs/api-reference.md" "api-reference.md" "Overgraph API Reference (GQL, node/edge model, engine API)"
copy "docs/gql-subset.md" "gql.md" "Overgraph GQL — compact syntax reference (dialect map)"
copy "README.md" "overgraph-readme.md" "Overgraph Readme (upstream project overview)"
