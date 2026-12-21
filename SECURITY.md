# Security Policy

## Supported versions

| Version | Supported |
|---|---|
| 0.0.x | yes |

## Reporting a vulnerability

Please report vulnerabilities privately instead of opening a public issue:
use **GitHub Private Vulnerability Reporting** on this repository
(Security → Advisories → Report a vulnerability), or contact the maintainer
directly through the profile on GitHub.

Please include: the affected component, steps to reproduce, and the impact you
observed. You will get an acknowledgement and a timeline for a fix.

## Scope and threat model

- The UI runs as WebAssembly in the browser and holds no secrets of its own;
  assistant API keys are stored in `localStorage` and are cleared when settings
  are loaded in an untrusted state.
- The sidecar `overgraphd` is an HTTP server on `127.0.0.1` by default. It
  enforces a Host/Origin gate (DNS-rebinding protection) and only answers local
  origins unless `--bind` and `--allow-origin` say otherwise. Every request
  names its database in the `X-OG-Db` header; database keys are validated
  against the sidecar root.
- `GET /fs/list` lists directories on the host for the folder browser. It is
  intended for local use only — do not expose the sidecar to a network without
  understanding that it can read directory names outside its root.
- GQL mutations are gated in the UI (read-only mode, confirmation for
  destructive statements) and can be restricted per session in the assistant.

If you are unsure whether something is a vulnerability, report it anyway —
we would rather triage a false positive than miss a real one.
