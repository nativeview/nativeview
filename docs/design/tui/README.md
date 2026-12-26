# TUI Render Target Design

**Status:** M1–M5 and M6a shipped (`nativeview-backend-tui`, `nativeview-tui-app`, `hosts/tui-shell`, 26 module leaves); M6b verification open in `docs/BACKLOG.md`
**ADR:** [ADR-020](../../architecture.md#adr-020-tui-render-target)
**Backlog:** [docs/BACKLOG.md](../../BACKLOG.md) — *TUI Render Target*
**Research:** [core](./research/core.md) · [graphics](./research/graphics.md) · [frameworks](./research/frameworks.md) · [testing](./research/testing.md) · [codebase](./research/codebase.md)

---

## 1. Goal

Add a terminal render target (`packages/backends/tui` + `packages/framework/tui-app` + `hosts/tui-shell`) to `native-view-engine` with long-term parity for every UI, interaction, and rendering capability that makes sense in a terminal, including inline pixel graphics (Kitty Unicode placeholders, iTerm2, Sixel) and sub-cell fallbacks (half/quadrant/sextant blocks, braille).

The target runs in-process over `NodeStore` (`StoreBackend`) and supports cross-boundary `NV02` / `nv dev` hot reload via `StoreWireReplica`, with zero steady-state per-frame heap allocations (`CountingAlloc`) and full Unix + Windows ConPTY support.

---

## 2. Architecture

```
hosts/tui-shell (binary only: arguments, demo, every module leaf)
  │                         an app binary (nativeview::tui::run_reactive_app)
  └───────────┬───────────────────────┘
              ▼
packages/framework/tui-app (nativeview-tui-app)
  ├─ Own tty driver (rustix termios / windows-sys console) + RAII restore + panic/signal hooks
  ├─ Own sans-I/O VT input decoder on vtparse 0.7 (keys, Kitty kbd, SGR 1006/1016, focus, paste, replies)
  ├─ One-RTT startup capability probe (DA1 sentinel) + TimerVsyncPacer frame loop
  └─ StoreWireReplica<TuiBackend> + HotReloadClient (client_kind = "tui") + EventBatchBuf
       │
       ▼
packages/backends/tui (nativeview-backend-tui)
  ├─ StoreBackend over LaidOutScene<L> + CompositorScene (direct, no HeadlessBackend wrapper)
  ├─ Cell TextMeasurer (shared line-breaker with cell painter; unicode-width + Mode 2027)
  ├─ Cell ReplaySink (rects, box-drawing borders, rounded corners ╭╮╰╯, opacity blend, clips,
  │   outline/focus ring, scrollbar thumb, backdrop, text/paragraph, plugin hooks)
  ├─ RetainedTableRegistry<TuiTableSystem> over SlotRegistry (slot-indexed, 0-alloc dispatch)
  ├─ Fixed-size Copy CellGrid + per-frame grapheme arena + 0-alloc BufferDiff
  ├─ ANSI flusher (mode 2026 sync output, RGB->256/16 quantizer, OSC 8 hyperlinks, CUP/DECSCUSR cursor)
  └─ PixelPresenter (Kitty U=1 placeholders, iTerm2 OSC 1337, Sixel via icy_sixel, sub-cell blocks, braille)
       │
       ▼
packages/modules/<cap>/tui/ (opt-in leaves)
  ├─ Controls & popups: button, checkbox, toggle, text-input, slider, progress, stepper,
  │   segmented-control, select, date/time/color pickers
  └─ Raster/media: tiny-skia 0.12 (svg, canvas, charts, gauge), image, video, camera, blur,
      optional feature-gated wgpu (shader/tui, gpu-canvas/tui)
```

---

## 3. Decisions

### 1. Delivery Order & Seam Factoring
- **Decision:** Build a thin live vertical slice (M1) first; factor shared seams only once two consumers (`skia` and `tui`) are live. Perform only two up-front extractions: rename `SkiaFrameHook` to renderer-neutral `CompositorFrameHook` in `nativeview-compositor`, and parameterize `HotReloadClient` with `client_kind`.
- **Rejected:** Up-front workspace-wide refactoring of Skia, session management, and editing before any TUI runs live — high blast radius across dozens of tests and risks abstracting the wrong seam before terminal requirements are verified end-to-end.

### 2. Layout Units (U1)
- **Decision:** Lay out in logical points with `Viewport { width: cols * CELL_W, height: rows * CELL_H, scale_factor: 1.0 }`, using a default `8×16` cell size (or probed cell pixel dimensions). The cell `TextMeasurer` and TUI measure hooks return exact cell multiples. The painter snaps cumulatively (`round((x + w) / cw) - round(x / cw)`) so sibling edges align without gaps or overlaps, clamping any `border_width > 0` to at least 1 cell. Add `PlatformLook::Terminal` in `nativeview-ui` (`packages/framework/ui/src/theme/platform_look.rs`) for terminal spacing, borders, and flat elevation, and an optional CSS-standard `@media (grid)` predicate via one `MediaQuery::flags` bit (zero struct growth, valid CSS on Web).
- **Rejected (U2 — per-axis Taffy cell rounding):** Taffy rounds coordinates after solving (`round.rs` `commit_round_walk`), so 1px borders, 4px gaps, and 6px rails collapse to 0 cells. U2 also breaks host-conformance DIP geometry tolerances and requires changing `Viewport` construction in every backend.

### 3. Terminal I/O & VT Input Decoding
- **Decision:** Use `vtparse 0.7` as a runtime dependency paired with an in-house sans-I/O VT input decoder (~300 LOC: keys including Kitty keyboard protocol, SGR 1006/1016 mouse, focus events, bracketed paste, DA1/DA2/XTVERSION/DECRQM/CSI 16t/OSC 10/11/52 replies, and APC Kitty graphics replies) and an in-house tty driver (~150 LOC) built on `rustix` termios and `windows-sys` console (both already in `Cargo.lock`). Runtime and tests share the same `vtparse` parser.
- **Rejected:**
  - `termina`: open upstream bugs (`helix-editor/termina#35` misparsing APC sequences as key events, `#32` parser deadlock on DA2/XTVERSION, `#18` Windows Ctrl+Shift), plus missing DA1 parameter retention and `CSI 6;h;w t` parsing.
  - `crossterm`: hides CSI/OSC/DCS capability replies needed for probing, pulls legacy `winapi`, and leaves `window_size()` unimplemented on Windows.
  - `termwiz`: 38 direct dependencies and no async event stream.
  - `termion`: Unix-only (breaks Windows parity).

### 4. Color Depth Detection & Quantization
- **Decision:** Own capability detection (`COLORTERM` / `TERM` / startup probe) and an RGB-to-256/16 quantizer (~100 LOC, reusing `nativeview-ui` theme OKLCH math where appropriate).
- **Rejected:** `termprofile` (adds `palette`/`termini` dependencies for small detection/quantization logic) and `terminal-colorsaurus` (duplicates tty raw-mode handling once our own decoder reads OSC 10/11 and mode 2031 on the main stream).

### 5. Vector & Canvas Rasterization
- **Decision:** Use `tiny-skia 0.12` only (bump `Cargo.lock` from `0.11.4` to avoid dual versions), replaying `SvgPicture` flat op streams and `canvas` recorded ops directly into pooled `PixmapMut` buffers. [ADR-020](../../architecture.md#adr-020-tui-render-target) scopes `tiny-skia` as the terminal's vector API under `[INV:svg-native-every-host]` (the invariant's own wording updates only when the `svg/tui` leaf lands). `wgpu` is optional and feature-gated only in `shader/tui` and `gpu-canvas/tui`.
- **Rejected:**
  - `resvg`: cannot read `SvgPicture`'s flat op stream directly, and its default features pull banned `memmap2`.
  - Skia CPU (`skia-safe`): pulls heavy C++/Skia build weight into terminal and headless SSH builds.
  - `vello_cpu`: API churn and panics on complex filter graphs.

### 6. Cell Buffer & Diffing
- **Decision:** Build an in-house grid of fixed-size `Copy` cells with an inline grapheme fast path (`<= ~12` B UTF-8) and a per-frame-cleared grapheme arena for long ZWJ clusters and Kitty `U+10EEEE` placeholder diacritics, guaranteeing 0 steady-state heap allocations per frame. Borrow `ratatui-core`'s `BufferDiff` wide-character algorithm (`covered`, trailing-cell invalidation, `VISIBLE_ON_BLANK`, `skip`).
- **Rejected:** `ratatui-core` (11 required dependencies including unused `kasuari` Cassowary solver, `lru`, and `strum`; no per-cell `hyperlink_id` for OSC 8; `CompactString` heap-spills graphemes > 24 B).

### 7. Hosting & Session Architecture
- **Decision:** Implement `StoreBackend` + `CompositorScene` wrapping `LaidOutScene<L>` directly (never `HeadlessBackend`; `nativeview-compositor` already depends on `nativeview-layout`). Avoid a big upfront session crate; once TUI runs live, extract a small `RetainedSession` (W3C key funnel, close-request routing, `HotAppSlot`, `CoreHostServices`, scroll input, frame ticks), move `HotReloadClient` to `nativeview-wire`, and move `TextExchange` to `nativeview-engine`.
- **Rejected:**
  - `SurfaceRuntime`: exposes only flat `NvSceneView`, not `&NodeStore` or `CompositorScene`, preventing `TuiTableSystem` leaves and compositor replay.
  - `HeadlessBackend` wrapper: unnecessary indirection over `LaidOutScene`.
  - Big upfront session crate: delays the vertical slice and widens early refactor churn.

### 8. Shared Seam Placement
- **Decision:**
  - Place `EditHandler` in `nativeview-layout` (not `nativeview-engine`, because `nativeview-layout` depends on `nativeview-engine` and placing it in `engine` would create a cycle) and add `TextMeasurer::move_caret_visual` (defaulting to logical grapheme stepping, overridden by `CosmicTextEngine` to keep BiDi support).
  - Move the text-input edit state machine into the `packages/modules/text-input` root behind an optional `editing` feature.
  - Move motion frame hooks into the `packages/modules/motion` root behind a `compositor` feature, delete `packages/modules/motion/skia`, and update the `MOTION_SKIA_SRC` guard.
  - Factor a minimal `CompositorTableSystem` supertrait and `RetainedTableRegistry<S>` over `SlotRegistry` (holding only compositor/commit masks and `impl CompositorPlugins`); Skia GPU fields stay inside `packages/backends/skia`.
- **Rejected:** Placing `EditHandler` in `nativeview-engine` (crate cycle); duplicating `SlotRegistry` commit/mask orchestration in TUI (violates `[INV:no-duplicate-functions]`); maintaining separate `motion/skia` and `motion/tui` wrappers over the same `CompositorFrameHook`.

---

## 4. Milestones

- **M1 — Boxes and text live**
  - `packages/backends/tui`: cell `ReplaySink` over `LaidOutScene` + `CompositorScene` (filled/snapped/rounded rects, box-drawing borders, rounded corners `╭╮╰╯`, opacity via color blend, clips, outline/focus ring, scrollbar thumb, backdrop, text/paragraph); fixed-size `Copy` cell grid + grapheme arena + zero-alloc `BufferDiff`; cell `TextMeasurer` sharing one line breaker with the painter; ANSI flusher with mode 2026 synchronized output, color depth downgrade, and OSC 8 hyperlinks.
  - `packages/framework/tui-app`: `vtparse 0.7` sans-I/O decoder + `rustix`/`windows-sys` tty driver, one-RTT startup capability probe with DA1 sentinel, RAII terminal guard + panic hook + `SIGINT`/`SIGTERM` restore, resize handling, `TimerVsyncPacer` loop, hardware cursor (`CUP`/`DECSCUSR`) positioned at the focused caret each frame, key/mouse/focus/paste -> `EventBatchBuf`, `Tab` focus traversal, close-request routing via `nativeview_abi::CLOSE_KEY_ESCAPE`, scroll wheel/keys, and `--screenshot` as text.
  - Text goldens via `nativeview_test_support::golden::assert_text_golden`. Composed `nativeview-ui` widgets render out of the box.
- **M2 — Shared seams, first module leaves & `nv dev -t tui`**
  - Extract shared seams (Decisions #7 and #8) and land `TuiTableSystem` with `button`, `checkbox`, and `toggle` leaves (each landed verified, respecting the L3 non-stub rule).
  - Wire `nv dev -t tui` (`HostShell::Tui`, `DevLaunchTarget::Tui`, terminal handoff disabling `nv dev` stdin shortcuts/log clashes, `HotReloadClient` `client_kind = "tui"`).
  - Wire umbrella `packages/nativeview` `tui` feature + `register_standard_tui_systems`, `packages/tools/scaffold` `Leaf::Tui`, `NAMED_EXTENSION_POINTS += TuiTableSystem`, and `LEAF_ALLOWLIST += "tui"`.
- **M3 — Form controls & popups**
  - `text-input` (over the shared `editing` state machine and `EditHandler`), `slider`, `progress`, `stepper`, `segmented-control`, `select`, and `date-picker` / `time-picker` / `color-picker` popups.
- **M4 — Inline pixel graphics & raster leaves**
  - `PixelPresenter` supporting Kitty (`U=1` placeholders, `t=s` POSIX shm locally, `t=d,o=z` zlib over SSH detected via `SSH_CONNECTION`/`SSH_TTY`), iTerm2 (`OSC 1337`), Sixel (`icy_sixel 0.7` behind a feature flag with content-hash caching), half/quadrant/sextant blocks, and braille, with frame dropping under stdout backpressure.
  - Leaves: `image`, `shader`, `canvas`, `charts`, `gauge`, `svg` (`tiny-skia 0.12`), `gpu-canvas`, `video`, `camera`, and `blur`.
- **M5 — Terminal OS services & parity guard**
  - OSC 52 clipboard leaf, OSC 11 + mode 2031 dark-mode detection, and the `[INV:tui-leaf-parity]` guard (every module with a `skia/` leaf has a `tui/` leaf or a listed shrink-only exemption reason).
- **M6 — Full verification, conformance & user docs**
  - `vtparse` escape-stream assertions, `vt100` + `portable-pty` (dev-dependencies only) PTY E2E tests (including Windows ConPTY), `Host::Tui` conformance runner, `scripts/check-all.sh --only tui`, live Kitty/WezTerm visual verification screenshots, and user-facing docs.

---

## 5. Repository Guards Every Slice Must Respect

- `APPROVED_HOST_CARGO_TOMLS` (`packages/tools/arch-invariants/src/dag/mod.rs`) for `hosts/tui-shell` (binary only, zero library code).
- `Placement-Growth` commit trailers for new entries in `BACKEND_SUBMODULES`, `BACKEND_PROD_LOC`, and `HOST_PROD_LOC`.
- `[[bench]]` targets and `nativeview_test_support::CountingAlloc` zero-alloc guards per new crate.
- `workspace-hack` wired only under `[target.'cfg(not(target_arch = "wasm32"))'.dev-dependencies]`.
- Publish closure metadata or `publish = false` on every new crate (`[INV:publish-closure-clean]`).
- `[INV:backend-no-capability-names]`: zero module tokens in `packages/backends/tui` file or item names (use `raster_id`, not `image_id`; `uri_id`, not `link_*`).
- Eviction guards: zero `image`/`link`/`text-input`/`table-semantics` symbols in core or backends.
- Close-request routing strictly via `nativeview_abi::CLOSE_KEY_ESCAPE` and `LaidOutScene::dispatch_routing_close_request` (`[INV:close-request-single-path]`).
- Never read `Layout::DISPLAY` directly in `packages/backends/tui`, `packages/framework/tui-app`, or `hosts/tui-shell` (`[INV:host-effective-display]`).
- L3 modules cannot list `stub` leaves in `docs/progress.json`: every TUI leaf on an L3 module lands verified or stays out of tree.
- `[INV:no-duplicate-functions]`, `[INV:max-650-lines]`, `[INV:no-flat-dir-clutter]` (`<= 16` `.rs` files/dir), and `[INV:no-stutter-names]`.

---

## 6. Risks

- **Anisotropic grid vs pixel-authored UIs:** Pixel-oriented spacing/heights in `nativeview-ui` can render sparse or clip when snapped to `8×16` cells; mitigated by `PlatformLook::Terminal`, cumulative edge snapping, cell-multiple measure hooks, and `@media (grid)`.
- **Unicode & line-break drift:** Any width disagreement between `TextMeasurer`, the cell painter, and the host terminal corrupts column alignment; mitigated by one shared line-breaker, pinned `unicode-width`, and Mode 2027 negotiation.
- **Terminal input constraints:** Bare `ESC` is ambiguous with escape sequences (mitigated by Kitty keyboard protocol + short escape timeout); key-up events require Kitty keyboard protocol; hover requires SGR 1003 motion tracking; terminals deliver committed IME text without preedit (hardware cursor anchored via `CUP` at the caret handles OS IME candidate windows).
- **TTY ownership in `nv dev`:** `nv dev` reads raw stdin shortcuts and writes logs to stdout; `nv dev -t tui` must hand off the terminal cleanly while the child runs.
- **Windows ConPTY testing:** ConPTY emits startup/resize `ESC[6n]` DSR queries, repaints stale content on resize, and can deadlock teardown if child pipes are not drained before dropping the master handle; M6 PTY tests must implement the ConPTY safeguards documented in [research/testing.md](./research/testing.md).
- **Accessibility:** Terminals have no structured OS accessibility protocol (AccessKit equivalent); anchor the hardware cursor on the focused control/caret, wrap repaints in DEC 2026 sync output, and expose `SemanticTree` for tests and a future linear screen-reader mode.
