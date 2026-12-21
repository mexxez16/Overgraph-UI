# Changelog

All notable changes to this project are documented in this file.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- License files: dual MIT / Apache-2.0 for Overgraph UI (copyright Kenichi-Maximilian
  Pestemer), with an explicit note that the OverGraph engine is a separate project
  used as a Git dependency; License section in the README.
- `CONTRIBUTING.md` (setup, build, test, pull-request rules) and `SECURITY.md`
  (reporting, sidecar threat model).
- Issue templates (bug report, feature request), pull-request template and
  Dependabot for cargo and GitHub Actions.
- Version display in the topbar (`v` + `CARGO_PKG_VERSION`).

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
