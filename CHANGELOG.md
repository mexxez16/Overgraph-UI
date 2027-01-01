# Changelog

All notable changes to this project are documented in this file.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Remaining German identifiers renamed to English: result-tab value and DOM id now
  `selection` / `results-selection` (`data-rtab` value, CSS selector, smoke checks);
  further German variable names, JS result keys, assert messages and test strings
  translated.
- Hardcoded UI literals routed through `tr()` with German translations in `src/i18n.rs`
  (query view tabs/buttons/status line, schema table headers and index sections, settings
  labels, analysis options, stats bar, assistant/appearance headings, edit-view properties
  headings, DB path schema). English texts stay byte-identical; the German UI is now fully
  translated.
- German quotation marks in the topbar welcome text replaced with straight quotes.

### Added

- Language linter `scripts/check_language.py`: fails on German words outside the
  i18n DE translation table (lines with legitimate German test data can opt out via
  a `noqa:german` marker); wired into `scripts/verify.sh` and GitHub Actions CI.

## [0.0.3] - 2027-01-01

### Changed

- Repository language is now consistently English: all user-readable texts
  (comments, doc comments, markdown docs, script messages, smoke-test detail
  strings, assert messages, test function names) translated from German.
- Identifiers renamed to English throughout: smoke-test JS keys and helper
  functions, DOM attribute values (`data-tb-group` view/show/chain/analysis/edit,
  `data-menu` target/chain), page id and toolbar flask icon key renamed to
  English (`analysis`, `flask`), production variables.
- Hardcoded German UI literals (path placeholders, edge table headers) now use
  `tr()` keys with German translations in `src/i18n.rs`; the UI remains fully
  German when the language is set to DE.

## [0.0.2] - 2027-01-01

### Added

- Theme system: cyclic theme toggle, central registry sync, three new themes
  (Midnight, Navy, Classic White), per-theme 3D toolbar palettes, dark-theme
  contrast fixes, groups row set off as its own panel.
- Toolbar rework: grouped rows with bold label column and right-aligned buttons,
  max-nodes cap, label filter, edge search, nodes on/off toggles.
- Icons: emoji opt-in, settings toggles, Rust SVG glyphs as default.
- Analysis view: expand button, isolate operability, `/analysis` quick access.
- Edit/chain: redo, delete, stable undo identity.

### Changed

- Smoke test (`ogsmoke`) starts its own sidecar on a scratch root and imports a
  synthetic graph (3,000 nodes, `KNOWS`/`LINKS`); `scripts/verify.sh` no longer
  needs an external sidecar or test data. `--connect`/`OGUI_CONNECT` remains as
  an override for an external sidecar.
- Title image and CSS module split (theme consolidation checkpoints).

### Fixed

- Edit functions now respect the read-only gate (gate-bypass fix).
- Toolbar review fixes #2-#5: search, expand hops, layout badge, isolate status;
  11 review points across toolbar, header, settings and glyphs.
- README and Intended Features described an embedded in-browser database that
  does not exist; corrected to the real native-sidecar architecture.
- Library seed query used comma-separated MATCH patterns, which the engine
  rejects; replaced with a verified count query.

### Removed

- All references to the local-only test dataset removed from code, comments,
  test fixtures, library seeds, `.gitignore` and documentation.

## [0.0.1] - 2026-12-21

Initial public version.

### Added

- Rust/WASM user interface: GQL query editor, 2D/3D graph canvas, table view,
  schema view, analysis, import/export, query library.
- Sidecar `overgraphd`: serves every database under `--root` at once, each request
  names its database in the `X-OG-Db` header, origin/host gate, folder listing
  (`GET /fs/list`), import/export, analysis endpoints.
- Databases page: sidecar block (address, static/dynamic port), group tree,
  folder browser (root/home/typed path/breadcrumb, "use this folder"), context
  menu on groups and databases, import into an existing database.
- Database tabs that load the data of the active database.
- Assistant dock: providers (Mistral API, OpenAI-compatible, llama.cpp, Vibe CLI,
  Claude Code CLI), approval modes, tool catalog with audit log, two-stage
  database gate.
- English and German UI languages, neo-brutalist "overgraph.io" theme.
- Verification: `scripts/verify.sh` (clippy wasm32/host, 175 unit tests,
  `trunk build --release`, 191 real-browser checks via `src/bin/ogsmoke`).
- CI on GitHub Actions (clippy with warnings denied, tests, wasm check).
- License files: dual MIT / Apache-2.0 for Overgraph UI (copyright Kenichi-Maximilian
  Pestemer), with an explicit note that the OverGraph engine is a separate project
  used as a Git dependency; License section in the README.
- `CONTRIBUTING.md` (setup, build, test, pull-request rules) and `SECURITY.md`
  (reporting, sidecar threat model).
- Issue templates (bug report, feature request), pull-request template and
  Dependabot for cargo and GitHub Actions.
- Version display in the topbar (`v` + `CARGO_PKG_VERSION`).
