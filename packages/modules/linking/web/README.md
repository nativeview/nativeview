# `nativeview-linking-web`

Browser leaf of `nativeview-linking`: the generated `export_linking_web_host!` binding (ADR-018 in
`docs/architecture.md`) over `js/host.js`, plus the `nv.link` DOM / SSR `LinkWebSystem`.

## Key Public API

- `WebLinkingHost` (`wasm32`) — implements the generated `LinkingBackend` and the in-process
  `nativeview_linking::LinkingBackend` (`ServiceSlots`), which applies the contract policy:
  `validate_linking_url` on every URL, `validate_external_link_url` (`http(s)://`, `mailto:`,
  `tel:`) before `window.open`, validation of the drained launch URL.
- `WebLinking` — `WebLinkingHost` on `wasm32`, the shared `MemoryLinking` elsewhere (native tests of
  web hosts); `web_linking_host_ops` boxes it into `NvModLinkingHostOps`.
- `js/host.js` — `// @ts-check` `HybridLinkingHost`: `window.open(url, '_blank',
  'noopener,noreferrer')` (`Unsupported` without `window.open` or when it throws), `canOpenUrl` =
  `window.open` available, `takePendingUrl` = the page's launch URL once per host instance.
- `LinkWebSystem` / `register_linking_web_tables` / `install_linking_web` — `nv.link` as `<a>` with
  sanitized `href`, `target`, `rel` (`noopener noreferrer` added for `_blank`).

## Verification

```bash
cargo test -p nativeview-linking-web
cargo test -p nativeview-codegen --test hybrid_web_host_glue --test web_host_js_typecheck
NV_E2E_ONLY=linking node hosts/web-shell/e2e/run_e2e.mjs
```
