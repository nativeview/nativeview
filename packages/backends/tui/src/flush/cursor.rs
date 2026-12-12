//! Hardware cursor types (`CursorShape`, `HardwareCursor`), `DECSCUSR` / `OSC 12` emitters, and
//! zero-allocation shortest-byte ANSI cursor movement (`write_move_cursor`).

use nativeview_abi::ColorRgba;

use crate::cell::{CellFlags, GlyphRef};
use crate::color::{ColorDepth, TermColor};

use super::EL_MIN_DIRTY_CELLS;

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

/// Detects Background Color Erase (`bce`) support from standard terminal environment variables.
///
/// Returns `false` for `TERM=screen*`, `dumb`, `unknown`, legacy `vt100`/`vt102`/`vt220`/`ansi`,
/// or an unconfirmed empty/missing terminal environment so non-default background `EL` is disabled.
pub fn detect_bce_from_env() -> bool {
    detect_bce_with(|k| std::env::var(k).ok())
}

/// Pure `bce` detection helper parameterized by an environment lookup function (for unit tests).
pub fn detect_bce_with<F>(mut get: F) -> bool
where
    F: FnMut(&str) -> Option<String>,
{
    if let Some(term) = get("TERM").filter(|t| !t.is_empty()) {
        if term.eq_ignore_ascii_case("dumb")
            || term.eq_ignore_ascii_case("unknown")
            || term.eq_ignore_ascii_case("vt100")
            || term.eq_ignore_ascii_case("vt102")
            || term.eq_ignore_ascii_case("vt220")
            || term.eq_ignore_ascii_case("ansi")
            || starts_with_ascii_ci(&term, "screen")
        {
            return false;
        }
        return true;
    }
    get("WT_SESSION").is_some_and(|v| !v.is_empty())
        || get("COLORTERM").is_some_and(|v| !v.is_empty())
}

#[inline]
fn starts_with_ascii_ci(haystack: &str, prefix: &str) -> bool {
    let h = haystack.as_bytes();
    let p = prefix.as_bytes();
    h.len() >= p.len() && h[..p.len()].eq_ignore_ascii_case(p)
}

#[inline]
fn is_el_blank_cell(cell: &crate::cell::Cell) -> bool {
    cell.glyph == GlyphRef::BLANK
        && !cell.is_continuation()
        && !cell.flags.contains(CellFlags::SKIP)
        && cell.raster_id == 0
        && cell.attrs.is_empty()
        && cell.uri_id == 0
}

/// Computes the start column and shared downgraded background color of the uniform blank suffix
/// (`el_start_x..width`) on row `y` eligible for `EL` (`\x1b[K`).
///
/// Scans backwards from `width - 1` down to `0` so bordered, scrollbar, or right-aligned rows
/// reject in O(1) on the rightmost cell.
pub(super) fn row_el_suffix(
    curr_cells: &[crate::cell::Cell],
    width: u16,
    y: u16,
    depth: ColorDepth,
    bce_supported: bool,
    inline_mode: bool,
) -> Option<(u16, TermColor)> {
    let w = usize::from(width);
    if w == 0 {
        return None;
    }
    let row_start = usize::from(y).checked_mul(w)?;
    let row = curr_cells.get(row_start..row_start + w)?;
    let last = &row[w - 1];
    if !is_el_blank_cell(last) {
        return None;
    }
    let target_bg = last.bg.downgrade(depth);
    if target_bg != TermColor::Reset && !bce_supported {
        return None;
    }
    let min_len = if inline_mode && target_bg == TermColor::Reset {
        1
    } else {
        EL_MIN_DIRTY_CELLS
    };
    if w < min_len {
        return None;
    }
    let mut start = w - 1;
    while start > 0 {
        let cell = &row[start - 1];
        if !is_el_blank_cell(cell) || cell.bg.downgrade(depth) != target_bg {
            break;
        }
        start -= 1;
    }
    if w - start < min_len {
        return None;
    }
    Some((start as u16, target_bg))
}

/// Counts (without allocating or mutating `diff`) whether at least `needed` additional dirty cells
/// remain on row `y`.
#[inline]
pub(super) fn has_enough_dirty_on_row(
    diff: &core::iter::Peekable<crate::cell::CellDiffIter<'_>>,
    y: u16,
    needed: usize,
) -> bool {
    let mut probe = diff.clone();
    let mut count = 0usize;
    for next_u in probe.by_ref() {
        if next_u.y != y {
            break;
        }
        count += 1;
        if count >= needed {
            return true;
        }
    }
    false
}

