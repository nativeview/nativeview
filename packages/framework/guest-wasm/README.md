# `nativeview-guest-wasm`

Sandboxed `wasmi` 2.0.x guest runtime for Native View Engine applications compiled to `wasm32-unknown-unknown` via `export_nv_wasm_app!`.

> **Rust-only crate:** `nativeview-guest-wasm` is an internal Rust `RuntimeApp` sandbox embedded by `nativeview-companion` to host `wasm32` guest apps and enforces per-origin Direct-FFI policy inside Rust. It does not ship Swift, Kotlin, Dart, C++, or TypeScript client bindings. See [Platform Hosts Overview](https://nativeview.org/docs/hosts/overview) and [Language SDKs](https://nativeview.org/docs/sdks).

## Components

- `WasmGuestApp`: implements `nativeview_runtime::RuntimeApp` over a fuel- and memory-bounded `wasmi` instance, exposing the 5 non-re-entrant `nv_host` imports and driving `DeclarativeMotionTickHook` plus lazy `nv_guest_collect_overrides`.
- `OriginPolicyProxy` and `PermissionStore`: enforces per-origin isolation, quotas, request/event rewriting, and deny-by-default capability policy across all Direct-FFI modules.
- `Nv02Sanitizer`: inspects and sanitizes `NV02` `nv.res.image_src` and font URIs before publication into `SurfaceRuntime`.
- `ManifestLoader` and `WasmCache`: discovers and parses origin manifests via `nativeview_codec::JsonScanner`, enforces streaming 16 MiB decompression and SHA-256 checks, and verifies optional Ed25519 signatures via `ring`.

```rust
use nativeview_guest_wasm::policy::OriginId;

let a = OriginId::from_canonical_origin("https://nativeview.org");
let b = OriginId::from_canonical_origin("https://example.com");
assert_eq!(a.as_hex().len(), 32);
assert_ne!(a, b);
```
