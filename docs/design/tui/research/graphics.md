# TUI Graphics Research: Pixels, Shaders, Video & CPU Rasterization

Date: 2026-12-11. Target: `packages/backends/tui` (MIT, Edition 2024, `unwrap_used = "deny"`, `panic = "deny"`, zero per-frame allocations on hot paths).

> **Plan overrides:** [Design Decision #5](../README.md#3-decisions) drops `resvg` (cannot read `SvgPicture`'s flat op stream; default features pull banned `memmap2`) in favor of `tiny-skia 0.12` alone replaying `SvgPicture` and `canvas` ops directly (scoped under `[INV:svg-native-every-host]` by [ADR-020](../../../architecture.md#adr-020-tui-render-target)), and keeps `wgpu` optional/feature-gated only in `shader/tui` and `gpu-canvas/tui`.

**Already in workspace:** `usvg = "0.51"`, `tiny-skia` (transitive + `[profile.dev.package.tiny-skia]`), `wgpu = "31.0.1"`, `base64 = "0.23"`, `flate2 = "1"`, `bytemuck = "1.25.2"`, `taffy = "0.16.0"`.

---

## 1. Crate Evaluations

### 1.1 `ratatui-image`
- **What:** Multi-protocol terminal image widget & capability picker (`v12.0.0`, MIT, MSRV 1.86, Edition 2024).
- **Deps:** `ratatui ^0.30.1`, `image ^0.25.6`, `icy_sixel ^0.5.0`, `base64-simd`, `flate2`, `rand`, `rustix`, `windows 0.58`, optional `chafa`.
- **Source-verified architecture:**
  - `Protocol::render` is `pub(crate)` and writes directly into `ratatui::buffer::Buffer` (`src/protocol.rs`); there is no public raw escape-sequence encoder API.
  - `Picker` (`src/picker.rs`) sends a single batched stdio query (Kitty `_Gi=...`, DA1 `CSI c`, tmux `CSI >c`, `XTVERSION CSI >q`, `CSI 16t`, iTerm2 `OSC 1337;ReportCellSize`, `OSC 11;?`, `CSI 5n` terminator), prioritizes Kitty > iTerm2 > Sixel > Halfblocks, blacklists Kitty on `WezTerm`/`contour` (no Unicode placeholders) and all protocols on `Konsole`, and wraps queries in tmux DCS passthrough when needed.
  - Kitty Unicode placeholders (`src/protocol/kitty.rs`): transmits RGBA (`f=32`) via `t=s` POSIX shm (Unix; `write_all` on Linux to avoid `SIGBUS`, `mmap` on macOS/BSD), `t=d` 4096-b64-char chunks, or `o=z` zlib (`flate2` level 1) with `U=1`, placing `U+10EEEE` + `(row, col, id_extra)` diacritics and encoding the low 24 bits of `id` in `fg`. Clipping, scrolling, and partial redraws work natively without `Skip`.
  - Sixel/iTerm2 place the entire escape sequence in cell `(0, 0)` and mark remaining cells `Skip` (no partial clipping).
- **Verdict:** Reject as a dependency (coupled to `ratatui::Buffer`, pulls `image` + `windows 0.58`, allocates per encode); use its `Picker` probe sequence and Kitty placeholder math as design reference.

### 1.2 `icy_sixel`
- **What:** Pure-Rust Sixel encoder & decoder (`v0.7.0`, MIT OR Apache-2.0, Edition 2021; only `quantette 0.6` and `thiserror 2.0` deps; works on Linux/macOS/Windows).
- **Behavior (`encoder.rs`):** Wu (default) or K-means 2–256 color quantization + Floyd–Steinberg dithering + RLE per 6-row band. Allocates per call with no caller-provided output buffer.
- **Verdict:** Use behind a feature flag, gated by a `(content_hash, px_w, px_h)` cache so it only encodes on dirty or resized regions.

### 1.3 `sixel-rs` & `viuer`
- **`sixel-rs 0.5.0`:** Wraps C `libsixel`, non-Windows only, requires C toolchain. Reject.
- **`viuer 0.11.0`:** Hardcodes `std::io::stdout()` (`src/lib.rs`), no `Write` sink or cell buffer integration, no Kitty Unicode placeholders. Reject.

### 1.4 Kitty Graphics Protocol Crates
- **`kittage 0.4.0`:** MPL-2.0 (license mismatch for MIT workspace), adds `memmap2`/`psx-shm`/`winmmf`, no animation frames.
- **`kitty-graphics-protocol 0.1.3` / `little-kitty` / `bboxy450-kitty-graphics`:** Small/early or missing shm, compression, or Unicode placeholders.
- **Verdict:** Implement our required Kitty subset (`a=T,f=32,U=1`, `t=d`/`o=z`/`t=s`, `a=d`, `U+10EEEE` diacritic table, tmux passthrough) in-house (~250 LOC) on existing workspace `base64` + `flate2` with reusable scratch buffers for zero per-frame allocations.

### 1.5 `tui-shader`
- **What:** Headless `wgpu` WGSL fragment shader widget (`v0.0.10`, MIT OR Apache-2.0, MSRV 1.88, unstable).
- **Source-verified issues (`src/state.rs`, `src/canvas.rs`):** Pulls `wgpu 27` (conflicts with workspace `31.0.1`), creates a new `wgpu::Device`/`Queue` per widget, blocks synchronously on `pollster::block_on` + `device.poll`, never updates `self.width`/`self.height` (reallocates textures/buffers every frame when rect != `64×64`), renders 1 px per cell, and panics via `.expect(...)`.
- **Verdict:** Reject. Where headless GPU shaders are enabled (`shader/tui`, `gpu-canvas/tui` behind an optional feature), use workspace `wgpu 31.0.1` with one shared `Device`/`Queue`, double-buffered non-blocking `MAP_READ` staging buffers, and feed RGBA into `PixelPresenter`.

### 1.6 `tachyonfx`
- **What:** Post-render cell-buffer effects (`v0.25.3`, MIT), coupled to `ratatui_core::buffer::Buffer`.
- **Verdict:** Reject (incompatible with our own `CellGrid`; `nativeview-motion` + `packages/core/physics` already own animation math, and cell opacity/blur helpers take ~100 LOC zero-alloc directly on our grid).

### 1.7 Sub-Cell Rasterizers & Terminal Video (`mpv`, `timg`, `chafa`)
- **`drawille 0.3.0`** (unmaintained 2021, monochrome) & **`rsille`** (allocates `Vec`/`String`): Reject. Mapping `&[u8]` RGBA to half-blocks (`▀`), quadrants (`2×2`), sextants (`2×3`), or braille (`2×4`, `U+2800..U+28FF`) is ~100 LOC zero-alloc directly on `CellGrid`. Note: sextant/octant font coverage varies on default macOS/Windows fonts, while half-block and braille are universal.
- **`chafa` / `chafa-sys` / `chafa-syms-rs`:** Broad Unicode symbol art, but `chafa` and pure-Rust `chafa-syms-rs` are LGPL-3.0 (incompatible with MIT-only static linking). Reject.
- **Video/camera takeaway (`mpv --vo=kitty` / `timg`):** Decode/capture into a reused RGBA ring buffer sized to `cell_rect * cell_px`, push through `PixelPresenter`, reuse one Kitty `image_id` per video/camera node (`a=T,i=<id>,U=1`, `t=s` locally, `t=d,o=z` over SSH) so placeholder cells stay unchanged across frames, and drop frames under stdout write backpressure.

### 1.8 CPU Rasterizers for Headless / SSH (No GPU)
- **`tiny-skia 0.12.0` (BSD-3-Clause):** Pure-Rust SIMD 2D CPU rasterizer (SSE/AVX2, NEON, WASM SIMD128), tiny deps (`arrayvec`, `bytemuck`, `cfg-if`, `log`, `tiny-skia-path`), already in workspace. `PixmapMut::from_bytes(&mut buf, w, h)` enables zero-alloc per-frame rasterization of `SvgPicture` and `canvas` ops.
- **`resvg 0.51.0`:** Renders `usvg::Tree` into `tiny_skia::PixmapMut`, but cannot consume `SvgPicture` flat op streams directly and pulls banned `memmap2` under default features (dropped per Decision #5).
- **`vello_cpu 0.5.0`:** Active Linebender SIMD CPU renderer, but panics on complex filter graphs, lacks multithreaded filter support, and has churning APIs. Watchlist only.

---

## 2. Terminal Graphics Protocol Support Matrix

| Terminal | Kitty Graphics | Kitty Placeholders (`U=1`) | Sixel | iTerm2 (`OSC 1337`) | 24-bit Truecolor | Notes |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Kitty** | Yes | Yes | No | No | Yes | Reference implementation (`t=s` shm, `o=z` zlib) |
| **Ghostty** | Yes | Yes | No | No | Yes | Full Kitty + Unicode placeholders |
| **WezTerm** | Partial | No | Yes | Yes | Yes | Blacklist Kitty (no `U=1`); use iTerm2 or Sixel |
| **iTerm2** | No | No | Partial | Yes | Yes | `ReportCellSize` gives HiDPI scale |
| **Terminal.app (macOS)** | No | No | No | No | macOS Tahoe+ only | Half-block / braille fallback |
| **Windows Terminal** | No | No | Yes (v1.22+) | No | Yes | Sixel broken inside tmux on WT |
| **foot (Wayland)** | No | No | Yes | No | Yes | Native Sixel; fast `CSI 16t` |
| **Alacritty** | No | No | No | No | Yes | Half-block / braille fallback |
| **tmux** | Passthrough | Passthrough | Native (>= 3.4) / passthrough | Passthrough | Yes | Requires `allow-passthrough` + DCS `\x1bPtmux;...\x1b\\` |

**Priority order:**
1. **Kitty (`U=1` placeholders)** — arbitrary clipping, z-order/scrolling, in-place video frame updates (`a=T,i=<id>`), `t=s` shm locally, `t=d,o=z` over SSH; disabled on blacklisted terminals (`WezTerm`, `contour`, `Konsole`).
2. **iTerm2 (`OSC 1337`)** — lossless 24-bit PNG/RGBA; top-left cell + `skip` (no partial clipping).
3. **Sixel (`icy_sixel`)** — 256-color quantized; top-left cell + `skip`.
4. **Half-block / Quadrant / Sextant blocks** — universal clipping fallback, zero protocol quirks, zero allocations.
5. **Braille (`U+2800..U+28FF`)** — 2×4 per cell for line charts, sparklines, and axes.
