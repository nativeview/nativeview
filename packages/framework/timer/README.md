# `nativeview-timer`

Cancel-on-drop one-shot `sleep_ms(ms)` future shared by every NV crate that needs a delay (`nativeview-ui` `Tooltip` open/close delays, `nativeview-query` retry backoff, `nativeview-http-web`, the issues client).

## Role & Architecture

- **Executor-agnostic**: `Sleep` only wakes the `Waker` it was last polled with. Inside a `ReactiveSurface` that waker is the runtime's `WakeBridge` (`nativeview_engine::AppWake`), so a timer firing off-dispatch requests a host frame on every host (Web shell, `skia-shell`, `SurfaceRuntime`).
- **Native**: one lazily spawned timer thread serves every pending sleep through a deadline-ordered map and a `Condvar` (no async runtime dependency). If the thread cannot be spawned, sleeps complete immediately.
- **`wasm32`**: `setTimeout` / `clearTimeout`.
- **Cancellation**: dropping a `Sleep` (e.g. a cancelled reactive task) removes its timer; `sleep_ms(0)` completes on the first poll.

Lives in `packages/framework` (not `packages/core`) because the `wasm32` backend depends on `wasm-bindgen` / `js-sys`.
