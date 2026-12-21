# Intended Features — Overgraph UI

Funktionskatalog für **Overgraph UI**: grafische UI für die embedded Graph Database
**OverGraph** ([overgraph.io](https://overgraph.io),
[github.com/bhensley5/overgraph](https://github.com/bhensley5/overgraph)).
Tech-Stack: **Rust + Rust WASM** — UI und Datenbank laufen embedded als WebAssembly im Browser
(kein Server, keine Netzwerk-Calls).

Referenzen: Funktionsumfang orientiert am Memgraph-Lab-Beispiel (Query Execution, Graph-Ansicht,
Sidebar), Engine-Features aus dem Upstream-Repo unter `../Sources/Github Repos/overgraph`,
Standard-Theme von overgraph.io, Testdatensatz und Assistenten-Absicherung aus dem
Mathua-AI-Tutor-Fork (`tutor/graph/README.md`, `docs/ai-tutor-integration.md`).

## 1. Verbindung & Datenbank

- Verbindung zur OverGraph-Datenbank — embedded: Öffnen eines Verzeichnisses (kein Server, keine Netzwerk-Calls)
- Anzeige des Verbindungsstatus (DB-Name, „connected", Version) und Trennen („Disconnect")
- Modus-Auswahl (z. B. „Transactional")
- Live-Übersicht der DB-Metriken: Nodes, Edges, Indexes, Constraints, Triggers, Disk Storage,
  Memory (used/total)
- **Mehrere DB-Tabs**: mehrere Datenbank-Verzeichnisse gleichzeitig geöffnet

## 2. Query Execution & Query-Bibliothek (Kernfunktion)

- Query-Editor mit Tabs: Query-Editor (GQL/Cypher) mit Syntax-Highlighting, Graph-Style-Editor,
  Parameters
- Aktionen: **„Run query"** und **„Share query"**
- Statusanzeige: „Query successful" inkl. Laufzeit-Metriken (Lab-full-roundtrip in ms,
  Engine-Ausführungszeit, Rows, Nodes, Relationships)
- GQL-Feature-Support der Engine: `MATCH`, `WITH`, `DISTINCT`, Aggregation, `UNION`, Subqueries,
  (constrained) shortest paths, Mutationen (`CREATE`, `MERGE`, `SET`, `REMOVE`, `DELETE`,
  `DETACH DELETE`), DDL (`ALTER`/`CHECK`/`SHOW CURRENT GRAPH TYPE`, Property-Indexes)
- Engine-Konzepte: gewichtete Nodes/Edges, temporale Edges (Validity Windows,
  Punkt-in-Zeit-Abfragen), explizite Schreib-Transaktionen mit optimistischer Konflikterkennung
- **Editor-Features**: mehrere Query-Tabs, Split-View, Query formatieren,
  Auto-Complete für Labels/Properties/GQL-Keywords
- **Visueller Query-Builder**: Nodes/Edges in der Graph-Ansicht anklicken → MATCH-Pattern
  generieren (Ergänzung zum Assistenten)
- **Command-Palette (Cmd+K)** + Tastatur-Shortcuts für alle zentralen Aktionen
- **Query-Bibliothek**: Collections, Tags, Favoriten; Run history & Share history
  (geteilte Queries)

## 3. Ergebnisdarstellung (2D / 3D / tabellarisch)

- Umschaltbare Ansichten: **Data results** (tabellarisch), **Graph results** (2D-Node-Link mit
  Force-Layout), **Summary**
- **3D-Graph-Ansicht** als zusätzliche räumliche Darstellung
- Tabellarische Detailansicht mit Copy all / Download / Fullscreen
- Ergebnis-Stats pro Query (Rows, Nodes, Relationships, Ausführungszeit)
- **Graph-Style-Editor pro Ansicht**: Farbe/Größe/Label pro Node-Label, Kantenpfeile,
  Physik-Parameter
- **Ergebnis-Vergleich**: zwei Query-Ergebnisse pinnen und nebeneinander diffen

## 4. Nodes und Edges in der UI bearbeiten

- Nodes anlegen, Properties bearbeiten, löschen
- Edges anlegen, umhängen, löschen
- Schreibender Live-Zugriff auf den Graphen (Write-Transaktionen der Engine)

## 5. Graph-Analyse, Algorithmen & Suche

- Traversals / Nachbar-Abfragen (`neighbors`, `top_k_neighbors`)
- PageRank (auch personalized), Shortest Path, Connected Components, Degree-Analysen
- **Algorithm-Playground**: Algorithmen auf die aktuelle Selektion ausführen, Ergebnis als
  Node-Farbe/-Größe in 2D/3D sichtbar machen
- **Vector-Search-Panel**: Embedding-Text eingeben → dense (HNSW) / sparse (SPLADE, BGE-M3) /
  hybrid / graph-scoped („ähnliche Nodes innerhalb N Hops"); Treffer im Graph hervorheben
- **Temporal View**: Zeitleiste für temporale Edges, Punkt-in-Zeit-Abfragen
- **Explain/Plan**: Query-Plan und Statistiken anzeigen (Upstream liefert `planner_stats`)
- Decay-Scoring / Retention (Alterung von Kontext)

## 6. Schema, Import/Export & Organisation (Sidebar)

- Sidebar: Overview, Query execution, **Assistant** (Chatbot, im Beispiel „GraphChat"),
  Run history, Share history, Collections, Query modules, Streams, Graph schema, Datasets,
  Import, Export, Monitoring, Logs, Settings
- **Schema-Browser**: Labels, Edge-Typen, Property-Keys und Indexes im Detail einsehen
- **Import/Export**: CSV/JSON importieren; Graph exportieren als JSON/CSV/GEXF/GraphML
  (z. B. für Gephi)

## 7. Layout & Ansichtssteuerung

- Vertikale/horizontale Splits („Add vertical split", „Toggle horizontal split")
- Physik-Simulation im Graph an/aus („Physics")
- Zoom-Steuerung, Fullscreen, geteilte Ansichten

## 8. Design, Theme & Technik

- Standard-Theme **„overgraph.io"** (Neo-Brutalismus auf warmem Papier):
  - Fonts: Space Grotesk 700 (Display), Space Mono 400 (Body/Mono)
  - Farben: Page `#ede9e1`, Surfaces `#faf8f4`/`#f5f2ec`, Dark `#0f281e`/`#1a3a2a`,
    Ink `#0f281e`/`#3e2723`, Akzente Guava `salmon`, Matcha `#c1e1c1`, Sky `#87ceeb`,
    Yuzu `#fdfd96` (je mit Shadow-Ton), Success `#8bcf9b`, Hover-Grün `#2f6f54`
  - Stil: `2px solid` Ink-Borders, harte Offset-Shadows `4px 4px 0`, Radii 10/12/16px
- **Dark Theme** als Variante des Standard-Themes (Dark-Surface-Tokens `#0f281e`/`#1a3a2a`
  sind im overgraph.io-CSS vorhanden)
- **Appearance-Controls**: Theme / Zoom / Kontrast — rem-basiert (alle Font-Sizes in rem,
  damit Zoom skaliert); Settings persistent pro User
- Tech-Stack: Rust, kompiliert zu WebAssembly
- **Privacy**: WASM läuft voll lokal — Graph-Daten verlassen die Maschine nicht
  (Ausnahme: LLM-Provider-Calls des Assistenten)
- Testdatensatz: Mathua AI Tutor Knowledge Graph — 9.045 Nodes / 11.861 Edges
  (Node-Labels `concept`/`lesson`/`quiz_item`; Edge-Labels `PREREQUISITE`/`EXAMPLE_OF`/
  `ASSESSED_BY`/`RELATED`), abfragbar via `graphd` (HTTP, Port 8091) — Details siehe
  `README.md` Abschnitt „Testdaten"

## 9. Overgraph Assistant (Chatbot)

Persona: **Overgraph-Assistent** (kein Math-Tutor). Architektur & Absicherung orientieren sich an
`docs/ai-tutor-integration.md` im mathua-ai-tutor-Fork.

- **Provider**: Mistral API, OpenAI-kompatible APIs sowie CLI-Subprozess-Adapter für
  **Mistral Vibe** (`vibe -p --output text --trust`) und **Claude Code**; striktes
  Provider-Pinning (kein stilles Failover auf einen anderen Provider); Vibe-Modellkatalog aus
  `$VIBE_HOME/model_catalog_cache.json` + `config.toml`
- **UI**: Chat-Dock rechts (in der Breite ziehbar), SSE-Streaming
  (`provider`/`delta`/`done`/`error`), Auswahl für Provider/Modell/Thinking-Level;
  Markdown-Rendering sanitisiert (kein raw HTML, keine Links/Bilder aus Modell-Output,
  `img` entfernt)
- **Kernregel — DB-Zugriff ja, Code-Zugriff nein:**
  - Tool-Whitelist: nur `run_gql` (read-only), `graph_stats`, `get_schema`, `explain_query`;
    jeder andere Tool-Call wird vor Ausführung verweigert (403) — analog
    `internal/tutor/tools.go` im Referenzprojekt
  - Read-only auf zwei Ebenen: eigener **read-only DB-Handle** für den Assistenten **und**
    GQL-Validierung im Tool-Layer, die Mutationen
    (`CREATE|MERGE|SET|REMOVE|DELETE|DETACH|ALTER|DROP`) ablehnt
  - Der Assistent bekommt **kein Datei-/Shell-/Code-Tool**: keine Repo-Pfade, keine
    Dateiinhalte, kein `path`-Property — nur Graph-Kontext (Schema, Stats, Query-Ergebnisse)
- Assistent-generierte Queries landen im Query-Editor (übernehmbar/editierbar, siehe Punkt 2);
  Ergebnisse werden direkt in den 2D-/3D-/Tabellen-Ansichten dargestellt (siehe Punkt 3)
- Settings pro User persistiert (Provider, Modell, Thinking, Dock-Breite)

### Absicherung „DB ja, Code nein" (Umsetzung)

1. Chat-Handler kennt nur die Allowlist-Tools; alles andere → 403, bevor etwas ausgeführt wird.
2. Zwei DB-Handles: UI arbeitet schreibend, Assistent ausschließlich read-only; zusätzlich
   Keyword-Blockade für GQL-Mutationen im Tool-Layer.
3. System-Prompt + Persona auf „Overgraph-Assistent" beschränkt; kein Datei-Lesen.
4. Sanitisiertes Markdown-Rendering der Antworten (kein raw HTML, keine externen Links/Images).
5. Striktes Provider-Pinning + Timeouts — keine Anfrage geht stillschweigend an einen anderen
   Provider.
