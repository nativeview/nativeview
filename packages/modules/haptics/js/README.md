# `@nativeview/haptics`

Browser side of the NativeView Haptics module (`0x0016`, `impl = "host"`), generated from
`packages/modules/haptics/src/spec.rs` and backed by `@nativeview/host`:

- **Types** (`.`, `./web`): `HybridHapticsHost` and `CreateHapticsHost`, the contract a browser
  host implements for the Rust `export_haptics_web_host!` binding (ADR-018).
- **Implementation** (`./host`, also re-exported from `./web`): `createHapticsHost`, the checked
  browser host (`navigator.vibrate` patterns) the Rust web leaf ships as a `wasm-bindgen` snippet,
  reusable by JS embedders.
