# `nativeview-app`

Thin C ABI and host-bridge application adapter over `nativeview-reactive`, `nativeview-view`, and `nativeview-engine` (`default-features = false` — lean dependency graph for embedded `.appex`, `wasm32`, and desktop/mobile hosts).

## Highlights

- **`ReactiveRuntimeApp`**: implements `nativeview_engine::RuntimeApp` directly over `ReactiveSurface` with zero wire serialization on in-process paths, coalesced `WakeBridge` wakeups, `StateSlab` snapshots/hot-reload staging, and `SERVICE_WINDOW` inset trait updates.
- **`HostProps`, `HostEventEmitter`, `HostCommands`**: single-buffer `NvBinValue` props snapshot under `RwLock` + reactive `Trigger`, outbound event batch queue, and bounded FIFO host command queue.
- **`DirectHostHandle` & `DirectEventBus`**: `NV_IFACE_DIRECT_HOST = 6` live binding handle, retained-only push-event bus, and scope-disposed `use_direct_event` / `use_direct_session_event` hooks.
- **`ReactiveSurfaceApp` & `MultiSurface`**: `NvApp` export adapter (`export_nv_app!`) plus multi-surface coordinator sharing `SharedAtom` / `SharedSignal`, `DirectEventBus`, and trait updates across surfaces.
- **`ReactiveStateFile`**: crash-atomic disk persistence of verbatim `StateSlab::dump_persisted()` bytes verified with XXH64 checksums.

## Quick Example

```rust
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{AppFrame, RuntimeApp};
use nativeview_view::{Node, Text};

let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
    Node::new().child(Text("Hello NativeView"))
});
assert!(matches!(app.render_frame(FrameId(1)), AppFrame::Direct { .. }));
assert!(matches!(app.render_frame(FrameId(2)), AppFrame::Clean));
```
