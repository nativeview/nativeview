# TUI Terminal Core Research

Date: 2026-12-11. Verified against crates.io and upstream GitHub source.

> **Plan overrides:** [Design Decisions #3, #4, and #6](../README.md#3-decisions) reject `termina` (open APC/deadlock/Windows Ctrl+Shift bugs), reject `ratatui-core` (11 deps, no hyperlink id, `CompactString` heap spill > 24 B), and drop `termprofile` in favor of `vtparse 0.7` + own tty/input decoder, own fixed-size `Copy` cell grid with grapheme arena, and own color-depth quantizer.

---

## 1. Cell Buffer & Diffing (`ratatui` 0.30 split)

### `ratatui-core`
- **What:** Core rendering types (`Buffer`, `Cell`, `CellDiffOption`, `BufferDiff`, `Backend`, `Style`, `Color`, `Modifier`, `Rect`, `Position`, `Size`, `Line`/`Span`) split out of `ratatui` in 0.30 (`#![no_std]`, `std` optional).
- **Version / License / MSRV:** `0.1.2` (2026-06-19; paired with `ratatui 0.30.2`); MIT; MSRV 1.88.0; 11 required deps (`bitflags`, `compact_str`, `hashbrown`, `itertools`, `kasuari`, `lru`, `strum`, `thiserror`, `unicode-segmentation`, `unicode-truncate`, `unicode-width`).
- **Source-verified findings:**
  - `Cell` stores `symbol: Option<CompactString>` (`cell.rs:46`, 24 B inline; spills to heap for grapheme clusters > 24 B) and `CellDiffOption::{None, Skip, AlwaysUpdate, ForcedWidth(NonZeroU16)}` (`cell.rs:12-32`) for external graphics and OSC 8 interop.
  - `Buffer::diff` allocates (`Vec`), while `Buffer::diff_iter` (`buffer.rs:506`, `diff.rs:12`) is a zero-alloc lazy iterator. `Buffer::reset` resets in place with zero allocations.
  - `Buffer::set_stringn` (`buffer.rs:336-370`) segments via `UnicodeSegmentation::graphemes(s, true)`, filters control chars, and applies a `+1` fix for halfwidth katakana `U+FF9E`/`U+FF9F`. `BufferDiff` (`diff.rs:28-115`) tracks `TrailingState` for wide-to-narrow overwrites and VS16 emoji trailing columns.
- **Limitations:** Pulls unused `kasuari` (Cassowary solver), `lru`, and `strum`; `Cell` has no `hyperlink_id` field; `CompactString` spills > 24 B graphemes to the heap.

### `ratatui-crossterm` & `ratatui-widgets`
- **`ratatui-crossterm 0.1.2`:** `CrosstermBackend::draw` does not wrap frames in mode 2026 synchronized output, assumes width-1 cursor advance after double-width cells, and ties output to `crossterm`.
- **`ratatui-widgets 0.3.2`:** Not needed; `native-view-engine` renders via per-module `TuiTableSystem` leaves and Taffy layout.

---

## 2. Terminal I/O & Event Backends

| Feature | `termina 0.4.0` | `crossterm 0.29.0` | `termwiz 0.23.3` | `termion 4.0.6` |
| :--- | :--- | :--- | :--- | :--- |
| **Release date** | 2026-08-31 | 2025-04-05 | 2025-03-20 | 2025-11-21 |
| **License / MSRV** | MIT OR MPL-2.0 / 1.71 | MIT / 1.63 | MIT / none | MIT / none |
| **Direct deps** | 6 (`rustix`, `windows-sys`) | 15 (`mio`, `winapi 0.3`) | 38 (`pest`, `fancy-regex`, `terminfo`) | 3 (`libc`, `numtoa`) |
| **Windows / ConPTY** | ConPTY VT (`windows-sys`) | Legacy `winapi 0.3` | ConPTY + `winapi 0.3` | None |
| **Kitty keyboard** | Push/Pop/Query + Release | Push/Pop/Query + Release | Parse only | No |
| **SGR mouse 1006 / 1016** | Modes 1006 & 1016 | 1006 (parses 1016, no enable) | 1006 & 1016 | 1006 only |
| **Focus (1004) & Paste (2004)** | Yes | Yes | Yes | No |
| **Sync output (2026)** | Mode 2026 + DECRPM | BSU/ESU only | Not exposed | No |
| **Protocol responses** | `Event::{Csi, Osc, Dcs}` | Hidden | Full parser | No |
| **OSC 52 / OSC 10-11 / 2031** | Built-in | Write-only OSC 52 | OSC 52, 8, 10/11 | No |
| **Pixel window size** | `TIOCGWINSZ` + `CSI 16t` fmt | Unix only | `ScreenSize` | Unix only |

### Source-verified notes
- **`termina 0.4.0`:** Compact (6 deps) and exposes `Event::{Csi, Osc, Dcs}`, but `src/parse.rs` discards DA1 params (`DeviceAttributes(())`), does not parse `CSI 6;h;w t` inbound, only parses DECRPM for modes 2026/2027, lacks OSC 8, and carries open upstream bugs (`helix-editor/termina` #35 APC parsed as key events, #32 deadlock on DA2/XTVERSION, #18 Windows Ctrl+Shift).
- **`crossterm 0.29.0`:** Hides CSI/OSC/DCS protocol responses (blocking DA1/Sixel, XTVERSION, CSI 16t, OSC 10/11, DECRQM probes), uses legacy `winapi 0.3`, and leaves `window_size()` unimplemented on Windows.
- **`termwiz 0.23.3`:** 38 direct deps (including `pest`, `fancy-regex`, `terminfo`/WTFPL, `winapi 0.3`), no async event stream, weak Kitty keyboard enable/query API.
- **`termion 4.0.6`:** Unix-only; lacks Kitty keyboard, mode 2026, focus, paste, and async.

---

## 3. Capability Detection & Terminal Queries

- **`termprofile 0.2.5`:** Detects `TrueColor` / `Ansi256` / `Ansi16` / `NoColor` / `NoTty`, optional DECRQSS via `termina`, and perceptual RGB->256/16 conversion via `palette` + `lru`.
- **`supports-color 3.0.2` / `anstyle-query 1.1.6`:** Pure env-var heuristics (`NO_COLOR`, `COLORTERM`, `TERM`, `WT_SESSION`) with zero I/O.
- **`terminal-colorsaurus 1.0.3`:** OSC 10/11 dark/light detection, but opens its own tty/ConIN handle and raw-mode dance (redundant once the main decoder parses OSC 10/11 and Mode 2031).
- **`termini 1.0.0` vs `terminfo 0.9.0`:** `termini` is MIT (1 dep) while `terminfo` is WTFPL; in-band queries are preferred over stale `$TERM`/terminfo databases.
- **One-RTT startup probe pattern:** In raw mode, pipeline all queries in one write terminated by a **DA1 sentinel (`\x1b[c`)**: `DECRQM 2026`, `DECRQM 2027`, `DECRQM 2031`, Kitty keyboard query (`\x1b[?u`), Kitty graphics query (`\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\`), `XTVERSION (\x1b[>0q)`, `CSI 16t`, `OSC 11;?`, then `DA1 (\x1b[c)`. Because VT terminals reply in FIFO order and answer DA1, reading until DA1 (with a ~100–200 ms safety timeout) completes probing in one RTT without hanging on unsupported queries.
- **Cell pixel size priority:** (1) `CSI 16t` -> `CSI 6;height;width t` (note: some macOS terminals report logical points on Retina); (2) `TIOCGWINSZ` `ws_xpixel / cols`, `ws_ypixel / rows` (validate aspect ratio — PTYs often return `0×0` and Windows Terminal can report fake `640×480`); (3) `CSI 14t` window pixels / grid; (4) fallback `8×16`.

---

## 4. Unicode Width, Segmentation & Mode 2027

- **`unicode-width 0.2.3`** (MIT/Apache-2.0, MSRV 1.66, `#![no_std]`, 0 deps): Standard UAX #11 width table. Known terminal edge cases: halfwidth katakana marks `U+FF9E`/`U+FF9F` and VS16/ZWJ emoji clusters.
- **`unicode-segmentation 1.14.0`** (MIT/Apache-2.0, MSRV 1.85, 0 deps): Zero-alloc streaming UAX #29 grapheme cluster iterator.
- **`unicode-display-width 0.3.0`:** Unmaintained since Nov 2023 (stuck on Unicode 15.1).
- **`finl_unicode 1.5.1`:** General categories and grapheme iteration only — not a display-width crate.
- **Mode 2027 (Grapheme Clustering):** Query `DECRQM (CSI ? 2027 $ p)` and enable `CSI ? 2027 h` when supported (Kitty, Ghostty, Foot, WezTerm, Contour). Route width calculation through one internal helper parameterized on whether Mode 2027 was negotiated.

---

## 5. OSC 52 Clipboard & OSC 8 Hyperlinks

- **OSC 52 (Clipboard):** Emit/parse directly (`\x1b]52;c;<base64>\x1b\\`, wrapped in tmux/screen DCS passthrough `\x1bPtmux;...\x1b\\` when `$TMUX` is set) using workspace `base64`. `copypasta-ext`, `clipboard-anywhere`, and `term-clipboard` are stale or alpha.
- **OSC 8 (Hyperlinks):** Track as a per-cell `uri_id` attribute and emit `\x1b]8;id=<n>;<uri>\x1b\\` / `\x1b]8;;\x1b\\` on transitions in the ANSI flusher (~15 LOC, 0-alloc). No external crate needed.
