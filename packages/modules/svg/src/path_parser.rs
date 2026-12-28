//! Bounded, panic-free SVG path `d="..."` parser delegating to [`nativeview_abi::svg_path`]
//! (single-source SVG 1.1 / 2 path parser shared with `BoxShape::from_svg_path`).

use nativeview_abi::svg_path;

use super::VectorPathCmd;

/// Maximum accepted SVG `d="..."` byte length (bounds adversarial inputs).
pub const MAX_SVG_PATH_INPUT_BYTES: usize = svg_path::MAX_SVG_PATH_INPUT_BYTES;

/// Maximum emitted [`VectorPathCmd`] count per parsed path string.
pub const MAX_SVG_PATH_COMMANDS: usize = svg_path::MAX_SVG_PATH_COMMANDS;

/// Maximum finite coordinate magnitude accepted from untrusted SVG path data.
pub(super) const MAX_SVG_COORD_ABS: f32 = svg_path::MAX_SVG_COORD_ABS;

/// Parses an SVG `d="..."` path data string into absolute [`VectorPathCmd`]s.
///
/// Supports `M/m`, `L/l`, `H/h`, `V/v`, `Q/q`, `T/t`, `C/c`, `S/s`, `A/a` (converted to cubics),
/// `Z/z`, implicit repeated commands, compact negative/decimal separators (`M10-20`, `0.5.5`),
/// packed arc flags (`a1 1 0 01 2 2`), and scientific notation.
/// Bounded by [`MAX_SVG_PATH_INPUT_BYTES`] and [`MAX_SVG_PATH_COMMANDS`]; malformed, huge,
/// or non-finite inputs stop cleanly without panicking.
pub fn parse_svg_path_data(d: &str) -> Vec<VectorPathCmd> {
    parse_svg_path_data_capped(d).0
}

/// [`parse_svg_path_data`] plus whether the input exceeded [`MAX_SVG_PATH_INPUT_BYTES`] or
/// [`MAX_SVG_PATH_COMMANDS`] (so strict callers can reject instead of drawing a truncated path).
pub(crate) fn parse_svg_path_data_capped(d: &str) -> (Vec<VectorPathCmd>, bool) {
    parse_path_with_limits(d, MAX_SVG_PATH_INPUT_BYTES, MAX_SVG_PATH_COMMANDS)
}

/// Shared parser for the runtime and the host-only artwork compiler.
pub(crate) fn parse_path_with_limits(
    d: &str,
    max_bytes: usize,
    max_commands: usize,
) -> (Vec<VectorPathCmd>, bool) {
    let mut out = Vec::new();
    let (_, capped) = svg_path::parse_svg_path_into(d, max_bytes, max_commands, |cmd| {
        out.push(cmd);
    });
    (out, capped)
}

/// Scans one SVG number token (delegating to [`nativeview_abi::svg_path::next_svg_number`]).
#[cfg(feature = "markup")]
#[inline]
pub(crate) fn next_svg_number(bytes: &[u8], i: &mut usize) -> Option<f32> {
    svg_path::next_svg_number(bytes, i)
}

