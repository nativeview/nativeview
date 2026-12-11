# TUI Frameworks, Widget Ecosystems & Design Lessons

Date: 2026-12-11. Target: in-process Rust `StoreBackend` (`packages/backends/tui`) reusing `native-view-engine`'s Taffy layout, hit-testing, and semantics with zero per-frame allocations (`CountingAlloc`) and Unix + Windows parity.

> **Plan overrides:** [Design Decisions #2, #6, and #8](../README.md#3-decisions) select U1 point layout (rejecting U2 cell-unit Taffy rounding), an in-house `Copy` cell grid with grapheme arena, and `packages/modules/text-input` root editing over `EditHandler` (rather than adding `tui-input`); [M6](../README.md#4-milestones) uses `vtparse 0.7` + `vt100` + `portable-pty` rather than `avt`.

---

## 1. Framework Prior Art

### iocraft (Rust, `v0.9.7`, MIT/Apache-2.0)
- Declarative React-like Rust TUI (`element!` macro, hooks) using `taffy 0.5.2` for Flexbox + CSS Grid.
- **Verified lessons (`render.rs`, `canvas.rs`, `scroll_view.rs`, `text_input.rs`):**
  - Preserves Taffy layout cache with `set_layout_style_if_changed` so redraws/scrolls do not re-measure text.
  - Clips without offscreen buffers via `Canvas::subview_mut_with_clip(origin, clip: Rect<i64>)` widened to `i128` before clamping (preventing huge scroll offsets from overflowing), exposes `visible_rect()` for virtualized painting, and clears broken wide-char halves (`clear_partial_glyphs`).
  - `TextInput` tracks `CursorPosition { offset, at_row_end }` to disambiguate soft-wrap line boundaries.
- **Do not adopt as a dep:** owns its own React/hook runtime, lags on `taffy 0.5.2` and `unicode-width 0.1`, allocates a new `Canvas` per render.

### Textual (Python, `v8.2.8`, MIT)
- Retained-mode CSS-styled TUI with DOM, compositor, focus tree, and widget library.
- **Lessons:** Named CSS layers composited as clipped line spans, central focus management with `Tab`/`Shift+Tab` (pitfall: priority `Tab` clashes with widgets that want `Tab`, such as editors), SGR mouse hit-testing, and headless `Pilot` testing. Screen-reader integration remains unshipped.

### Bubble Tea / Lip Gloss / Bubbles (Go, `v2.0.9` / `v2.1.1` / `v2.2.2`, MIT)
- **Lessons:** Declarative `View` struct reconciling per-frame terminal modes (`AltScreen`, `MouseMode`, `Cursor` position/shape/visibility, `WindowTitle`) instead of imperative startup flags; explicit `(x, y, z)` `Layer` compositing in Lip Gloss v2; real terminal cursor reporting in `bubbles/v2` inputs for OS IME/a11y alignment.

### Ink (TypeScript / React, `v8.0.0`, MIT)
- **Lessons:** `contentOffsetX`/`contentOffsetY` clipped scrolling, `useFocusManager` cycling, filtering unrecognized CSI/mouse escape sequences before input reaches text controls, and an opt-in linear screen-reader output mode.

### OpenTUI (Zig + TypeScript, `v0.9.17`, MIT)
- Native-core TUI library with C ABI, Yoga Flexbox layout, `FrameBuffer`, per-cell node-ID hit-grid, native shadow-buffer diff, single buffered ANSI flush with DEC 2026 sync, nested scroll chaining (`scroll-chain.ts`), and conformance tests.
- **Lessons:** Validates the flat native cell buffer + diff + single DEC 2026 flush pipeline; `native-view-engine` already has Taffy + `LaidOutScene` hit-testing, with an optional flat `u32` cell hit-grid available if z-ordered overlay hit-testing becomes hot.

### Ratatui & Ecosystem (Rust, `v0.30.2` / `ratatui-core v0.1.2`, MIT, MSRV 1.88)
- **Verified lessons (`buffer/diff.rs`, `cell.rs`):** `Buffer::diff_iter` (`BufferDiff`) is zero-alloc and handles wide glyphs (CJK, VS16 emoji), `covered` cells from wide-char overwrites, `TrailingState` (`VISIBLE_ON_BLANK` modifiers: `REVERSED`, underlines, `BLINK`, `CROSSED_OUT`), and `skip` flags.
- **Do not adopt as a dep:** Pulls 11 required deps (`kasuari`, `lru`, `strum`, etc.), duplicates layout/style/widget traits, has no `hyperlink_id`, and spills > 24 B graphemes to heap.

### Cursive (`v0.21.1`, MIT) & tui-realm (`v4.1.0`, MIT)
- **Cursive:** Stale (2024-08, `Box<dyn View>` tree); borrow `StackView` modal focus trapping and semantic theme roles only.
- **tui-realm:** Duplicates `NodeStore` and event routing on top of `ratatui`. Ideas only.

### Rezi + Zireael (TypeScript + C11, `v0.1.0-beta.2`, Apache-2.0)
- **Lessons:** Strict separation of layout from framebuffer diffing, locked engine allocation ownership, pinned Unicode width policy shared across layout and renderer, unified RGBA sub-cell blitter ladder (half-block, quadrant, sextant, braille), active capability probing (`XTVERSION`/`DA1`/`DA2`/`DECRQM`/cell pixel size), frame coalescing, and seeded random-tree/event fuzz tests.

### Notcurses (`v3.0.17` C / `notcurses-rs v3.6.0`, MIT/Apache-2.0)
- **Lessons:** Blitter priority ladder (`PIXEL` > `3×2` sextants > `2×2` quadrants > `2×1` half-blocks > braille > `1×1`) and top-down alpha-aware plane compositing.
- **Reject as a dep:** System C library, stale Rust wrapper (2024-10), weak Windows packaging.

---

## 2. Rust Widget Crate Audit

| Crate | Version / Date | License | Direct Deps | Coupling / Allocation Notes | Verdict |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **`unicode-width`** | `0.2.3` (2026-10) | MIT/Apache-2.0 | 0 | `no_std`, zero-alloc | **Use** (pinned across layout & painter) |
| **`unicode-segmentation`** | `1.14.0` (2026-12) | MIT/Apache-2.0 | 0 | `no_std`, zero-alloc | **Use** (grapheme/word boundaries) |
| **`tui-input`** | `0.15.6` (2026-12) | MIT | 2 | Backend-agnostic with `default-features = false`; 4-unit model | **Borrow model** (shared `text-input` root handles editing) |
| **`ratatui-textarea`** | `0.9.5` (2026-11) | MIT | 4 | Coupled to `ratatui-core`/`ratatui-widgets` | **Borrow ideas** (`DataCursor`/`ScreenCursor`, wrap map) |
| **`tui-textarea`** | `0.7.0` (2024-10) | MIT | 1+legacy | Unmaintained (superseded by `ratatui-textarea`) | **Reject** |
| **`edtui`** | `0.11.11` (2026-12) | MIT | 6 | Coupled to `ratatui-core` + `crossterm` | **Reject** |
| **`tui-scrollview`** | `0.6.8` (2026-09) | MIT/Apache-2.0 | 3 | Allocates full offscreen content `Buffer` every frame | **Reject** (use `clip_rect` + `visible_rect`) |
| **`tui-popup`** | `0.7.7` (2026-09) | MIT/Apache-2.0 | 5 | Thin `ratatui` wrapper (~350 LOC) | **Reject** (use engine overlays) |
| **`tui-tree-widget`** | `0.24.1` (2026-08) | MIT | 3 | Coupled to `ratatui-core`/`ratatui-widgets` | **Borrow ideas** (flat visible-row projection) |

---

## 3. Cross-Cutting Design Lessons

1. **Width & line-break parity:** Pin the exact same `unicode-width` version and width policy (including Mode 2027) in both Taffy's `TextMeasurer` and the cell painter; avoid independent floor/ceil on sibling coordinates (use cumulative snapping).
2. **Focus & input hygiene:** Reuse `LaidOutScene` focus traversal and modal focus trapping (`TopLayerIndex`). Allow focused widgets to consume keys (e.g., `Tab` in multiline inputs) via `prevent_default()` before global traversal. Filter unrecognized CSI/OSC sequences so raw escape bytes never leak into text inputs.
3. **Overlays & clipping:** Paint in stacking-context order into one cell buffer with an `i128`-clamped `clip_rect` stack; clear wide-char halves (`clear_partial_glyphs`) and cell hyperlinks when an opaque overlay overwrites them.
4. **Scrolling:** Never allocate an offscreen content buffer (`tui-scrollview` anti-pattern). Maintain `scroll_offset` + ancestor `clip_rect`, expose `visible_rect()` for virtualized painting, and support nested scroll chaining.
5. **Declarative per-frame terminal state:** Reconcile cursor position/visibility/shape, mouse tracking modes (`?1006h`, `?1002h`/`?1003h` only when listeners need hover/drag), and window title per frame, wrapped in DEC 2026 synchronized output (`CSI ? 2026 h` ... `l`).
6. **Accessibility:** No cross-terminal structured a11y protocol exists yet; VoiceOver, NVDA, and Orca read the text grid and follow the hardware cursor. Anchor the hardware cursor on the focused control/caret, use DEC 2026 sync output, and plan an opt-in linear screen-reader mode driven from `SemanticTree`.

---

## 4. IME Handling & Hardware Cursor Best Practices

Terminals anchor the OS IME candidate/pre-edit window directly to the hardware terminal cursor even when hidden (`CSI ?25l`):

1. Always emit `CUP` (`CSI row;col H`) at the end of every frame flush to place the hardware cursor at the active text caret (or focused interactive control).
2. Show the real cursor (`CSI ?25h` + `DECSCUSR`: `CSI 5 q` bar / `CSI 2 q` block) when a text input is focused instead of faking reverse-video carets; hide (`CSI ?25l`) only when no text input is focused.
3. Propagate `Option<(u16, u16, CursorShape)>` from the focused node in layout coordinates, clamped to its `visible_rect`, so wrappers/modals never drop the cursor declaration.
4. Compute cursor columns via `unicode-width` display columns (not byte/char indices) after layout and scroll clamping.
5. Enable bracketed paste (`CSI ?2004h`) so IME-committed multi-char strings and pastes arrive as atomic text events rather than triggering keybindings.