/// Terminal hardware cursor shape (`DECSCUSR` / `CSI Ps SP q`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CursorShape {
    /// Terminal default cursor shape (`0`).
    #[default]
    Default = 0,
    /// Block cursor (`2` steady, `1` blinking).
    Block = 2,
    /// Underline cursor (`4` steady, `3` blinking).
    Underline = 4,
    /// Vertical bar cursor (`6` steady, `5` blinking).
    Bar = 6,
}

impl CursorShape {
    /// Returns the `DECSCUSR` numeric parameter for this shape and blink preference.
    ///
    /// [`CursorShape::Default`] always maps to `0`; steady `Block`/`Underline`/`Bar` map to
    /// `2`/`4`/`6` and blinking variants map to `1`/`3`/`5`.
    #[inline]
    pub const fn decscusr_code(self, blink: bool) -> u8 {
        match (self, blink) {
            (Self::Default, _) => 0,
            (Self::Block, false) => 2,
            (Self::Block, true) => 1,
            (Self::Underline, false) => 4,
            (Self::Underline, true) => 3,
            (Self::Bar, false) => 6,
            (Self::Bar, true) => 5,
        }
    }
}

/// Desired hardware cursor state at the end of a flushed frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HardwareCursor {
    /// 0-indexed column.
    pub col: u16,
    /// 0-indexed row.
    pub row: u16,
    /// Whether the hardware cursor should be visible.
    pub visible: bool,
    /// Cursor shape (`DECSCUSR`).
    pub shape: CursorShape,
    /// Whether the cursor blinks (`DECSCUSR` `1`/`3`/`5` vs steady `2`/`4`/`6`).
    pub blink: bool,
    /// Optional cursor color emitted via `OSC 12;#rrggbb\x1b\\` (`None` resets via `OSC 112\x1b\\`).
    pub color: Option<ColorRgba>,
}

