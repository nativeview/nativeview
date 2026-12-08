# `nativeview-example-date-text-showcase`

Standalone interactive showcase colocated inside `packages/modules/date-text/example/`, built on `nativeview-view` (`view!`), `nativeview-ui`, and `nativeview-date-text` (`DateText`, `DateTextMode`, `StackTextBuf`, `write_iso8601_utc`, `DateTextTickHook`).

## What It Exercises

- **All 6 `DateTextMode` variants**:
  - `Timer` — live elapsed stopwatch or unsigned distance to/from `target_epoch_s` (`MM:SS` / `H:MM:SS`).
  - `BoundedCountdown` — countdown clamped to `0:00` once `now >= target_epoch_s` and respecting `start_epoch_s`.
  - `Relative` — compact unsigned relative duration (`45s`, `2m 30s`, `2h 15m`, `3d`).
  - `Offset` — signed relative offset (`+2m 30s`, `-45m`, `now`).
  - `Time` — UTC wall-clock time (`HH:MM`).
  - `Date` — UTC calendar date (`YYYY-MM-DD`, including leap days and negative pre-1970 epochs).
- **Timestamp presets & live epoch controls**:
  - Switch between `+2m 30s` (future countdown), `+2h 15m` (multi-hour offset), `-45m` (past timestamp clamping `BoundedCountdown` to `0:00`), `Stopwatch` (`start_epoch_s` set with `target_epoch_s = 0`), and `Fallback` (unset anchors rendering verbatim escaped fallback text and omitting `<time datetime>`).
  - Switch reference epochs (`2024-02-29 UTC`, `2030-06-21 UTC`, `1969-12-31 UTC`) and nudge the target by `-60s` / `+60s`.
  - Live comparison strip mounting all 6 `DateTextMode` nodes side by side alongside the primary display and ISO-8601 UTC metadata badges.
- **Desktop Skia & Web `<time>` targets**:
  - Desktop Skia binary (`date-text-showcase`): opens an interactive desktop window with `DateTextSkiaSystem` + `DateTextTickHook` at `TickPriority::TIMER`, or runs deterministic CPU-Skia verification via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web WASM (`--features web`): mounts `WebBackend` + `DateTextWebSystem` + `DateTextTickHook` into [`web/index.html`](./web/index.html) via `start_date_text_showcase("app")` and exposes `start_date_text_showcase_pinned` for deterministic browser tests.

## Build, Run & Verify

```bash
# Rust tests (deterministic offscreen Skia pixel verification across all 6 modes, presets, epochs, and nudges)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/date-text/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/date-text/example/Cargo.toml --all-targets -- -D warnings

# Headless Skia smoke test (with optional --screenshot <path>)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/date-text/example/Cargo.toml -- --headless-smoke

# Interactive Skia desktop window (live wall-clock DateTextTickHook)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/date-text/example/Cargo.toml

# Web / wasm32-unknown-unknown compile check (WebBackend + DateTextWebSystem)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo check --manifest-path packages/modules/date-text/example/Cargo.toml --target wasm32-unknown-unknown --features web

# Build browser WASM bundle for web/index.html
(cd packages/modules/date-text/example && wasm-pack build --target web --out-dir web/pkg -- --features web)

# Live headless-Chrome wasm-bindgen-test verification (<time>, datetime, mode switches, presets, and fallback escaping)
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/date-text/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```
