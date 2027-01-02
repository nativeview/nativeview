<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-timer`

[![crates.io](https://img.shields.io/crates/v/nativeview-timer.svg)](https://crates.io/crates/nativeview-timer)
[![docs.rs](https://docs.rs/nativeview-timer/badge.svg)](https://docs.rs/nativeview-timer)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-timer) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/timer)

Cancel-on-drop, executor-agnostic one-shot sleep timers shared across Native View Engine.

`nativeview-timer` provides [`sleep_ms`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=sleep_ms) and [`Sleep`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=Sleep) for UI hover delays, tooltip timers,
query retry backoffs, and debouncing without pulling in Tokio or any async runtime.
Re-exported from the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate as
`nativeview::timer`.

**Rust-only crate:** `nativeview-timer` is an executor-agnostic Rust `Future` sleep utility
shared internally by Rust UI and query crates. Foreign languages do not ship bindings for it
because each language provides native async sleep (`Task.sleep` in Swift, `delay` in Kotlin,
`Future.delayed` in Dart, `std::this_thread::sleep_for` in C++, `setTimeout` in TypeScript);
see [Language SDKs](https://nativeview.org/docs/sdks).

## Quick Start

Add `nativeview-timer` directly or enable `ui` / `query` on `nativeview`:

```toml
[dependencies]
nativeview-timer = "0.1"
```

Create and poll a cancel-on-drop [`Sleep`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=Sleep) future from any async executor (or drop it early to
cancel the underlying timer):

```rust
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};
use nativeview_timer::sleep_ms;

// Zero-millisecond sleeps complete immediately on the first poll.
let mut immediate = pin!(sleep_ms(0));
let waker = Waker::noop();
let mut cx = Context::from_waker(&waker);
assert_eq!(immediate.as_mut().poll(&mut cx), Poll::Ready(()));

// Dropping a pending sleep cancels its timer immediately.
let pending = sleep_ms(10_000);
drop(pending);
```

## Platform Backends & Architecture

- **Executor-agnostic**: [`Sleep`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=Sleep) only wakes the `Waker` it was last polled with. Inside a
  `ReactiveSurface`, that waker requests a host frame on every target (Web, Skia, Apple,
  Android, GTK, Qt, Windows).
- **Native targets**: one lazily spawned background thread (`nativeview-timer`) services every
  pending sleep via a deadline-ordered map and `Condvar` — zero async runtime dependencies.
  A thread that installs its own clock with [`set_guest_clock_hook`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=set_guest_clock_hook) has its sleeps end in
  [`poll_guest_timers`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=poll_guest_timers) instead, so a test can move time forward without waiting.
- **`wasm32` (`web-dom` feature, default)**: delegates to global `setTimeout` / `clearTimeout`
  (works in both `Window` and Web Worker scopes, chunking delays beyond `i32::MAX` ms).
- **`wasm32` (`--no-default-features`)**: uses a zero-dependency guest deadline wheel driven by
  [`poll_guest_timers`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=poll_guest_timers) and [`set_guest_timer_wake_hook`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=set_guest_timer_wake_hook).
- **Cancel-on-drop**: dropping an incomplete [`Sleep`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=Sleep) immediately unschedules it.

## Key APIs

- [`sleep_ms`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=sleep_ms) — create a cancel-on-drop [`Sleep`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=Sleep) future for a millisecond delay.
- [`Sleep`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=Sleep) — `Future<Output = ()>` representing a scheduled one-shot timer.
- [`default_sleep_callback`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=default_sleep_callback) — returns a platform-appropriate [`DefaultSleepCallback`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=DefaultSleepCallback) factory
  returning [`BoxedSleepFuture`](https://docs.rs/nativeview-timer/latest/nativeview_timer/?search=BoxedSleepFuture) for dependency-injected schedulers and retry loops.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
