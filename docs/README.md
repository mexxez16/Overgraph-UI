# docs/ — local reference for the assistant

The files here are **copies** from the read-only upstream clone under
`../Sources/Github Repos/overgraph/`. They are not part of the product but reference material:
`src/assistant/docs.rs` embeds them into the WASM binary via `include_str!` and makes them
available to the Overgraph assistant through the tools `docs_index`, `docs_get` and `docs_search`.
The system prompt itself contains only the index, never the full text — 350 KB of reference would
burst any context window; one section on demand does not.

| File | Source | Content |
|-------|--------|---------|
| `api-reference.md` | `overgraph/docs/api-reference.md` | GQL dialect, node/edge model, engine API |
| `overgraph-readme.md` | `overgraph/README.md` | Overgraph readme (project overview, features, examples) |

The **Overgraph UI readme** (`../README.md`) is not copied: it already lives in the repo and is
embedded directly via `include_str!("../README.md")` — so it cannot go stale.

## Updating

```bash
./scripts/sync-docs.sh
```

The script rewrites the header comment with the upstream commit and mirroring date. The upstream
itself stays unchanged (AGENT.md §5.3).