/// Finite and within [`MAX_SVG_COORD_ABS`]: the range every picture coordinate must stay in.
#[cfg(feature = "markup")]
#[inline]
pub(crate) fn coord_valid(v: f32) -> bool {
    svg_path::coord_valid(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_path_commands_implicit_repeats_and_compact_numbers() {
        let cmds = parse_svg_path_data(
            "M0 0 10-5h5v10l-5 5H2V2Q4 0 8 2T16 2C17 0 19 0 20 2S23 4 24 2z",
        );
        assert_eq!(cmds[0], VectorPathCmd::MoveTo(0.0, 0.0));
        assert_eq!(cmds[1], VectorPathCmd::LineTo(10.0, -5.0));
        assert_eq!(cmds[2], VectorPathCmd::LineTo(15.0, -5.0));
        assert_eq!(cmds[3], VectorPathCmd::LineTo(15.0, 5.0));
        assert_eq!(cmds[4], VectorPathCmd::LineTo(10.0, 10.0));
        assert_eq!(cmds[5], VectorPathCmd::LineTo(2.0, 10.0));
        assert_eq!(cmds[6], VectorPathCmd::LineTo(2.0, 2.0));
        assert_eq!(cmds[7], VectorPathCmd::QuadTo(4.0, 0.0, 8.0, 2.0));
        assert_eq!(cmds[8], VectorPathCmd::QuadTo(12.0, 4.0, 16.0, 2.0));
        assert_eq!(cmds[9], VectorPathCmd::CubicTo(17.0, 0.0, 19.0, 0.0, 20.0, 2.0));
        assert_eq!(cmds[10], VectorPathCmd::CubicTo(21.0, 4.0, 23.0, 4.0, 24.0, 2.0));
        assert_eq!(cmds[11], VectorPathCmd::Close);

        let compact = parse_svg_path_data("m.5.5l1e1-2.5E0");
        assert_eq!(
            compact,
            vec![
                VectorPathCmd::MoveTo(0.5, 0.5),
                VectorPathCmd::LineTo(10.5, -2.0),
            ]
        );
    }

    #[test]
    fn arcs_absolute_relative_packed_flags_and_implicit_repeats() {
        // Lucide `house` corner: relative arc with spaced flags.
        let spaced = parse_svg_path_data("M15 21v-8a1 1 0 0 0-1-1h-4");
        assert!(matches!(spaced[2], VectorPathCmd::CubicTo(.., x, y) if x == 14.0 && y == 12.0));
        assert_eq!(spaced[3], VectorPathCmd::LineTo(10.0, 12.0));
        // Minified packed flags `0 01` / `11` parse identically to the spaced form.
        assert_eq!(parse_svg_path_data("M15 21v-8a1 1 0 001-1"), parse_svg_path_data("M15 21v-8a1 1 0 0 0 1-1"));
        assert_eq!(parse_svg_path_data("M0 0A5 5 0 1110 0"), parse_svg_path_data("M0 0A5 5 0 1 1 10 0"));
        // Implicit repeat: two arcs after one `a`, the second relative to the first's end.
        let twice = parse_svg_path_data("M0 0a5 5 0 0 1 10 0 5 5 0 0 1 10 0");
        assert!(matches!(twice.last(), Some(VectorPathCmd::CubicTo(.., x, y)) if *x == 20.0 && *y == 0.0));
        // Arc state resets smooth control points: `S` after `A` reflects nothing.
        let s = parse_svg_path_data("M0 0A5 5 0 0 1 10 0S20 10 30 0");
        assert!(matches!(s.last(), Some(VectorPathCmd::CubicTo(x1, y1, ..)) if *x1 == 10.0 && *y1 == 0.0));
        // Bad flags (`2`) and truncated arcs stop cleanly, keeping what parsed before.
        assert_eq!(parse_svg_path_data("M0 0A5 5 0 2 1 10 0"), [VectorPathCmd::MoveTo(0.0, 0.0)]);
        assert_eq!(parse_svg_path_data("M0 0A5 5 0 1"), [VectorPathCmd::MoveTo(0.0, 0.0)]);
        // Arcs never push the output past the command cap.
        let many = format!("M0 0{}", "A1 1 0 1 1 0 2A1 1 0 1 1 0 0".repeat(MAX_SVG_PATH_COMMANDS / 3));
        assert!(many.len() <= MAX_SVG_PATH_INPUT_BYTES);
        assert_eq!(parse_svg_path_data(&many).len(), MAX_SVG_PATH_COMMANDS);
        assert!(parse_svg_path_data_capped(&many).1, "the cap is reported");
        let exact = format!("M0 0{}", " L1 1".repeat(MAX_SVG_PATH_COMMANDS - 1));
        assert_eq!(parse_svg_path_data_capped(&exact), (parse_svg_path_data(&exact), false), "exactly at the cap");
        assert!(!parse_svg_path_data_capped("M0 0 L1 1 X junk").1, "malformed data is not a cap hit");
        assert!(parse_svg_path_data_capped(&"M0 0".repeat(MAX_SVG_PATH_INPUT_BYTES / 3)).1);
    }

    #[test]
    fn malformed_and_adversarial_path_inputs_never_panic() {
        for bad in [
            "",
            "   ,,, ",
            "10 20",
            "M",
            "M 10",
            "M NaN 10",
            "M inf 10",
            "M 1e39 10",
            "M 0 0 L 1e9 0",
            "M 0 0 C 1 2 3",
            "M 0 0 Q 1 2",
            "X 10 20",
            "M 0 0 L 10 10 <script>alert(1)</script>",
        ] {
            let _ = parse_svg_path_data(bad);
        }
        let huge = "L 1 1 ".repeat(MAX_SVG_PATH_INPUT_BYTES / 5);
        assert!(parse_svg_path_data(&huge).is_empty());
    }
}
