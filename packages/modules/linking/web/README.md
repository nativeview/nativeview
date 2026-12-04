# `nativeview-linking-web`

Thin browser `wasm32` leaf provider for `nativeview-linking` implementing `LinkingBackend`.

## Key Public API

- `WebLinking` — validates URLs via `validate_url` + strict scheme allowlist (`http`, `https`, `mailto`, `tel`), explicitly rejects `javascript:`/`data:`/`file:`, and launches safe external tabs via `window.open(url, '_blank', 'noopener,noreferrer')`.
- `is_allowed_web_url_scheme` / `validate_web_url` — zero-allocation URL scheme allowlist helpers.

## Dependency Invariants

- Depends only on `nativeview-abi`, `nativeview-linking`, `nativeview-host-services`, and `wasm-bindgen` on `wasm32`.
- Never depended on by `packages/core/*` or `packages/backends/*`.

## Verification

```bash
cargo test -p nativeview-linking-web
```
