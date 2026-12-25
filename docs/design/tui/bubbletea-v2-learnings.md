# TUI Improvements Inspired by Bubble Tea v2 — Blueprint

**Status:** Shipped (2026-12-12)
**Parent Design:** [docs/design/tui/README.md](./README.md) ([ADR-020](../../architecture.md#adr-020-tui-render-target))

## Shipped Commits

| Slice | Summary | Landed Commits |
| :--- | :--- | :--- |
| Blueprint | Reviewed design blueprint | `29a1ef05c` |
| Slice 1 | Zero-wakeup idle parking, plausible size clamping, shutdown query drain, live `CSI 16t`/`14t` resize re-probe | `8b8b53c6b`, `69b8e44df` |
| Slice 2 | `flush/` split, shortest-byte cursor moves, `EL` (`\x1b[K`) compression, `DECSCUSR` blink & `OSC 12`/`112` cursor color | `29266a8b4`, `8c8f5f2ee` |
| Slice 3 | Declarative `TerminalChrome` (`OSC 0`, `OSC 9;4`, `OSC 7501`, `OSC 7577`) & `TuiAppScene` Direct-FFI provider | `e01901460`, `bd1063df8`, `b56e6b15d` |
| Slice 4 | Non-destructive `TtyDriver::park`/`unpark`, `exec_interactive` handoff, Unix `Ctrl+Z`/`SIGTSTP`/`SIGCONT` | `b9f6e7601`, `9ea40affd` |
| Slice 5 | `ScreenMode::Inline`, `measure_inline_rows`, `sixelSpareRow`, per-screen Kitty stack, `write_above_inline`, `--inline`/`--max-rows` | `f914de335` |
| Slice 6 | End-to-end PTY verification, live terminal dogfooding fixes (`PlatformLook::Terminal` `Input` recipe & demo `OSC 0`), user docs & roadmap updates | *(this slice)* |

---

## 1. Context & Goal

`packages/backends/tui` (`TuiBackend`) and `hosts/tui-shell` already ship a zero-allocation `NodeStore` → `CompositorScene` → double-buffered `CellGrid` pipeline with one-RTT DA1 capability probing, DEC 2026/2027/2031, Kitty keyboard + `U=1` placeholders, iTerm2/Sixel/block rasters, OSC 8/11/52, and 23 `tui/` module leaves.

An audit of `charmbracelet/bubbletea` v2 (`ultraviolet` / Cursed Renderer) surfaced a concrete set of terminal lifecycle, bandwidth, and declarative chrome capabilities that fit NV's data-oriented architecture without adopting Bubble Tea's string-rendering or string-offset mouse model.

This blueprint sequences all of them into 6 small, independently landable slices.

---

## 2. Architectural Principles & Repository Constraints

- **Zero steady-state heap allocations** in `AnsiFlusher` and the frame loop (guarded by `nativeview_test_support::CountingAlloc`).
- **Declarative host state**: terminal chrome (`title`, `indicator`, `status`, `resume`, `cursor` blink/color, `screen_mode`) is diffed per flush via dirty bitmasks rather than scattered across imperative one-off writes. This keeps hot-reload, suspend/resume, and inline↔alt-screen transitions consistent.
- **No capability names in `packages/backends/tui`** (`[INV:backend-no-capability-names]`): every module dir name under `packages/modules/` (`progress`, `gauge`, `notifications`, `image`, etc.) is banned as a whole word in any item/file/dir name under `packages/backends/*/src` and in `BACKEND_SUBMODULES` `why` strings. Use protocol-neutral names (`Osc94Indicator`, `TerminalChrome`, `set_indicator`, `ScreenMode`).
- **File size & placement hygiene**:
  - `packages/backends/tui/src/flush.rs` (574 LOC), `lib.rs` (635 LOC), and `raster/mod.rs` (641 LOC) are near the 650-line cap (`[INV:max-650-lines]`).
  - Place new `TuiBackend` helper `impl` blocks into submodules inside already-allowlisted directories (`flush/`, `terminal/`, `raster/`, `table_system/`) instead of adding top-level `BACKEND_SUBMODULES` entries.
  - Convert `flush.rs` → `packages/backends/tui/src/flush/` (`mod.rs`, `cursor.rs`, `chrome.rs`, `inline.rs`, `tests.rs`) in Slice 2 (with `Placement-Growth: BACKEND_SUBMODULES tui/flush/: <reason >= 24 chars>`).
  - Current `loc_ratchet.rs` ceilings: `packages/backends/tui` = `9_452`, `hosts/tui-shell` = `1_685` (`LOC_SLACK = 250`). Update ceilings with `Placement-Growth` commit trailers when needed.
- **Per-slice landing**: each slice lands via `land` + `test_changed`, followed by a fresh-eyes adversarial review before starting the next slice.

---

## 3. Slice Plan

### Slice 1 — Idle Parking, Window-Size Clamping, Shutdown Query Drain & Resize `CSI 16t`/`14t` Re-Probe

**Scope:** Low-risk robustness & power-efficiency wins in `packages/backends/tui` and `hosts/tui-shell`.

1. **Plausible window-size clamping** (`packages/backends/tui/src/terminal/tty/mod.rs`, `lib.rs`, `table_system/store.rs`):
   - Define `MAX_TERMINAL_DIM: u16 = 4096` and `MAX_TERMINAL_CELLS: usize = 1 << 20` (1 Mi cells).
   - Add `TerminalSize::is_plausible()` and `TerminalSize::clamp_plausible()`: clamp `cols` and `rows` to `1..=MAX_TERMINAL_DIM`, then enforce `rows = rows.min((MAX_TERMINAL_CELLS / usize::from(cols)).max(1) as u16)` so `cols * rows <= 1 Mi`.
   - Apply at all 4 allocation sites: `TtyDriver::window_size()`, `TuiBackend::with_layout()`, `TuiBackend::resize()`, and `StoreBackend::set_viewport()`.
2. **Zero-wakeup idle polling + async-signal-safe wake pipe** (`packages/backends/tui/src/terminal/tty/unix.rs`, `packages/framework/tui-app/src/session.rs`):
   - Store the raw wake-pipe write fd in `static WAKE_PIPE_TX: AtomicI32 = AtomicI32::new(-1)`.
   - Have all Unix signal handlers (`handle_exit_signal`, `handle_winch_signal`, and later `handle_tstp_signal`) save/restore `errno` and issue a non-blocking 1-byte `libc::write(fd, ...)` when `fd >= 0` so no signal arriving between the loop-top check and `poll(None)` can ever hang.
   - In teardown (`TtyDriver::drop`), call `restore_signal_handlers()` *before* storing `-1` into `WAKE_PIPE_TX` and closing `wake_tx` (prevents fd-reuse writes).
   - In `packages/framework/tui-app/src/session.rs`, pass `-1` (infinite wait) to `tty.read_input(&mut read_buf, poll_ms)` when `!active_render && esc_since.is_none()` (Windows `windows.rs` already maps `< 0` to `INFINITE` with `wake_event`).
3. **Shutdown query-reply draining** (`packages/backends/tui/src/terminal/tty/`, `terminal/input/mod.rs`, `packages/framework/tui-app/src/session.rs`, `clipboard.rs`):
   - Add `VtInputDecoder::is_mid_sequence(&self) -> bool` (`in_osc || in_csi || in_string || in_ss3 || expect_st_backslash`).
   - Place query tracking (`last_query_sent: Option<Instant>`, `in_flight_queries: u32`, `note_query()`, `note_query_reply()`) and `drain_queries(&mut self, decoder: &mut VtInputDecoder, max_wait: Duration)` on `TtyDriver` (shared between clean exit and Slice 4's `park()`).
   - Mark queries in flight when `run_startup_probe` times out (`!got_da1`), when `TtyOsc52Transport::query_sequence` times out, and when `session.rs` sends `OSC 11` / `CSI 16t` / `CSI 14t`.
   - Expire stale `in_flight_queries` automatically when `last_query_sent.elapsed() > 150ms` (so unsupported terminals never stall exit).
   - On clean exit: disable mouse/focus/paste first (so pointer motion cannot flood the drain), then drain up to `50ms` (extending by bounded `+25ms`, max `100ms`, if `decoder.is_mid_sequence()`).
4. **Live cell-pixel re-probe on resize (`CSI 16t` + `CSI 14t`)** (`packages/backends/tui/src/terminal/input/`, `probe.rs`, `table_system/` or `terminal/` helper, `packages/framework/tui-app/src/session.rs`, `dispatch.rs`):
   - Extend `ProbeReply` with `WindowPixels { height: u16, width: u16 }` for `CSI 4 ; height ; width t`.
   - On `SIGWINCH` / resize in `session.rs`, after `resize_and_recommit(sz)`, write `\x1b[16t\x1b[14t` and call `note_query()`.
   - Add `TuiBackend::apply_cell_pixels(cw, ch) -> bool` and `TuiBackend::apply_window_pixels(pw, ph) -> bool` (in a helper submodule to keep `lib.rs <= 650` lines) preserving `CSI 16t` precedence over `CSI 14t` and returning `true` only when metrics or `presenter.cell_pixels()` actually changed.

**Verification:** Unit tests for clamping (including `4096×4096`), `CSI 14t` parsing, `CellPixels` vs `WindowPixels` precedence, Unix signal wake-pipe delivery, and fake-pipe shutdown drain test; `test_changed`.

---

### Slice 2 — `AnsiFlusher` Bandwidth Optimizations & Hardware Cursor Blink / `OSC 12` Color

**Scope:** Split `flush.rs` → `flush/` directory, reduce SSH/TTY escape byte volume with 0 heap allocations, and complete hardware cursor fidelity.

1. **Module split (`packages/backends/tui/src/flush/`)**:
   - `mod.rs`: `AnsiFlusher` core orchestration.
   - `cursor.rs`: `CursorShape`, `HardwareCursor`, shortest-byte cursor movement emitter.
   - `tests.rs`: unit + `CountingAlloc` + `vt100` emulator equivalence tests (add `vt100 = { workspace = true }` to `packages/backends/tui`'s `[dev-dependencies]`).
   - Update `packages/tools/arch-invariants/src/placement/backend_allowlist.rs` (`tui/flush.rs` → `tui/flush/`) with `Placement-Growth` trailer.
2. **Shortest-byte cursor movement (`flush/cursor.rs`)**:
   - Replace unconditional `CUP` (`\x1b[y;xH`) with a 0-alloc `write_move_cursor(out, cur_x, cur_y, dst_x, dst_y, width, allow_absolute_row)`:
     - **Pending-wrap (`xenl`) safety**: whenever `cur_x >= width`, forbid `\b`, `CUB`, `CUF`, `CUD`, `VPA`, and bare `\n`; allow only `\r`, `\r\n`, `CHA`, or (when `allow_absolute_row`) `CUP`.
     - **Windows newline safety**: never emit bare `\n` for `dst_x == cur_x > 0` (use `CUD` `\x1b[B`); emit `\r\n` only when `dst_x == 0` and `dst_y == cur_y + 1`.
     - Same row (`cur_x < width`): `\r` (`dst_x == 0`), `\b` (`cur_x == dst_x + 1`), `CUF` (`\x1b[nC`), `CUB` (`\x1b[nD`), `CHA` (`\x1b[nG`), or `CUP`.
     - Other rows (`allow_absolute_row`): `VPA` (`\x1b[nd`, same column) or `CUP`.
3. **Erase-to-end-of-line (`EL`, `\x1b[K`) optimization**:
   - Track `bce_supported: bool` on `AnsiFlusher` (default `true` except `TERM=screen*` / unconfirmed non-BCE, where non-`TermColor::Reset` `EL` is disabled).
   - Scan `buf.curr()` for the remainder of the row `x..width`: eligible only if *every* cell in `curr[y][x..width]` has blank glyph (`' '`), `!is_continuation()`, `!CellFlags::SKIP`, `raster_id == 0`, `attrs == CellAttrs::NONE`, `uri_id == 0`, and identical downgraded `bg` (and `bg == Reset || bce_supported`), AND the number of *dirty* cells in `x..width` is `>= 4`.
   - Before emitting `\x1b[K`: close any open `OSC 8` URI, clear non-empty `CellAttrs`, emit target `bg` if changed, then write `\x1b[K` and advance past the row.
4. **Hardware cursor blink & `OSC 12` color**:
   - Add `pub blink: bool` and `pub color: Option<ColorRgba>` to `HardwareCursor`.
   - Map `DECSCUSR`: steady `2/4/6`, blinking `1/3/5` (`Default` stays `0`).
   - Diff `color`: emit `OSC 12;#rrggbb\x1b\\` on change, `OSC 112\x1b\\` when returning to `None` and in `tty/mod.rs` teardown.
   - Capture caret color in `CellReplaySink` (`LocalPaintOp::FillSnappedRect`) and expose optional `TuiPainter::set_caret_color`.

**Verification:** `vt100` emulator equivalence tests proving optimized ANSI output produces cell-for-cell identical terminal grids to naive `CUP` across wide chars, rightmost-column writes, colored backgrounds, hyperlinks, and sparse diffs; `CountingAlloc` 0-alloc test; criterion bench measuring output byte reduction.

---

### Slice 3 — Declarative Terminal Chrome (`OSC 0`, `OSC 9;4`, `OSC 7501`, `OSC 7577`) & `TuiAppScene` Wiring

**Scope:** Declarative, dirty-masked terminal chrome in `packages/backends/tui/src/flush/chrome.rs` + `TuiAppScene` Direct-FFI host binding in `hosts/tui-shell`. (All identifiers strictly capability-name-free per `[INV:backend-no-capability-names]`.)

1. **Declarative `TerminalChrome` state** (`packages/backends/tui/src/flush/chrome.rs`):
   - Maintain a `dirty_mask: u8` bitmask (`TITLE | INDICATOR | STATUS | RESUME`) bumped only when a setter mutates a field (zero-alloc steady-state frames; `invalidate_for_resume()` sets all active bits).
   - `title: Option<String>` → `OSC 0;<sanitized>\x1b\\` (strip ASCII control chars `0x00..=0x1F`, `0x7F`, cap at 256 bytes).
   - `indicator: Option<Osc94Indicator>` (`Normal(u8)` = 1, `Error(u8)` = 2, `Indeterminate` = 3, `Warning(u8)` = 4; `None` emits `OSC 9;4;0\x1b\\`). Percentage clamped to `0..=100`. Cleared on teardown.
   - `status: Option<ProgramStatus>` (`Idle`, `Working`, `Done`, `Blocked(ProgramStatusKind::{Permission, Question, Auth})`, `Error`, `Clear`, plus optional `message: Option<String>`):
     - Exact OSC 7501 wire format: `ESC ] 7501 ; state=<state>[:kind=<kind>][:msg=<base64>] ESC \\` (using `base64::Engine::encode_slice` into a stack buffer for 0 allocs).
     - On clean exit: emit `state=clear` if active status is `Working`/`Blocked`/`Idle`, while preserving `Done`/`Error` so terminal notifications remain visible.
   - `resume: Option<ProgramResume>` (`args: Vec<String>`, `dir: Option<String>`):
     - Exact OSC 7577 wire format verified against `charmbracelet/x/ansi` (SHA-256–authenticated `mac=` using `sha256(body + ":" + OSC7577_TOKEN)` per spec; add `sha2 = { workspace = true }` to `packages/backends/tui/Cargo.toml` — already in workspace `Cargo.toml`).
     - No-op when `OSC7577_TOKEN` is unset; emits signed `clear=1` when cleared from `Some` to `None`; preserved on exit if still set; re-emitted on unpark.
2. **`TuiBackend` API** (in `flush/chrome.rs` `impl TuiBackend` to keep `lib.rs <= 650` lines):
   - `chrome(&self)`, `set_window_title(...)`, `set_indicator(...)`, `set_program_status(...)`, `set_program_resume(...)`, `has_pending_chrome(&self) -> bool`.
   - In `packages/framework/tui-app/src/session.rs`: include `host.backend().has_pending_chrome()` in the frame flush condition so idle chrome updates (e.g. `set_surface_title`) flush immediately.
3. **`TuiAppScene` Direct-FFI provider in `hosts/tui-shell`**:
   - Add `nativeview-app-scene = { workspace = true }` (default `["spec"]` feature only, no native GUI deps).
   - Implement all 14 `AppSceneBackend` methods:
     - `set_surface_title(ROOT, title)` validates via `validate_surface_id` + `validate_title`, updates `TerminalChrome::title`, wakes loop.
     - `request_app_quit()` sets exit flag and wakes loop.
     - `close_surface(ROOT, _)` triggers exit flag; non-`ROOT` surface IDs return `NvModStatus::InvalidArg`.
     - `capabilities()` reports single-surface terminal caps (`false` for multi-surface/flyout/sheet/pip/badge).
     - `list_displays()` returns 1 synthetic terminal display derived from current viewport size.
     - Remaining multi-window/flyout/badge methods return `NvModStatus::Unsupported`.
   - Register globally on interactive startup with RAII guard.

**Verification:** Unit tests for every OSC format (including OSC 7501 Base64 + OSC 7577 SHA-256 test vectors matching `charmbracelet/x/ansi`), sanitization, dirty-mask 0-alloc `CountingAlloc` guard, and `TuiAppScene` title + quit dispatch tests.

---

### Slice 4 — TTY Park/Resume (`ExecProcess` Subprocess Handoff) & Unix `SIGTSTP`/`SIGCONT`

**Scope:** Cleanly suspend and restore the terminal for `Ctrl+Z` job control and interactive child processes (`$EDITOR`, pagers, shells) on Unix and Windows.

1. **Non-destructive `TtyDriver::park` / `TtyDriver::unpark`** (`packages/backends/tui/src/terminal/tty/`):
   - Do **not** `.take()` `SAVED_TERMIOS`/`SAVED_MODES` during `park()` (only `Drop` / final teardown consumes them).
   - Set `GUARD_ACTIVE = false` while parked (so a panic while a child owns the TTY never writes teardown escapes over the child) and re-arm `GUARD_ACTIVE = true` in `unpark()`.
   - **`park(alt_screen: bool, decoder: &mut VtInputDecoder)`**:
     - Pop Kitty keyboard if pushed.
     - Emit teardown escapes (disable mouse/focus/paste/2027/2031, clear `OSC 9;4;0`, reset cursor `DECSCUSR 0` + `OSC 112`, show cursor, reset SGR, exit alt screen only if `alt_screen`) — on Windows, *before* restoring `orig_out`.
     - Drain in-flight terminal queries via `drain_queries()`.
     - Restore saved `termios` (Unix) / console modes + clear `pending_high_surrogate`/`pending_bytes`/`pending_off` (Windows).
   - **`unpark(alt_screen: bool, caps: &TerminalCaps)`**:
     - Re-apply raw `termios` (retrying `tcsetattr` on `EINTR` for `fg`/`SIGTTOU`) / re-fetch `GetStdHandle` + `SetConsoleMode(raw_in/raw_out)` on Windows *before* writing escapes.
     - Re-enter active screen mode + mouse/focus/paste/2031 + negotiated `2027` + Kitty keyboard push (if `caps.kitty_keyboard`).
   - **`TuiBackend::invalidate_for_resume()`** (in submodule): sets `CellBuffer` `force_full = true`, resets `AnsiFlusher` cursor & active chrome dirty bits, and invalidates uploaded Kitty raster state so images re-upload cleanly.
2. **Unix `SIGTSTP`/`SIGCONT` & raw-mode `Ctrl+Z` routing** (`tty/unix.rs`, `packages/framework/tui-app/src/dispatch.rs`, `session.rs`):
   - Because `raw.make_raw()` clears `ISIG`, interactive `Ctrl+Z` arrives as `0x1A` / `Key { key: "z", mods: CTRL }`: route `Ctrl+Z` in `dispatch.rs` (alongside `Ctrl+C`) to request suspend (`out.suspend = true`).
   - Also install an async-signal-safe `SIGTSTP` handler (setting `SUSPEND_REQUESTED` + writing to `WAKE_PIPE_TX`) for external `kill -TSTP`.
   - In `session.rs`: on suspend request, call `tty.park(...)`, restore `SIGTSTP` to `SIG_DFL`, `raise(SIGTSTP)`; on return (`SIGCONT`), reinstall `SIGTSTP` handler, call `tty.unpark(...)`, query `window_size()` + emit `CSI 16t`/`14t`, call `backend.invalidate_for_resume()`, force repaint.
3. **Interactive subprocess handoff (`TtyDriver::exec_interactive`)**:
   - `pub fn exec_interactive(&mut self, cmd: &mut Command, alt_screen: bool, caps: &TerminalCaps, decoder: &mut VtInputDecoder, strip_resume_token: bool) -> io::Result<ExitStatus>`.
   - Strip `OSC7577_TOKEN` from child env when `strip_resume_token` is true.
   - **Signal isolation during child wait**:
     - Unix: spawn child with default signal dispositions, then ignore `SIGINT`/`SIGQUIT` in the parent *only while waiting* (never `SIG_IGN` before `fork`/`spawn`), restoring parent handlers before `unpark()`.
     - Windows: unregister `ctrl_handler` in `park()` and install a parent-only no-op `CTRL_C_EVENT`/`CTRL_BREAK_EVENT` handler *after* `spawn()` while waiting (never `SetConsoleCtrlHandler(None, 1)` before `spawn()`).
   - Use an RAII unpark guard so errors/panics always restore the TTY cleanly.

**Verification:** Unix PTY test in `hosts/tui-shell/tests/pty_e2e.rs` verifying `Ctrl+Z` / `SIGTSTP` → cooked mode + teardown escapes → `SIGCONT` → raw mode + full repaint; `exec_interactive` test running `/bin/sh -c 'echo hello; test -z "$OSC7577_TOKEN"'` and verifying `Ctrl+C` in child does not kill parent.

---

### Slice 5 — Inline (Non-Alt-Screen) Rendering Mode, `sixelSpareRow`, Per-Screen Kitty Stack & Scrollback `println`

**Scope:** Render NV surfaces inline in the normal terminal scrollback buffer, switchable with alt-screen, with scrollback printing above the live region.

1. **`ScreenMode` & `ALT_SCREEN_ACTIVE` panic safety** (`packages/backends/tui/src/flush/inline.rs`, `terminal/tty/mod.rs`, `unix.rs`, `windows.rs`):
   - `pub enum ScreenMode { AltScreen, Inline { max_rows: Option<u16> } }`.
   - Track `static ALT_SCREEN_ACTIVE: AtomicBool` so `restore_terminal_global()` (panic/Drop) emits `\x1b[?1049l` **only** when alt screen is actually active.
   - In `ScreenMode::Inline`, disable SGR mouse reporting (`1000/1002/1003/1006`) by default so native terminal scrollback selection/wheel scrolling works and absolute terminal rows never misalign with inline grid row 0.
   - Switching `AltScreen ↔ Inline` at runtime: pop Kitty keyboard stack before switching screen buffers, emit `\x1b[?1049h`/`l`, reset `AnsiFlusher::reset_cursor_state()` (since `1049h/l` runs `DECSC`/`DECRC`), and re-push Kitty keyboard after switching.
2. **Inline layout height via `LaidOutScene::measure_root`**:
   - Use existing memoized `LaidOutScene::measure_root` with `SizeConstraints { min_w: cols_pt, max_w: cols_pt, min_h: 0.0, max_h: f32::INFINITY }` (`ideal = false`), convert `measured.height` to rows (`ceil`, clamped to `1..=min(max_rows.unwrap_or(term_rows), term_rows)`), resize inline grid to `(cols, inline_rows)`, and commit.
3. **Inline cell flusher & resize/grow/exit correctness (`flush/inline.rs`)**:
   - Track `inline_rows_rendered: u16`, `inline_cursor_row: u16`, and `inline_cols: u16` relative to inline row 0.
   - Call `write_move_cursor(..., allow_absolute_row = false)` so Inline Mode never emits `CUP` or `VPA`.
   - Growing `old_rows -> new_rows`: emit `\r\n` (not `CUD`, which never scrolls at viewport bottom) to allocate new rows, without a trailing `\r\n` after `new_rows - 1`.
   - Avoid writing trailing default-bg spaces to `cols - 1` (use `\x1b[K`) so terminal reflow on narrowing is clean; adjust `inline_cursor_row` on `new_cols < old_cols` and clamp to `term_rows` on height shrink.
   - Clean exit & `park()` when cursor is mid-block: move down `inline_rows_rendered.saturating_sub(1).saturating_sub(inline_cursor_row)` rows first, then `\r\n`, so the shell prompt never overwrites lower inline rows.
   - **Direct raster placements (`PixelPresenter`)**: in `raster/mod.rs` (`emit_post_cell_escapes`), support relative positioning from `AnsiFlusher`'s inline origin instead of hardcoded `\x1b[{y+1};{x+1}H` when in Inline Mode.
4. **`sixelSpareRow` protection**:
   - When `ScreenMode::Inline`, `RasterProtocol::Sixel`, and any Sixel placement reaches the last row of an inline view shorter than `term_rows`, emit 1 blank spare row (`\r\n` + `CUU(1)`, updating `inline_rows_rendered`) *before* emitting Sixel bytes so the terminal doesn't scroll.
5. **Scrollback printing above inline view (`write_above_inline`)**:
   - Moves to inline row 0, clears the inline block (`\x1b[J`), writes `lines` terminated by `\r\n`, resets `inline_rows_rendered = 0`, and marks `CellBuffer` `force_full = true` so the inline UI repaints cleanly underneath.
6. **CLI flags in `hosts/tui-shell`**:
   - Add `--inline` and `--max-rows <n>` to `hosts/tui-shell/src/cli.rs`.

**Verification:** `vt100` + `openpty` PTY tests verifying:
- Inline view renders in scrollback without `\x1b[?1049h`, grows/shrinks cleanly, handles mid-block cursor exit without overwriting rows, and never emits `\x1b[?1049l` on Drop.
- `write_above_inline` preserves printed lines in scrollback above the live UI.
- `AltScreen ↔ Inline` transition pops and re-pushes Kitty keyboard protocol around `\x1b[?1049h/l` and resets cursor cache.
- `sixelSpareRow` emits a spare blank row for inline Sixel when `view_rows < term_rows`.

---

### Slice 6 — End-to-End PTY Verification, Live Terminal Dogfooding & Docs

**Scope:** Verify all 5 slices end-to-end on real PTYs and live terminals, update docs and backlog.

1. **Extend existing PTY E2E suite** (`hosts/tui-shell/tests/pty_e2e.rs` using `libc::openpty` + `vt100 = "0.18"`):
   - Cover inline mode, scrollback printing, `Ctrl+Z` / `SIGTSTP` / `SIGCONT`, `exec_interactive`, resize `CSI 16t` re-probe, shutdown query drain, and `OSC 0 / 9;4 / 7501 / 7577`.
2. **Live terminal dogfooding**:
   - Run `nativeview-tui-shell --demo` and `--demo --inline` in a real local terminal/PTY, verify zero leaked escape sequences on exit, verify resize and `Ctrl+Z`/`fg`, and verify `--screenshot` parity.
3. **Docs & roadmap updates**:
   - Document inline mode, terminal chrome, and suspend/exec support in TUI user docs (`docs/content/`).
   - Update `docs/CHANGELOG.md` and `docs/BACKLOG.md` (including a separate cross-platform follow-up for `AppScene::set_app_progress` across Apple/Win32/Linux/Terminal).
