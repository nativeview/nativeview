//! Bounded, panic-free SVG path `d="..."` parser and elliptical arc-to-cubic converter shared by
//! `nativeview-svg`, `nativeview-tables` (`BoxShape::from_svg_path`), and `nativeview-style-syntax`.
//!
//! Supports every SVG 1.1 / 2 path command (`M/m`, `L/l`, `H/h`, `V/v`, `Q/q`, `T/t`, `C/c`,
//! `S/s`, `A/a`, `Z/z`), implicit repeated commands, compact signs/decimals/arc flags, and
//! scientific notation, with zero heap allocation in the core streaming parser.

use core::f64::consts::{FRAC_PI_2, TAU};

use crate::num::parse_f32;

/// Maximum accepted SVG `d="..."` byte length (bounds adversarial inputs).
pub const MAX_SVG_PATH_INPUT_BYTES: usize = 256 * 1024;

/// Maximum emitted command count per parsed path string.
pub const MAX_SVG_PATH_COMMANDS: usize = 16_384;

/// Maximum finite coordinate magnitude accepted from untrusted SVG path data.
pub const MAX_SVG_COORD_ABS: f32 = 1.0e7;

/// One absolute vector path command emitted by [`parse_svg_path_into`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SvgPathCmd {
    /// Start a new subpath at `(x, y)`.
    MoveTo(f32, f32),
    /// Straight line segment to `(x, y)`.
    LineTo(f32, f32),
    /// Quadratic Bézier curve with control point `(cx, cy)` and endpoint `(x, y)`.
    QuadTo(f32, f32, f32, f32),
    /// Cubic Bézier curve with control points `(c1x, c1y)`, `(c2x, c2y)` and endpoint `(x, y)`.
    CubicTo(f32, f32, f32, f32, f32, f32),
    /// Close the current subpath back to its initial point.
    Close,
}

/// Returns `true` when `v` is finite and within `[-MAX_SVG_COORD_ABS, MAX_SVG_COORD_ABS]`.
#[inline]
pub const fn coord_valid(v: f32) -> bool {
    v.is_finite() && v.abs() <= MAX_SVG_COORD_ABS
}

/// Appends the cubic Béziers of an SVG elliptical arc from `from` to `to` (radii `rx`/`ry`,
/// x-axis rotation in degrees, SVG `large_arc` / `sweep` flags) into `emit`.
///
/// Identical endpoints emit nothing; zero/non-finite radii emit a straight `LineTo`.
pub fn push_svg_arc(
    from: (f32, f32),
    radii: (f32, f32),
    x_axis_rotation_deg: f32,
    large_arc: bool,
    sweep: bool,
    to: (f32, f32),
    mut emit: impl FnMut(SvgPathCmd),
) {
    if from == to {
        return;
    }
    let (mut rx, mut ry) = (f64::from(radii.0).abs(), f64::from(radii.1).abs());
    if rx < 1e-9 || ry < 1e-9 || !rx.is_finite() || !ry.is_finite() {
        emit(SvgPathCmd::LineTo(to.0, to.1));
        return;
    }
    let (x0, y0) = (f64::from(from.0), f64::from(from.1));
    let (x1, y1) = (f64::from(to.0), f64::from(to.1));
    let phi = f64::from(x_axis_rotation_deg).to_radians();
    let (sin_phi, cos_phi) = if phi.is_finite() {
        phi.sin_cos()
    } else {
        (0.0, 1.0)
    };

    // SVG 2 B.2.4 step 1: midpoint in rotated ellipse frame.
    let (dx2, dy2) = ((x0 - x1) * 0.5, (y0 - y1) * 0.5);
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;
    // B.2.5: scale up radii too small to span endpoints.
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    // Step 2: center in rotated frame.
    let (rx2, ry2) = (rx * rx, ry * ry);
    let den = rx2 * y1p * y1p + ry2 * x1p * x1p;
    let num = (rx2 * ry2 - den).max(0.0);
    let mut coef = if den > 0.0 { (num / den).sqrt() } else { 0.0 };
    if large_arc == sweep {
        coef = -coef;
    }
    let cxp = coef * rx * y1p / ry;
    let cyp = -coef * ry * x1p / rx;
    // Step 3: center in user space and sweep angles.
    let cx = cos_phi * cxp - sin_phi * cyp + (x0 + x1) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (y0 + y1) * 0.5;
    let theta1 = ((y1p - cyp) / ry).atan2((x1p - cxp) / rx);
    let theta2 = ((-y1p - cyp) / ry).atan2((-x1p - cxp) / rx);
    let mut delta = theta2 - theta1;
    if sweep && delta < 0.0 {
        delta += TAU;
    } else if !sweep && delta > 0.0 {
        delta -= TAU;
    }

    let map = |ux: f64, uy: f64| -> (f32, f32) {
        let (ex, ey) = (rx * ux, ry * uy);
        (
            (cx + cos_phi * ex - sin_phi * ey) as f32,
            (cy + sin_phi * ex + cos_phi * ey) as f32,
        )
    };
    push_unit_arc_sweep(theta1, delta, map, Some(to), emit);
}

