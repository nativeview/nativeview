# `nativeview-haptics-web`

Browser leaf of `nativeview-haptics`: the generated `export_haptics_web_host!` binding (ADR-018 in
`docs/architecture.md`) over `js/host.js`.

## Key Public API

- `WebHapticsHost` (`wasm32`) — implements the generated `HapticsBackend` (Direct-FFI via
  `box_haptics_host_ops`, `ServiceSlots` as `dyn HapticsBackend`); `#[batchable]` batches run one
  JS call per op through the trait's default `execute_batch`.
- `WebHaptics` — `WebHapticsHost` on `wasm32`, the shared `MemoryHaptics` elsewhere (native tests
  of web hosts).
- `js/host.js` — `// @ts-check` `HybridHapticsHost`: frozen `navigator.vibrate` patterns per
  impact / notification / selection style; a missing, refusing (`false`) or throwing Vibration API
  is `Unsupported`, an unknown discriminant `InvalidArg`. `vibrate` replaces a running pattern, so
  a batch plays its last op.

## Per-call cost

`wasm32` → `navigator.vibrate` stub, Node 26, 200k calls: ~75–83 ns per call (the former
hand-written `inline_js` glue: 155–257 ns, it copied each pattern out of a wasm-memory view).
Browsers without the API (Safari, desktop Firefox) take the throwing `Unsupported` path: ~560–670 ns
(was ~37 ns as a `bool` return); a V8 throw across a function costs ~200 ns by itself. Haptics fire
per user gesture, so neither matters.

## Verification

```bash
cargo test -p nativeview-codegen --test web_host_js_typecheck --test hybrid_web_host_glue
```
