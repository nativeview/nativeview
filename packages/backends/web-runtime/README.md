# `nve-backend-web-runtime`

Module-free web host runtime powering `hosts/web-shell` and custom browser/SSR/mirror-DOM NVE hosts.

Provides:

- Cross-target [`WebAppSession`] and the [`WebSessionApp`] / [`DioxusWebApp`] seams over `nve-backend-web`.
- Lightweight Direct-FFI host dispatch (`WebDirectState`, `NVE_IFACE_DIRECT_HOST = 6`) and lean `NVE_IFACE_HOST = 5` bridge ownership.
- Coalesced microtask/macrotask async wake scheduling (`WakeScheduler`, `WebAsyncWakeGuard`), snapshot persistence lifecycle, multi-window coordination (`WebMultiWindowHost`), and dev pairing/hot-reload clients (`PairedWebSession`, `PairedWebHost`).
- Zero optional `packages/modules/*` dependencies: capability table systems, OS services, and app-specific adapters are injected by the host binary/bundle.

```rust,no_run
use nve_abi::SurfaceId;
use nve_backend_web::WebBackend;
use nve_backend_web_runtime::{WebAppSession, DEFAULT_SURFACE_ID};
use nve_engine::Viewport;

let _sid: SurfaceId = DEFAULT_SURFACE_ID;
let _backend = WebBackend::new();
let _vp = Viewport::default();
let _ = core::mem::size_of::<WebAppSession>();
```