/// Emits cubic Béziers for a unit-circle sweep `delta` starting at `theta`, mapped via `map`.
pub fn push_unit_arc_sweep(
    theta: f64,
    delta: f64,
    map: impl Fn(f64, f64) -> (f32, f32),
    end: Option<(f32, f32)>,
    mut emit: impl FnMut(SvgPathCmd),
) {
    let segments = (delta.abs() / FRAC_PI_2 - 1e-9).ceil().clamp(1.0, 4.0);
    let step = delta / segments;
    let k = 4.0 / 3.0 * (step * 0.25).tan();
    let mut a = theta;
    for i in 0..segments as u32 {
        let b = a + step;
        let (sa, ca) = a.sin_cos();
        let (sb, cb) = b.sin_cos();
        let c1 = map(ca - k * sa, sa + k * ca);
        let c2 = map(cb + k * sb, sb - k * cb);
        let last = i + 1 == segments as u32;
        let to = end.filter(|_| last).unwrap_or_else(|| map(cb, sb));
        emit(SvgPathCmd::CubicTo(c1.0, c1.1, c2.0, c2.1, to.0, to.1));
        a = b;
    }
}

/// Outcome of [`parse_svg_path_with_status`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SvgPathParseStatus {
    /// Entire input was syntactically valid and consumed within command/byte limits.
    Complete,
    /// Valid prefix emitted, stopped because `max_bytes` or `max_commands` was reached.
    Capped,
    /// Encountered invalid command, missing/non-finite coordinate, or command before initial `M/m`.
    Malformed,
}

struct PathEmitter<F> {
    sink: F,
    count: usize,
    max_commands: usize,
    overflowed: bool,
    malformed: bool,
}

impl<F: FnMut(SvgPathCmd)> PathEmitter<F> {
    #[inline]
    fn push(&mut self, cmd: SvgPathCmd) {
        let valid = match cmd {
            SvgPathCmd::MoveTo(x, y) | SvgPathCmd::LineTo(x, y) => coord_valid(x) && coord_valid(y),
            SvgPathCmd::QuadTo(cx, cy, x, y) => {
                coord_valid(cx) && coord_valid(cy) && coord_valid(x) && coord_valid(y)
            }
            SvgPathCmd::CubicTo(x1, y1, x2, y2, x, y) => {
                coord_valid(x1)
                    && coord_valid(y1)
                    && coord_valid(x2)
                    && coord_valid(y2)
                    && coord_valid(x)
                    && coord_valid(y)
            }
            SvgPathCmd::Close => true,
        };
        if !valid {
            self.malformed = true;
            return;
        }
        if self.count < self.max_commands {
            (self.sink)(cmd);
            self.count += 1;
        } else {
            self.overflowed = true;
        }
    }
}

/// Parses an SVG `d="..."` path string, invoking `sink` for each emitted absolute [`SvgPathCmd`]
/// up to `max_commands`. Returns `(emitted_count, capped)`.
pub fn parse_svg_path_into(
    d: &str,
    max_bytes: usize,
    max_commands: usize,
    sink: impl FnMut(SvgPathCmd),
) -> (usize, bool) {
    let (count, status) = parse_svg_path_with_status(d, max_bytes, max_commands, false, sink);
    (count, status == SvgPathParseStatus::Capped)
}