#[inline]
pub(super) fn push_u16_ascii(out: &mut Vec<u8>, mut n: u16) {
    let mut tmp = [0u8; 5];
    let mut len = 0usize;
    loop {
        tmp[len] = b'0' + (n % 10) as u8;
        len += 1;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    while len > 0 {
        len -= 1;
        out.push(tmp[len]);
    }
}

#[inline]
pub(super) fn push_u8_ascii(out: &mut Vec<u8>, n: u8) {
    push_u16_ascii(out, u16::from(n));
}

#[inline]
const fn ascii_digits(n: u16) -> usize {
    if n < 10 {
        1
    } else if n < 100 {
        2
    } else if n < 1000 {
        3
    } else if n < 10_000 {
        4
    } else {
        5
    }
}

#[inline]
const fn csi_param_len(n: u16) -> usize {
    if n <= 1 {
        3 // `\x1b[X`
    } else {
        3 + ascii_digits(n) // `\x1b[nX`
    }
}

#[inline]
const fn cup_len(row: u16, col: u16) -> usize {
    let row1 = row.saturating_add(1);
    let col1 = col.saturating_add(1);
    if row1 == 1 && col1 == 1 {
        3 // `\x1b[H`
    } else if col1 == 1 {
        3 + ascii_digits(row1) // `\x1b[{row1}H`
    } else {
        4 + ascii_digits(row1) + ascii_digits(col1) // `\x1b[{row1};{col1}H`
    }
}

#[inline]
pub(crate) fn write_cup(out: &mut Vec<u8>, row: u16, col: u16) {
    let row1 = row.saturating_add(1);
    let col1 = col.saturating_add(1);
    out.extend_from_slice(b"\x1b[");
    if row1 == 1 && col1 == 1 {
        out.push(b'H');
    } else if col1 == 1 {
        push_u16_ascii(out, row1);
        out.push(b'H');
    } else {
        push_u16_ascii(out, row1);
        out.push(b';');
        push_u16_ascii(out, col1);
        out.push(b'H');
    }
}

#[inline]
fn write_csi_n(out: &mut Vec<u8>, n: u16, final_byte: u8) {
    out.extend_from_slice(b"\x1b[");
    if n > 1 {
        push_u16_ascii(out, n);
    }
    out.push(final_byte);
}

#[inline]
fn write_cha(out: &mut Vec<u8>, col: u16) {
    write_csi_n(out, col.saturating_add(1), b'G');
}

#[inline]
fn write_vpa(out: &mut Vec<u8>, row: u16) {
    write_csi_n(out, row.saturating_add(1), b'd');
}

#[inline]
fn write_cuf(out: &mut Vec<u8>, dx: u16) {
    write_csi_n(out, dx, b'C');
}

#[inline]
fn write_cub(out: &mut Vec<u8>, dx: u16) {
    write_csi_n(out, dx, b'D');
}

#[inline]
pub(super) fn write_cuu(out: &mut Vec<u8>, dy: u16) {
    write_csi_n(out, dy, b'A');
}

#[inline]
pub(super) fn write_cud(out: &mut Vec<u8>, dy: u16) {
    write_csi_n(out, dy, b'B');
}

#[inline]
pub(super) fn write_decscusr(out: &mut Vec<u8>, code: u8) {
    out.extend_from_slice(b"\x1b[");
    push_u8_ascii(out, code);
    out.extend_from_slice(b" q");
}

#[inline]
pub(super) fn write_osc12(out: &mut Vec<u8>, color: Option<(u8, u8, u8)>) {
    match color {
        Some((r, g, b)) => {
            let buf = [
                0x1b,
                b']',
                b'1',
                b'2',
                b';',
                b'#',
                HEX_LOWER[(r >> 4) as usize],
                HEX_LOWER[(r & 0x0f) as usize],
                HEX_LOWER[(g >> 4) as usize],
                HEX_LOWER[(g & 0x0f) as usize],
                HEX_LOWER[(b >> 4) as usize],
                HEX_LOWER[(b & 0x0f) as usize],
                0x1b,
                b'\\',
            ];
            out.extend_from_slice(&buf);
        }
        None => {
            out.extend_from_slice(b"\x1b]112\x1b\\");
        }
    }
}

#[derive(Clone, Copy)]
enum HorizMove {
    None,
    Cr,
    Bs(u8),
    Cub(u16),
    Cuf(u16),
    Cha(u16),
}

impl HorizMove {
    #[inline]
    const fn choose(cx: u16, dst_x: u16) -> (Self, usize) {
        if cx == dst_x {
            return (Self::None, 0);
        }
        if dst_x == 0 {
            return (Self::Cr, 1);
        }
        if dst_x > cx {
            let dx = dst_x - cx;
            // `dx = dst_x - cx <= dst_x < dst_x + 1`, so `CUF` is never longer than `CHA`.
            return (Self::Cuf(dx), csi_param_len(dx));
        }
        let dx = cx - dst_x;
        let cha_len = csi_param_len(dst_x.saturating_add(1));
        if dx <= 3 {
            let bs_len = dx as usize;
            if bs_len <= cha_len {
                return (Self::Bs(dx as u8), bs_len);
            }
            return (Self::Cha(dst_x), cha_len);
        }
        let cub_len = csi_param_len(dx);
        if cub_len <= cha_len {
            (Self::Cub(dx), cub_len)
        } else {
            (Self::Cha(dst_x), cha_len)
        }
    }

    #[inline]
    fn write(self, out: &mut Vec<u8>) {
        match self {
            Self::None => {}
            Self::Cr => out.push(b'\r'),
            Self::Bs(n) => {
                for _ in 0..n {
                    out.push(0x08);
                }
            }
            Self::Cub(dx) => write_cub(out, dx),
            Self::Cuf(dx) => write_cuf(out, dx),
            Self::Cha(col) => write_cha(out, col),
        }
    }
}

#[derive(Clone, Copy)]
enum VertMove {
    None,
    Cuu(u16),
    Cud(u16),
    Vpa(u16),
}

impl VertMove {
    #[inline]
    const fn choose(cy: u16, dst_y: u16, allow_absolute_row: bool) -> (Self, usize) {
        if cy == dst_y {
            return (Self::None, 0);
        }
        let (rel_mv, rel_len) = if dst_y > cy {
            let dy = dst_y - cy;
            (Self::Cud(dy), csi_param_len(dy))
        } else {
            let dy = cy - dst_y;
            (Self::Cuu(dy), csi_param_len(dy))
        };
        if allow_absolute_row {
            let vpa_len = csi_param_len(dst_y.saturating_add(1));
            if vpa_len < rel_len {
                return (Self::Vpa(dst_y), vpa_len);
            }
        }
        (rel_mv, rel_len)
    }

    #[inline]
    fn write(self, out: &mut Vec<u8>) {
        match self {
            Self::None => {}
            Self::Cuu(dy) => write_cuu(out, dy),
            Self::Cud(dy) => write_cud(out, dy),
            Self::Vpa(row) => write_vpa(out, row),
        }
    }
}

/// Emits the shortest valid ANSI cursor-movement sequence from `(cur_x, cur_y)` to `(dst_x, dst_y)`
/// with zero heap allocations.
///
/// Safety guarantees:
/// - **Pending-wrap (`xenl`) safety**: whenever `cur_x >= width`, never emits `\b`, `CUB`, `CUF`,
///   `CUD`, `VPA`, or bare `\n`; emits only `\r`, `\r\n`, `CHA`, or (when `allow_absolute_row`)
///   `CUP` (with `\r` + relative moves only when `!allow_absolute_row`).
/// - **Windows newline safety**: never emits bare `\n` when `dst_x > 0`; emits `\r\n` only when
///   `dst_x == 0` and `dst_y == cur_y + 1` (or `\r\n` + `CUF` when `cur_x < width`).
/// - **Inline mode safety**: when `allow_absolute_row == false`, never emits `CUP` (`H`) or
///   `VPA` (`d`).
pub(crate) fn write_move_cursor(
    out: &mut Vec<u8>,
    cur_x: Option<u16>,
    cur_y: Option<u16>,
    dst_x: u16,
    dst_y: u16,
    width: u16,
    allow_absolute_row: bool,
) {
    let (Some(cx), Some(cy)) = (cur_x, cur_y) else {
        if allow_absolute_row {
            write_cup(out, dst_y, dst_x);
            return;
        }
        if let Some(cy) = cur_y
            && cy != dst_y
        {
            if dst_x == 0 && dst_y == cy.saturating_add(1) {
                out.extend_from_slice(b"\r\n");
                return;
            }
            out.push(b'\r');
            let (vm, _) = VertMove::choose(cy, dst_y, false);
            vm.write(out);
            if dst_x > 0 {
                write_cuf(out, dst_x);
            }
            return;
        }
        if dst_x == 0 {
            out.push(b'\r');
        } else {
            write_cha(out, dst_x);
        }
        return;
    };

    // Pending-wrap (`xenl`) state after writing the rightmost column.
    if cx >= width {
        if dst_y == cy {
            if dst_x == 0 {
                out.push(b'\r');
            } else {
                write_cha(out, dst_x);
            }
            return;
        }
        if dst_x == 0 && dst_y == cy.saturating_add(1) {
            out.extend_from_slice(b"\r\n");
            return;
        }
        if allow_absolute_row {
            write_cup(out, dst_y, dst_x);
        } else {
            // Inline fallback without absolute row moves: `\r` cancels pending wrap first.
            out.push(b'\r');
            let (vm, _) = VertMove::choose(cy, dst_y, false);
            vm.write(out);
            if dst_x > 0 {
                write_cuf(out, dst_x);
            }
        }
        return;
    }

    if cx == dst_x && cy == dst_y {
        return;
    }

    // Same row (`cx < width`).
    if cy == dst_y {
        let (hm, _) = HorizMove::choose(cx, dst_x);
        hm.write(out);
        return;
    }

    // Next row, column 0: `\r\n` (2 bytes) is always optimal and Windows-safe.
    if dst_x == 0 && dst_y == cy.saturating_add(1) {
        out.extend_from_slice(b"\r\n");
        return;
    }

    // Same column, different row.
    if cx == dst_x {
        let (vm, _) = VertMove::choose(cy, dst_y, allow_absolute_row);
        vm.write(out);
        return;
    }

    // Different row AND different column: pick the shortest valid sequence.
    let cup_cost = if allow_absolute_row {
        cup_len(dst_y, dst_x)
    } else {
        usize::MAX
    };
    let (vm, vm_cost) = VertMove::choose(cy, dst_y, allow_absolute_row);
    let (hm, hm_cost) = HorizMove::choose(cx, dst_x);
    let vh_cost = vm_cost.saturating_add(hm_cost);

    let crlf_cuf_cost = if dst_y == cy.saturating_add(1) && dst_x > 0 {
        2 + csi_param_len(dst_x)
    } else {
        usize::MAX
    };

    if cup_cost <= vh_cost && cup_cost <= crlf_cuf_cost {
        write_cup(out, dst_y, dst_x);
    } else if crlf_cuf_cost <= vh_cost {
        out.extend_from_slice(b"\r\n");
        write_cuf(out, dst_x);
    } else {
        vm.write(out);
        hm.write(out);
    }
}
