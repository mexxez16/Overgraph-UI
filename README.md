# Overgraph UI
RUST WASM // Knowledge Graph UI // v0.0.1
                             
![Overgraph UI — Title image](Images/Overgraph%20UI%20Title%20Image%201.webp)

Graphical user interface for **OverGraph** — the "absurdly fast" embedded graph database
([overgraph.io](https://overgraph.io) ·
[github.com/bhensley5/overgraph](https://github.com/bhensley5/overgraph)).

**Overgraph UI** is written entirely in **Rust** and runs as **Rust WASM**
(WebAssembly) in the browser. The OverGraph database runs embedded directly in the
UI process: no server, no network calls — you open a directory and have a full
graph database.

## Features

![Overgraph UI: Query view with graph canvas, toolbar and assistant dock](Images/Overgraph%20UI%201.png)

- **Query execution** (modeled on Memgraph Lab):
  - GQL/Cypher editor with syntax highlighting, reusable parameters and
    "Run query" / "Share query".
  - Status bar with runtime and result metrics (e.g. execution time in ms,
    rows, nodes, relationships).
- **Versatile rendering of results:**
  - **2D graph** (node-link diagram with force layout),
  - **3D graph**,
  - **tabular** data view plus summary/statistics — switchable between views
    (Data results / Graph results / Summary).
- **Editing directly in the graph:** nodes and edges can be created, properties
  edited, deleted and edges re-connected in the UI — write access to the
  live graph.
- Additional views fitting the OverGraph model (e.g. query history, graph schema) are
  welcome.

## Assistant (dock on the right)

The chat dock handles both queries **and** the view. Structure: one state source
(`src/assistant/config.rs`), a tool catalog (`src/assistant/bridge.rs`), a prompt builder
(`src/assistant/prompt.rs`), the embedded reference (`src/assistant/docs.rs`).

- **Providers:** Mistral API, OpenAI-compatible (base_url), llama.cpp (local), Vibe CLI, Claude Code
  CLI. API providers run with tools, CLI providers as a single call without tools — the prompt
  says so too. Each vendor brings its own vocabulary (models, thinking, approvals);
  whatever it does not know is not offered. The lists come at runtime from the installed
  CLI (`--help`, `--version`) or from `GET {base_url}/models`.
- **llama.cpp local:** provider "llama.cpp (local)", address `http://127.0.0.1:8080/v1` (default,
  changeable), no API key. Starting the server:
  `llama-server -m model.gguf --host 127.0.0.1 --port 8080` — the model list in the dock comes from
  `GET /v1/models` of that server.
- **Header:** toggleable between `Default` (one row per field, with description) and `Minimal`
  (everything side by side, smaller controls, no explanatory sentences). The protocol sits in
  the header in both densities.
- **Approval modes** (selector in the dock, modeled on Zed): `Ask`, `Accept edits`, `Smart approve`,
  `Auto approve`. Each tool carries a risk class (read, view, graph, destructive); the
  mode decides whether approval is requested. Approvals are presented as a card in the dock,
  not as a `confirm()`.
- **Database gate, two-stage:** `Allow DB access: Read` enables the read-only tools,
  `Allow DB access: Edit` additionally enables mutations via `run_gql` (`CREATE`, `MERGE`, `SET`,
  `DELETE`). Both apply only to exactly this database, are session-bound and revocable; every
  request names project and DB, and the sidecar checks both.
- **Tools:** view (focus, chain, pattern search, layout, views, selection, zoom, export,
  page, query into the editor), database (`find_nodes`, `neighbors`, `run_gql`, `explain_query`,
  `graph_stats`, `get_schema`; mutations only with the "Edit" level) and reference
  (`docs_index`, `docs_get`, `docs_search`). Values are bound as GQL parameters, never glued into the
  statement text.
- **Reference:** `docs/api-reference.md`, `docs/gql.md`, `docs/overgraph-readme.md` (copies from the
  upstream, see `docs/README.md`, generate with `scripts/sync-docs.sh`) plus this README. The
  prompt contains only the index; the model reads sections on demand.
- **Protocol:** every tool call lands with decision and result in the audit ring
  (expandable in the dock). Before/after verifiable without reading the code.

## UI languages

The UI ships in **English** (default) and **German**. The language is switched with the
toggle in the topbar (top right); the choice is persisted in localStorage (`ogui-lang`)
and can be preset per URL with `?lang=de` or `?lang=en`. In the code, all user-facing
strings are English literals; `src/i18n.rs` maps them to German via a lookup table,
and unknown keys fall back to the English text.

## Default theme: "overgraph.io"

The default theme adopts the visual design of [overgraph.io](https://overgraph.io):
neo-brutalism on warm paper — strong 2px borders, hard offset shadows,
subtle rounding, pastel accents on dark green.

### Design tokens (from the CSS of overgraph.io)

```css
/* Fonts */
--font-display: "Space Grotesk", "Inter", system-ui, sans-serif;   /* 700 */
--font-mono:    "Space Mono", "IBM Plex Mono", monospace;           /* 400, also body */

/* Surfaces & ink */
--color-bg-page:               #ede9e1;   /* warm paper */
--color-surface-base:          #faf8f4;
--color-surface-elevated:      #f5f2ec;
--color-surface-dark:          #0f281e;   /* deep green */
--color-surface-dark-elevated: #1a3a2a;
--color-ink-primary:           #0f281e;
--color-ink-secondary:         #3e2723;
--color-ink-inverse:           #ffffff;

/* Pastel accents (each with a shadow tone for brutal shadows) */
--color-accent-guava:  salmon;    --color-shadow-guava:  #a54e44;
--color-accent-matcha: #c1e1c1;   --color-shadow-matcha: #5f8a66;
--color-accent-sky:    #87ceeb;   --color-shadow-sky:    #4c6f86;
--color-accent-yuzu:   #fdfd96;   --color-shadow-yuzu:   #9e9340;

/* Status & interaction */
--color-state-success: #8bcf9b;
/* Interaction green (hover): #2f6f54 */

/* Style */
border: 2px solid var(--color-ink-primary);
box-shadow: 4px 4px 0 var(--shadow-color);   /* brutal shadow */
--radius-sm: 10px; --radius-md: 12px; --radius-lg: 16px;
```

Logo: rounded square `#0f281e` with a "G" in matcha `#c1e1c1` (32×32, rx 6).

## Tech stack

- **Rust** as the only language; built to **WebAssembly** (WASM) for the browser.
- The OverGraph core (GQL engine, graph storage, vector search) runs as a native **sidecar**
  (`overgraphd`, HTTP/JSON on `127.0.0.1`), the UI runs as WASM and calls the sidecar via HTTP.
  One sidecar serves **all** databases under its `--root` at the same time: every request names
  its database in the `X-OG-Db: projekt/db` header (deeper paths allowed), and the engines stay
  open in a small LRU. A database is never created by a read, and a listing opens nothing —
  see the upstream repository [bhensley5/overgraph](https://github.com/bhensley5/overgraph)
  (upstream: MIT / Apache-2.0).
- Graph rendering 2D/3D as well as table and editor components as WASM UI.
- Verification with `scripts/verify.sh`: Clippy (wasm32 + host), tests, `trunk build --release`
  and a real-browser smoke test that is also a Rust binary (`src/bin/ogsmoke`, feature
  `smoke`, host target) and drives Chrome via the DevTools protocol.

## Quick start

```bash
# Terminal 1 — sidecar (engine + HTTP on 127.0.0.1:8091); demo data see below
cd overgraph-ui
cargo run --target x86_64-unknown-linux-gnu --bin overgraphd -- --root ./sidecar-root --port 8091

# Terminal 2 — UI (trunk dev server on 8090; 8080 is sometimes taken. --no-sri: without the Chrome integrity warning)
cd overgraph-ui
trunk serve --port 8090 --no-sri
```

Browser: **http://127.0.0.1:8090/?connect=http://127.0.0.1:8091**

Test data (Mathua graph, **not a default** — every database under `--root` works; the copy
only serves to have a real graph in the UI): copy it into the sidecar root, then in the UI
"Databases" → click `default/mathua` (it opens in its own tab; several databases can be open at
once). `default` here is only the folder level, not an application default:

```bash
mkdir -p ./sidecar-root/default
cp -r /path/to/mathua-ai-tutor/tutor/graph/db ./sidecar-root/default/mathua
```

Tests/build (host target explicitly, the default is wasm32):

```bash
cargo test --target x86_64-unknown-linux-gnu
cargo clippy --all-targets --target x86_64-unknown-linux-gnu -- -D warnings
cargo clippy --target wasm32-unknown-unknown -- -D warnings
trunk build
```

## Test data: Mathua AI Tutor knowledge graph

For tentatively displaying a real graph in the UI, a ready-made knowledge graph is available
(source: `tutor/graph/README.md` in the fork **mathua-ai-tutor**):

- **Path:** `/path/to/mathua-ai-tutor/` (clone of the fork)
  - Graph DB (Overgraph binary format: `manifest.current`, `segments/`, `wal_1.wal`): `tutor/graph/db/`
  - Node source data: `data/concepts/*.json`, `data/lessons/lessons.json`, `data/lessons/kp/<concept_id>.json`
  - Schema (node/edge types): `tutor/graph/edge-types.json`
  - Rust sidecar `graphd` (HTTP + index build): `tutor/graphd/`

**Size (live verified via `GET /stats`):** 9,045 nodes, 11,861 edges

| Label | Count |
|---|---|
| `concept` (node) | 3,015 |
| `lesson` (node) | 3,015 |
| `quiz_item` (node) | 3,015 |
| `PREREQUISITE` (concept → concept, DAG) | 5,567 |
| `EXAMPLE_OF` (lesson → concept) | 3,015 |
| `ASSESSED_BY` (concept → quiz_item) | 3,015 |
| `RELATED` (concept ↔ concept) | 264 |

- Concept properties: `key`, `label`, `domain`, `subdomain`, `grading_type`, `path`
  (repo-relative path to the source file, e.g. `abstract.group.def` → `data/concepts/abstract_algebra.json`).
- Node labels **lowercase**, edge labels **uppercase**. No full scans without an anchor (label or
  property filter), otherwise `FullScanNotAllowed`; `label()` is not supported.

**Query interfaces** (sidecar `overgraphd` on 8091 — Origin header required, otherwise 403).
`X-OG-Db` picks the database; without it the sidecar answers for its `--db`:

```bash
curl -s -H 'Origin: http://127.0.0.1:8090' http://127.0.0.1:8091/projects
curl -s -H 'Origin: http://127.0.0.1:8090' -H 'X-OG-Db: default/mathua' http://127.0.0.1:8091/stats
curl -s -H 'Origin: http://127.0.0.1:8090' -H 'X-OG-Db: default/mathua' \
  -X POST http://127.0.0.1:8091/query \
  -H 'Content-Type: application/json' -d '{"gql":"MATCH (c:concept) RETURN count(c) AS n"}'
```

Host-level endpoints (no database): `GET /projects` (root, default, open, all databases),
`POST /db/open`, `POST /db/close`, `POST /dbs` (create), `POST /projects` (create a group folder).

**Example queries for UI tests** (the first three verified live):

```gql
MATCH (c:concept) RETURN count(c) AS n
-- → 3015

MATCH (c:concept {key: "abstract.group.def"})
RETURN c.key AS key, c.label AS label, c.domain AS domain, c.path AS path LIMIT 2
-- → ["abstract.group.def","Definition of a group","abstract_algebra","data/concepts/abstract_algebra.json"]

MATCH (a:concept {key: "abstract.group.def"})-[e:PREREQUISITE]->(b:concept)
RETURN a.key AS from, b.key AS to, b.label AS label LIMIT 3

-- Suggestion for the graph view (label anchor present, hence no full scan):
MATCH (a:concept)-[e:PREREQUISITE]->(b:concept) RETURN a, e, b LIMIT 100
```

## License

Overgraph UI — the application in this repository — is Copyright (c) 2026
Kenichi-Maximilian Pestemer and dual-licensed under **MIT OR Apache-2.0**, the
same license model as OverGraph itself. See [LICENSE](LICENSE),
[LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).

OverGraph, the database engine, is a **separate project by its own authors**
([bhensley5/overgraph](https://github.com/bhensley5/overgraph)). It is used here
as a Git dependency under its own MIT / Apache-2.0 dual license; no engine source
code is part of this repository. The documents in `docs/` that are copied from
upstream remain OverGraph material and are attributed in `docs/README.md`.

## Repository layout

This folder is the root of the repository. Build output (`target/`, `dist/`) and local
test data (a sidecar root such as `test-sidecar/`, local database folders) are excluded via
`.gitignore` and are never committed.