/// Validates strict CSS `clip-path: path(...)` comma placement: commas may only separate numeric
/// arguments (never leading, trailing, repeated, or directly adjacent to a command letter).
fn has_valid_css_commas(bytes: &[u8]) -> bool {
    for (idx, &b) in bytes.iter().enumerate() {
        if b != b',' {
            continue;
        }
        let prev = bytes[..idx].iter().rposition(|c| !c.is_ascii_whitespace()).map(|p| bytes[p]);
        let next = bytes[idx + 1..].iter().position(|c| !c.is_ascii_whitespace()).map(|n| bytes[idx + 1 + n]);
        let prev_ok = prev.is_some_and(|c| c.is_ascii_digit() || c == b'.');
        let next_ok = next.is_some_and(|c| c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.'));
        if !prev_ok || !next_ok {
            return false;
        }
    }
    true
}

/// Parses an SVG `d="..."` path string with explicit completion/malformed/capped status.
/// When `require_initial_moveto` is `true` (CSS `clip-path: path(...)`), any leading command
/// other than `M`/`m` or malformed comma placement reports [`SvgPathParseStatus::Malformed`].
pub fn parse_svg_path_with_status(
    d: &str,
    max_bytes: usize,
    max_commands: usize,
    require_initial_moveto: bool,
    sink: impl FnMut(SvgPathCmd),
) -> (usize, SvgPathParseStatus) {
    if d.len() > max_bytes {
        return (0, SvgPathParseStatus::Capped);
    }
    let bytes = d.as_bytes();
    if require_initial_moveto && !has_valid_css_commas(bytes) {
        return (0, SvgPathParseStatus::Malformed);
    }
    let mut i = 0usize;
    let mut emitter = PathEmitter {
        sink,
        count: 0,
        max_commands,
        overflowed: false,
        malformed: false,
    };
    let mut cmd: u8 = 0;
    let mut seen_moveto = false;
    let mut cur_x = 0.0f32;
    let mut cur_y = 0.0f32;
    let mut start_x = 0.0f32;
    let mut start_y = 0.0f32;
    let mut last_ctrl_quad: Option<(f32, f32)> = None;
    let mut last_ctrl_cubic: Option<(f32, f32)> = None;

    while i < bytes.len() && emitter.count < max_commands && !emitter.malformed {
        skip_separators(bytes, &mut i);
        if i >= bytes.len() {
            break;
        }
        let b = bytes[i];
        if b.is_ascii_alphabetic() {
            cmd = b;
            i += 1;
            if require_initial_moveto && !seen_moveto && !matches!(cmd, b'M' | b'm') {
                emitter.malformed = true;
                break;
            }
            if matches!(cmd, b'Z' | b'z') {
                emitter.push(SvgPathCmd::Close);
                cur_x = start_x;
                cur_y = start_y;
                last_ctrl_quad = None;
                last_ctrl_cubic = None;
                cmd = 0;
                continue;
            }
            if !matches!(
                cmd,
                b'M' | b'm'
                    | b'L'
                    | b'l'
                    | b'H'
                    | b'h'
                    | b'V'
                    | b'v'
                    | b'Q'
                    | b'q'
                    | b'T'
                    | b't'
                    | b'C'
                    | b'c'
                    | b'S'
                    | b's'
                    | b'A'
                    | b'a'
            ) {
                emitter.malformed = true;
                break;
            }
        } else if cmd == 0 {
            emitter.malformed = true;
            break;
        }

        let is_rel = cmd.is_ascii_lowercase();
        match cmd {
            b'M' | b'm' => {
                let (Some(x), Some(y)) =
                    (next_svg_number(bytes, &mut i), next_svg_number(bytes, &mut i))
                else {
                    emitter.malformed = true;
                    break;
                };
                let (nx, ny) = if is_rel { (cur_x + x, cur_y + y) } else { (x, y) };
                if !coord_valid(nx) || !coord_valid(ny) {
                    emitter.malformed = true;
                    break;
                }
                seen_moveto = true;
                cur_x = nx;
                cur_y = ny;
                start_x = nx;
                start_y = ny;
                emitter.push(SvgPathCmd::MoveTo(nx, ny));
                last_ctrl_quad = None;
                last_ctrl_cubic = None;
                cmd = if is_rel { b'l' } else { b'L' };
            }
            b'L' | b'l' => {
                let (Some(x), Some(y)) =
                    (next_svg_number(bytes, &mut i), next_svg_number(bytes, &mut i))
                else {
                    emitter.malformed = true;
                    break;
                };
                let (nx, ny) = if is_rel { (cur_x + x, cur_y + y) } else { (x, y) };
                if !coord_valid(nx) || !coord_valid(ny) {
                    emitter.malformed = true;
                    break;
                }
                cur_x = nx;
                cur_y = ny;
                emitter.push(SvgPathCmd::LineTo(nx, ny));
                last_ctrl_quad = None;
                last_ctrl_cubic = None;
            }
            b'H' | b'h' => {
                let Some(x) = next_svg_number(bytes, &mut i) else {
                    emitter.malformed = true;
                    break;
                };
                let nx = if is_rel { cur_x + x } else { x };
                if !coord_valid(nx) {
                    emitter.malformed = true;
                    break;
                }
                cur_x = nx;
                emitter.push(SvgPathCmd::LineTo(cur_x, cur_y));
                last_ctrl_quad = None;
                last_ctrl_cubic = None;
            }
            b'V' | b'v' => {
                let Some(y) = next_svg_number(bytes, &mut i) else {
                    emitter.malformed = true;
                    break;
                };
                let ny = if is_rel { cur_y + y } else { y };
                if !coord_valid(ny) {
                    emitter.malformed = true;
                    break;
                }
                cur_y = ny;
                emitter.push(SvgPathCmd::LineTo(cur_x, cur_y));
                last_ctrl_quad = None;
                last_ctrl_cubic = None;
            }
            b'Q' | b'q' => {
                let (Some(cx), Some(cy), Some(x), Some(y)) = (
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                ) else {
                    emitter.malformed = true;
                    break;
                };
                let (acx, acy, ax, ay) = if is_rel {
                    (cur_x + cx, cur_y + cy, cur_x + x, cur_y + y)
                } else {
                    (cx, cy, x, y)
                };
                if !coord_valid(acx) || !coord_valid(acy) || !coord_valid(ax) || !coord_valid(ay) {
                    emitter.malformed = true;
                    break;
                }
                emitter.push(SvgPathCmd::QuadTo(acx, acy, ax, ay));
                last_ctrl_quad = Some((acx, acy));
                last_ctrl_cubic = None;
                cur_x = ax;
                cur_y = ay;
            }
            b'T' | b't' => {
                let (Some(x), Some(y)) =
                    (next_svg_number(bytes, &mut i), next_svg_number(bytes, &mut i))
                else {
                    emitter.malformed = true;
                    break;
                };
                let (acx, acy) = match last_ctrl_quad {
                    Some((px, py)) => (2.0 * cur_x - px, 2.0 * cur_y - py),
                    None => (cur_x, cur_y),
                };
                let (ax, ay) = if is_rel { (cur_x + x, cur_y + y) } else { (x, y) };
                if !coord_valid(acx) || !coord_valid(acy) || !coord_valid(ax) || !coord_valid(ay) {
                    emitter.malformed = true;
                    break;
                }
                emitter.push(SvgPathCmd::QuadTo(acx, acy, ax, ay));
                last_ctrl_quad = Some((acx, acy));
                last_ctrl_cubic = None;
                cur_x = ax;
                cur_y = ay;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                ) else {
                    emitter.malformed = true;
                    break;
                };
                let (ax1, ay1, ax2, ay2, ax, ay) = if is_rel {
                    (
                        cur_x + x1,
                        cur_y + y1,
                        cur_x + x2,
                        cur_y + y2,
                        cur_x + x,
                        cur_y + y,
                    )
                } else {
                    (x1, y1, x2, y2, x, y)
                };
                if !coord_valid(ax1)
                    || !coord_valid(ay1)
                    || !coord_valid(ax2)
                    || !coord_valid(ay2)
                    || !coord_valid(ax)
                    || !coord_valid(ay)
                {
                    emitter.malformed = true;
                    break;
                }
                emitter.push(SvgPathCmd::CubicTo(ax1, ay1, ax2, ay2, ax, ay));
                last_ctrl_cubic = Some((ax2, ay2));
                last_ctrl_quad = None;
                cur_x = ax;
                cur_y = ay;
            }
            b'S' | b's' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                ) else {
                    emitter.malformed = true;
                    break;
                };
                let (ax1, ay1) = match last_ctrl_cubic {
                    Some((px, py)) => (2.0 * cur_x - px, 2.0 * cur_y - py),
                    None => (cur_x, cur_y),
                };
                let (ax2, ay2, ax, ay) = if is_rel {
                    (cur_x + x2, cur_y + y2, cur_x + x, cur_y + y)
                } else {
                    (x2, y2, x, y)
                };
                if !coord_valid(ax1)
                    || !coord_valid(ay1)
                    || !coord_valid(ax2)
                    || !coord_valid(ay2)
                    || !coord_valid(ax)
                    || !coord_valid(ay)
                {
                    emitter.malformed = true;
                    break;
                }
                emitter.push(SvgPathCmd::CubicTo(ax1, ay1, ax2, ay2, ax, ay));
                last_ctrl_cubic = Some((ax2, ay2));
                last_ctrl_quad = None;
                cur_x = ax;
                cur_y = ay;
            }
            b'A' | b'a' => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                    next_svg_flag(bytes, &mut i),
                    next_svg_flag(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                    next_svg_number(bytes, &mut i),
                ) else {
                    emitter.malformed = true;
                    break;
                };
                let (ax, ay) = if is_rel { (cur_x + x, cur_y + y) } else { (x, y) };
                if !coord_valid(ax) || !coord_valid(ay) {
                    emitter.malformed = true;
                    break;
                }
                push_svg_arc((cur_x, cur_y), (rx, ry), rot, large, sweep, (ax, ay), |c| {
                    emitter.push(c);
                });
                last_ctrl_quad = None;
                last_ctrl_cubic = None;
                cur_x = ax;
                cur_y = ay;
            }
            _ => {
                emitter.malformed = true;
                break;
            }
        }
    }
    skip_separators(bytes, &mut i);
    let status = if emitter.malformed {
        SvgPathParseStatus::Malformed
    } else if emitter.overflowed || (emitter.count == max_commands && i < bytes.len()) {
        SvgPathParseStatus::Capped
    } else if i < bytes.len() {
        SvgPathParseStatus::Malformed
    } else {
        SvgPathParseStatus::Complete
    };
    (emitter.count, status)
}

