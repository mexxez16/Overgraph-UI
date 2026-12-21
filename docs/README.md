# docs/ — lokale Referenz für den Assistant

Die Dateien hier sind **Kopien** aus dem read-only Upstream-Clone unter
`../Sources/Github Repos/overgraph/`. Sie sind nicht Teil des Produkts, sondern Referenzmaterial:
`src/assistant/docs.rs` bettet sie per `include_str!` in das WASM-Binary ein und stellt sie dem
Overgraph Assistant über die Werkzeuge `docs_index`, `docs_get` und `docs_search` zur Verfügung.
Der System-Prompt selbst enthält nur den Index, nie den Volltext — 350 KB Referenz würden jedes
Kontextfenster sprengen, ein Abschnitt auf Abruf nicht.

| Datei | Quelle | Inhalt |
|-------|--------|--------|
| `api-reference.md` | `overgraph/docs/api-reference.md` | GQL-Dialekt, Node-/Edge-Modell, Engine-API |
| `overgraph-readme.md` | `overgraph/README.md` | Overgraph Readme (Projektüberblick, Features, Beispiele) |

Das **Overgraph UI Readme** (`../README.md`) wird nicht kopiert: es liegt bereits im Repo und wird
direkt per `include_str!("../README.md")` eingebettet — dadurch kann es nicht veralten.

## Aktualisieren

```bash
./scripts/sync-docs.sh
```

Das Skript setzt den Kopf-Kommentar mit Upstream-Commit und Spiegelungsdatum neu. Der Upstream
selbst bleibt unverändert (AGENT.md §5.3).
