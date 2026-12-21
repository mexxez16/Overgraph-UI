#!/usr/bin/env bash
# Spiegelt die Upstream-Dokumentation nach `docs/` — die Dateien werden per `include_str!`
# in das WASM-Binary eingebettet und dem Assistant als lokale Referenz zur Verfügung gestellt.
#
# Quelle ist ausschließlich der read-only Upstream-Clone unter `../Sources/Github Repos/overgraph/`.
# Der Klon ist nicht Teil dieses Repos, deshalb liegt hier eine markierte Kopie. Nach einem
# Upstream-Update dieses Skript erneut ausführen — der Kopf-Kommentar wird jedes Mal neu gesetzt.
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
    printf 'fehlt: %s — Upstream-Clone unter Sources/ prüfen\n' "$SRC/$from" >&2
    return 1
  fi
  local commit date
  commit="$(git -C "$SRC" rev-parse --short HEAD 2>/dev/null || echo unbekannt)"
  date="$(date -u +%Y-%m-%d)"
  {
    printf '<!--\n'
    printf '  %s\n' "$title"
    printf '  Kopie aus dem Upstream-Clone: overgraph/%s\n' "$from"
    printf '  Upstream-Commit: %s · gespiegelt am %s (UTC)\n' "$commit" "$date"
    printf '  Diese Datei ist eine Kopie, keine Quelle. Aenderungen gehoeren upstream.\n'
    printf '  Erzeugen/aktualisieren: scripts/sync-docs.sh\n'
    printf '%s\n\n' '-->'
    cat "$SRC/$from"
  } > "$OUT/$to"
  printf '%-28s %7s Bytes (Upstream-Commit %s)\n' "$to" "$(wc -c < "$OUT/$to")" "$commit"
}

copy "docs/api-reference.md" "api-reference.md" "Overgraph API Reference (GQL, Node-/Edge-Modell, Engine-API)"
copy "docs/gql-subset.md" "gql.md" "Overgraph GQL — kompakte Syntaxreferenz (Dialekt-Karte)"
copy "README.md" "overgraph-readme.md" "Overgraph Readme (Upstream-Projektüberblick)"