/// Scans one arc flag: exactly one `0` or `1` character, so packed flags (`0 01`, `11`) split.
fn next_svg_flag(bytes: &[u8], i: &mut usize) -> Option<bool> {
    skip_separators(bytes, i);
    let flag = match bytes.get(*i)? {
        b'0' => false,
        b'1' => true,
        _ => return None,
    };
    *i += 1;
    Some(flag)
}

#[inline]
fn skip_separators(bytes: &[u8], i: &mut usize) {
    while *i < bytes.len() {
        let b = bytes[*i];
        if b.is_ascii_whitespace() || b == b',' {
            *i += 1;
        } else {
            break;
        }
    }
}

/// Scans one SVG number token (handles compact signs like `10-20`, adjacent decimals like
/// `0.5.5`, leading dot `.5`, and scientific notation `1e-3`).
pub fn next_svg_number(bytes: &[u8], i: &mut usize) -> Option<f32> {
    skip_separators(bytes, i);
    if *i >= bytes.len() {
        return None;
    }
    let start = *i;
    if matches!(bytes[*i], b'+' | b'-') {
        *i += 1;
    }
    let mut saw_digit = false;
    while *i < bytes.len() && bytes[*i].is_ascii_digit() {
        saw_digit = true;
        *i += 1;
    }
    if *i < bytes.len() && bytes[*i] == b'.' {
        *i += 1;
        while *i < bytes.len() && bytes[*i].is_ascii_digit() {
            saw_digit = true;
            *i += 1;
        }
    }
    if !saw_digit {
        *i = start;
        return None;
    }
    if *i < bytes.len() && matches!(bytes[*i], b'e' | b'E') {
        let exp_start = *i;
        *i += 1;
        if *i < bytes.len() && matches!(bytes[*i], b'+' | b'-') {
            *i += 1;
        }
        let mut exp_digits = false;
        while *i < bytes.len() && bytes[*i].is_ascii_digit() {
            exp_digits = true;
            *i += 1;
        }
        if !exp_digits {
            *i = exp_start;
        }
    }
    let s = core::str::from_utf8(&bytes[start..*i]).ok()?;
    let val = parse_f32(s)?;
    coord_valid(val).then_some(val)
}
