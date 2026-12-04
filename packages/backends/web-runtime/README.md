# `nativeview-backend-web-runtime`

Module-free web host runtime powering `hosts/web-shell` and custom browser/SSR/mirror-DOM NV hosts.

Provides:

- Cross-target [`WebAppSession`] and the [`WebSessionApp`] / [`ReactiveWebApp`] seams over `nativeview-backend-web`.
- Lightweight Direct-FFI host dispatch (`WebDirectState`, `NV_IFACE_DIRECT_HOST = 6`) and lean `NV_IFACE_HOST = 5` bridge ownership.
- Coalesced microtask/macrotask async wake scheduling (`WakeScheduler`, `WebAsyncWakeGuard`), snapshot persistence lifecycle, multi-window coordination (`WebMultiWindowHost`), and dev pairing/hot-reload clients (`PairedWebSession`, `PairedWebHost`).
- Zero optional `packages/modules/*` dependencies: capability table systems, OS services, and app-specific adapters are injected by the host binary/bundle.

```rust,no_run
use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::{WebAppSession, DEFAULT_SURFACE_ID};
use nativeview_engine::Viewport;

let _sid: SurfaceId = DEFAULT_SURFACE_ID;
let _backend = WebBackend::new();
let _vp = Viewport::default();
let _ = core::mem::size_of::<WebAppSession>();
```
