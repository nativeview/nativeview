# TUI Render Target — Verification & Testing Research

Date: 2026-12-11. Target: `packages/backends/tui` (`native-view-engine`).

> **Plan alignment:** [Design Decision #3](../README.md#3-decisions) promotes `vtparse 0.7` to a shared runtime + test dependency so runtime input decoding and test escape-stream assertions share one parser; `vt100` and `portable-pty` remain dev-dependencies only ([M6](../README.md#4-milestones)).

---

## 1. Crate & Tool Evaluations

### A. Headless Terminal Emulators & Escape Parsers

- **`vt100 0.18.1`** (2026-10-19, MIT, MSRV 1.85, 3 required deps: `itoa`, `unicode-width`, `vte`): Stateful VT100/xterm emulator with 32-byte fixed `Cell` (zero per-cell heap allocs), wide-char continuation flags, RGB/256/named colors, SGR attrs, cursor position/visibility, alt screen, scrollback, mouse modes, `contents()`, `contents_diff()`, and `Callbacks` (`copy_to_clipboard`/`paste_from_clipboard` for OSC 52, `set_window_title`, `unhandled_osc` for OSC 8/11, `unhandled_csi`). Built on `vte 0.15`, which silently drops APC payloads (`State::SosPmApcString`), so pair with `vtparse` for Kitty graphics assertions.
- **`vt100-ctt 0.17.1`:** Community fork now behind upstream `vt100 0.18.1`. Reject.
- **`avt 0.21.0`** (Apache-2.0, 1 dep `unicode-width`): Active and lean, but lacks `vt100::Callbacks` (no OSC 52 / unhandled OSC / mouse-mode hooks) and does not decode APC/Kitty or Sixel. Fallback only.
- **`alacritty_terminal 0.26.0`:** 17 normal deps, still built on `vte 0.15` (drops APC/Sixel), heavy compile cost for dev-deps. Reject.
- **`wezterm-term` & `termwiz 0.23.3`:** `wezterm-term` is git-only (not on crates.io); `termwiz` pulls 38 deps. Reject.
- **`vtparse 0.7.0`** (MIT, 1 dep `utf8parse`, `no_std` capable): Paul Williams VT state machine exposing `apc_dispatch` (Kitty graphics `\x1b_G...\x1b\\`), `dcs_hook`/`dcs_put`/`dcs_unhook` (Sixel `\x1bPq...\x1b\\`), `osc_dispatch` (OSC 8/11/52/1337), `csi_dispatch` (SGR, cursor, `?2026h`/`l`), `esc_dispatch`, and `print`. Best fit for escape-stream assertions (and shared with runtime input decoding).
- **`vte 0.15.0`:** Verified in `alacritty/vte/src/lib.rs` (lines 193, 370, 388, 773): `State::SosPmApcString` swallows bytes with no APC callback, making it blind to Kitty graphics. Reject for escape assertions.

### B. PTY Crates

- **`portable-pty 0.9.0`** (MIT, Unix `openpty` + Windows ConPTY): Single cross-platform PTY API returning raw `Read`/`Write` streams that feed `vt100::Parser` + `vtparse::VTParser`. Best fit for Layer 3 E2E tests (see Section 3 for ConPTY safeguards).
- **`pty-process 0.5.4`:** Lean (`rustix` only), but Unix-only (no Windows ConPTY). Reject as cross-platform harness.
- **`expectrl 0.9.0`:** Regex-on-raw-stream design fits interactive CLI prompts rather than full-screen cell assertions; stale `nix 0.26` and Windows ConPTY stdout-redirection issues. Reject.
- **`rexpect 0.7.2`:** Unix-only, regex-based. Reject.

### C. Framework & Snapshot Helpers

- **`ratatui-core::TestBackend`:** Do not depend on `ratatui-core`; build our own zero-alloc `TuiTestSink` borrowing its assertion patterns (in-memory grid/style/cursor assertions, wide-char diff invariants, compact grid + style-run debug dump).
- **`insta 1.49.0`:** Reject (16 deps, second snapshot workflow). `packages/tools/test-support/src/golden.rs` already provides `nativeview_test_support::golden::assert_text_golden(path, actual)` with automatic 16 KiB size enforcement (`[INV:golden-artifacts-out-of-tree]`) and `NV_UPDATE_GOLDENS=1` blessing (refused under `CI=1`).

### D. Visual Recording & Live Terminal Capture

| Tool | License | Graphics (Kitty/Sixel/iTerm2) | Best Use |
| :--- | :--- | :--- | :--- |
| **kitty (`kitten @`)** | GPL-3.0 | Reference Kitty graphics | Primary live dogfooding (`--listen-on unix:<sock>`, `send-text`, `get-text --ansi`, OS window capture) |
| **WezTerm (`wezterm cli`)** | MIT | Kitty, Sixel, iTerm2 | Cross-platform (incl. Windows) live dogfooding for Sixel/iTerm2/Kitty |
| **Ghostty** | MIT | Kitty (`U=1` placeholders) | macOS visual verification (`screencapture -l <wid> -o`) |
| **VHS** (`v2.0.0`) | MIT | No (xterm.js: half-block/braille only) | Scripted text/half-block demo recordings |
| **asciinema + agg** | GPL-3.0 | No (text/block chars only) | `.cast` recordings (dev CLI only) |
| **freeze / termshot** | MIT | No | Static CLI snippets only — unsuitable for interactive alt-screen TUIs |

**Live pixel screenshot procedure (for Kitty/Sixel/iTerm2/shader/video/font verification):**
- **macOS:** Launch `kitty --listen-on unix:$PI_SCRATCH/kitty.sock` (or WezTerm/Ghostty), drive via `kitten @ send-text` / `wezterm cli send-text`, capture via `screencapture -l <window_id> -o "$PI_SCRATCH/shot.png"`, inspect visually, never commit.
- **Linux headless:** Run `kitty` / `wezterm` / `xterm -ti vt340` under `Xvfb` or headless Wayland (`cage`/`weston`), drive via CLI, capture with `import -window <id>` or `grim`.

---

## 2. Layered Test Strategy

| Layer | Target & Speed | Tooling | Verifies | Artifacts |
| :--- | :--- | :--- | :--- | :--- |
| **L1: Cell-buffer goldens & 0-alloc** | In-process `StoreBackend` + `CellGrid` (`< 1 ms`) | Own `TuiTestSink` + `assert_text_golden` + `CountingAlloc` | Layout, text wrapping, wide chars, borders, interaction states, sub-cell RGBA blitters, `BufferDiff` minimality, 0 per-frame allocs | `<crate>/tests/golden/*.txt` (`<= 16 KiB`, `NV_UPDATE_GOLDENS=1`) |
| **L2: Escape-stream protocol** | In-process ANSI encoder -> `Vec<u8>` (`< 1 ms`) | `vtparse 0.7` (`VTActor`) + `vt100 0.18` round-trip | `?2026h`/`l` sync framing, cursor moves, SGR diffing, Kitty APC chunks, Sixel DCS, iTerm2 OSC 1337, OSC 52/8/11; `CellGrid -> bytes -> vt100 == CellGrid` | None (in-memory assertions) |
| **L3: PTY end-to-end** | Spawn `tui-shell` in PTY (`50–300 ms`) | `portable-pty 0.9` + `vt100 0.18` + `vtparse 0.7` | Raw mode enter/leave, alt-screen restore on exit/panic, key/mouse/paste decoding, `SIGWINCH`/ConPTY resize relayout, OSC 11 probe | None (or `<= 16 KiB` screen golden) |
| **L4: Live terminal dogfooding** | Real terminals (macOS/Linux/Windows) | `kitty`, `wezterm`, `Ghostty` + OS window capture | Kitty/Sixel/iTerm2 pixel fidelity, wgpu shaders/video/camera, OSC 8 links, OSC 52 clipboard, CJK/emoji alignment, zero flicker | Ephemeral PNGs in `$PI_SCRATCH` (never committed) |

---

## 3. Windows ConPTY Testing Safeguards

When running Layer 3 PTY tests on Windows (`windows-latest` CI / Windows dev hosts) via `portable-pty 0.9`:

1. **Real ConPTY only:** Never fall back to piped stdout — ConPTY VT translation and startup cursor queries behave differently.
2. **Answer `ESC[6n]` (DSR):** ConPTY emits `ESC[6n]` on startup and after every resize and can drop keystrokes before the reply; have the test reader loop reply `\x1b[1;1R` (or current `vt100` cursor pos) whenever `ESC[6n]` arrives.
3. **Resize ordering & deduplication:** Resize `vt100::Parser` **before** calling `master.resize(...)` to avoid lost/doubled lines, and skip no-op same-size resizes (ConPTY triggers a full repaint even when size is unchanged).
4. **Post-resize sentinel:** ConPTY repaints the old screen before the app redraws; wait (with timeout) for layout/text unique to the new dimensions.
5. **Clean teardown:** Close child stdin and drain the reader thread (or terminate child first) before dropping the ConPTY master handle so `ClosePseudoConsole` never deadlocks.
