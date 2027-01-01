# Intended Features — Overgraph UI

Feature catalog for **Overgraph UI**: graphical UI for the embedded graph database
**OverGraph** ([overgraph.io](https://overgraph.io),
[github.com/bhensley5/overgraph](https://github.com/bhensley5/overgraph)).
Tech stack: **Rust + Rust WASM** — the UI runs as WebAssembly in the browser, the OverGraph engine
as a native sidecar (`overgraphd`) on localhost (HTTP, 127.0.0.1 only).

References: feature scope modeled on the Memgraph Lab example (query execution, graph view,
sidebar), engine features from the upstream repo under `../Sources/Github Repos/overgraph`,
default theme from overgraph.io.

## 1. Connection & Database

- Connection to the OverGraph database via the local sidecar: connect to a sidecar address;
  every database under its `--root` is listed and can be opened (no remote server)
- Display of the connection status (DB name, "connected", version) and disconnect ("Disconnect")
- Mode selection (e.g. "Transactional")
- Live overview of DB metrics: nodes, edges, indexes, constraints, triggers, disk storage,
  memory (used/total)
- **Multiple DB tabs**: several database directories open at the same time

## 2. Query Execution & Query Library (core feature)

- Query editor with tabs: query editor (GQL/Cypher) with syntax highlighting, graph-style editor,
  parameters
- Actions: **"Run query"** and **"Share query"**
- Status display: "Query successful" incl. runtime metrics (lab full roundtrip in ms,
  engine execution time, rows, nodes, relationships)
- GQL feature support of the engine: `MATCH`, `WITH`, `DISTINCT`, aggregation, `UNION`, subqueries,
  (constrained) shortest paths, mutations (`CREATE`, `MERGE`, `SET`, `REMOVE`, `DELETE`,
  `DETACH DELETE`), DDL (`ALTER`/`CHECK`/`SHOW CURRENT GRAPH TYPE`, property indexes)
- Engine concepts: weighted nodes/edges, temporal edges (validity windows,
  point-in-time queries), explicit write transactions with optimistic conflict detection
- **Editor features**: multiple query tabs, split view, format query,
  auto-complete for labels/properties/GQL keywords
- **Visual query builder**: click nodes/edges in the graph view → generate MATCH pattern
  (complement to the assistant)
- **Command palette (Cmd+K)** + keyboard shortcuts for all central actions
- **Query library**: collections, tags, favorites; run history & share history
  (shared queries)

## 3. Result Rendering (2D / 3D / tabular)

- Switchable views: **Data results** (tabular), **Graph results** (2D node-link with
  force layout), **Summary**
- **3D graph view** as an additional spatial representation
- Tabular detail view with copy all / download / fullscreen
- Result stats per query (rows, nodes, relationships, execution time)
- **Graph style editor per view**: color/size/label per node label, edge arrows,
  physics parameters
- **Result comparison**: pin two query results and diff them side by side

## 4. Editing Nodes and Edges in the UI

- Create nodes, edit properties, delete
- Create edges, re-connect, delete
- Write live access to the graph (engine write transactions)

## 5. Graph Analysis, Algorithms & Search

- Traversals / neighbor queries (`neighbors`, `top_k_neighbors`)
- PageRank (also personalized), shortest path, connected components, degree analyses
- **Algorithm playground**: run algorithms on the current selection, make the result visible
  as node color/size in 2D/3D
- **Vector search panel**: enter embedding text → dense (HNSW) / sparse (SPLADE, BGE-M3) /
  hybrid / graph-scoped ("similar nodes within N hops"); highlight hits in the graph
- **Temporal view**: timeline for temporal edges, point-in-time queries
- **Explain/Plan**: show query plan and statistics (upstream provides `planner_stats`)
- Decay scoring / retention (aging of context)

## 6. Schema, Import/Export & Organization (Sidebar)

- Sidebar: overview, query execution, **Assistant** (chatbot, in the example "GraphChat"),
  run history, share history, collections, query modules, streams, graph schema, datasets,
  import, export, monitoring, logs, settings
- **Schema browser**: inspect labels, edge types, property keys and indexes in detail
- **Import/Export**: import CSV/JSON; export graph as JSON/CSV/GEXF/GraphML
  (e.g. for Gephi)

## 7. Layout & View Control

- Vertical/horizontal splits ("Add vertical split", "Toggle horizontal split")
- Physics simulation in the graph on/off ("Physics")
- Zoom control, fullscreen, shared views

## 8. Design, Theme & Technology

- Default theme **"overgraph.io"** (neo-brutalism on warm paper):
  - Fonts: Space Grotesk 700 (display), Space Mono 400 (body/mono)
  - Colors: page `#ede9e1`, surfaces `#faf8f4`/`#f5f2ec`, dark `#0f281e`/`#1a3a2a`,
    ink `#0f281e`/`#3e2723`, accents guava `salmon`, matcha `#c1e1c1`, sky `#87ceeb`,
    yuzu `#fdfd96` (each with shadow tone), success `#8bcf9b`, hover green `#2f6f54`
  - Style: `2px solid` ink borders, hard offset shadows `4px 4px 0`, radii 10/12/16px
- **Dark theme** as a variant of the default theme (dark surface tokens `#0f281e`/`#1a3a2a`
  are present in the overgraph.io CSS)
- **Appearance controls**: theme / zoom / contrast — rem-based (all font sizes in rem,
  so zoom scales); settings persisted per user
- Tech stack: Rust, compiled to WebAssembly
- **Privacy**: WASM runs fully locally — graph data never leaves the machine
  (exception: LLM provider calls of the assistant)
- Test dataset: the smoke test (`ogsmoke`) generates its own synthetic graph
  (3,000 nodes, edge labels `KNOWS`/`LINKS`) on a scratch root — no external
  test data needed

## 9. Overgraph Assistant (Chatbot)

Persona: **Overgraph assistant**. Architecture & safeguards are implemented in `src/assistant*`
(provider pinning, tool allowlist, audit ring).

- **Providers**: Mistral API, OpenAI-compatible APIs plus CLI subprocess adapters for
  **Mistral Vibe** (`vibe -p --output text --trust`) and **Claude Code**; strict
  provider pinning (no silent failover to another provider); Vibe model catalog from
  `$VIBE_HOME/model_catalog_cache.json` + `config.toml`
- **UI**: chat dock on the right (resizable), SSE streaming
  (`provider`/`delta`/`done`/`error`), selection for provider/model/thinking level;
  sanitized markdown rendering (no raw HTML, no links/images from model output,
  `img` removed)
- **Core rule — DB access yes, code access no:**
  - Tool whitelist: only `run_gql` (read-only), `graph_stats`, `get_schema`, `explain_query`;
    every other tool call is refused before execution (403) — analogous to
    `internal/tutor/tools.go` in the reference project
  - Read-only on two levels: a dedicated **read-only DB handle** for the assistant **and**
    GQL validation in the tool layer that rejects mutations
    (`CREATE|MERGE|SET|REMOVE|DELETE|DETACH|ALTER|DROP`)
  - The assistant gets **no file/shell/code tool**: no repo paths, no file contents,
    no `path` property — only graph context (schema, stats, query results)
- Assistant-generated queries land in the query editor (adoptable/editable, see point 2);
  results are rendered directly in the 2D/3D/table views (see point 3)
- Settings persisted per user (provider, model, thinking, dock width)

### Safeguards "DB yes, code no" (implementation)

1. The chat handler knows only the allowlist tools; everything else → 403 before anything runs.
2. Two DB handles: the UI works with write access, the assistant exclusively read-only; plus
   keyword blocking of GQL mutations in the tool layer.
3. System prompt + persona restricted to "Overgraph assistant"; no file reading.
4. Sanitized markdown rendering of answers (no raw HTML, no external links/images).
5. Strict provider pinning + timeouts — no request silently goes to another provider.
