# Contributing to Overgraph UI

Thanks for considering a contribution. Overgraph UI is the graphical application
for the [OverGraph](https://github.com/bhensley5/overgraph) embedded graph
database; this repository contains the UI and its sidecar only.

## Setup

```bash
# Rust with the wasm32 target (rust-toolchain.toml pins stable + wasm32)
rustup target add wasm32-unknown-unknown

# UI dev server (http://127.0.0.1:8090)
trunk serve --port 8090 --no-sri

# Sidecar with a root of your own (http://127.0.0.1:8091)
cargo run --target x86_64-unknown-linux-gnu --bin overgraphd -- \
  --root ./sidecar-root --port 8091
```

The UI talks to the sidecar over HTTP; every request names its database in the
`X-OG-Db` header. Open `http://127.0.0.1:8090/?connect=http://127.0.0.1:8091`.

## Build and test

The default build target is `wasm32-unknown-unknown` (see `.cargo/config.toml`),
so host steps must name the host triple explicitly:

```bash
cargo test --target x86_64-unknown-linux-gnu
cargo clippy --all-targets --target x86_64-unknown-linux-gnu -- -D warnings
cargo clippy --target wasm32-unknown-unknown -- -D warnings
trunk build --release
```

Before opening a pull request, run the full gate:

```bash
./scripts/verify.sh          # compile gates + real-browser smoke test
./scripts/verify.sh --fast   # compile gates only
```

The browser part needs a sidecar on `127.0.0.1:8091` and Chrome; it drives the
browser through the DevTools protocol (`src/bin/ogsmoke`).

## Pull requests

- Keep changes focused; one topic per pull request.
- User-facing strings are English literals in the code and are mapped to German
  in `src/i18n.rs` — add both when you add a string.
- Clippy runs with `-D warnings` in CI, on stable Rust and with `--all-targets`.
  A lint that your local toolchain does not report can still fail CI.
- User interface changes should be covered by a check in `src/bin/ogsmoke/checks.rs`.
- Update `CHANGELOG.md` under `## [Unreleased]`.

## License

By contributing you agree that your contributions are dual-licensed under
MIT OR Apache-2.0, the same model as the rest of this repository (see
[LICENSE](LICENSE)). OverGraph itself is a separate project with its own
authors and license.
