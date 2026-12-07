//! Single-source canonical 96×96 cross-host visual parity scene and pixel-probe verifier shared
//! across Skia (`nativeview-canvas-skia`), Web Canvas2D (`hosts/web-shell` live Chrome CDP E2E),
//! and mirrored by C++ (`nv/canvas/testing/parity_96x96.hpp`), JVM (`CanonicalParity96x96`), and
//! Flutter (`table_painter_test.dart`).

use nativeview_abi::ColorRgba;

use crate::{CanvasPainter, DrawList};

/// Canonical parity surface width in logical pixels.
pub const PARITY_96X96_WIDTH: u32 = 96;
/// Canonical parity surface height in logical pixels.
pub const PARITY_96X96_HEIGHT: u32 = 96;
/// Exact operation count emitted by [`paint_canonical_parity_96x96`].
pub const PARITY_96X96_OP_COUNT: usize = 12;
/// Exact flat `u32` word length (`272` bytes) of [`canonical_parity_96x96_draw_list`].
pub const PARITY_96X96_WORD_LEN: usize = 68;

/// Paints the canonical 12-op, 68-word (`272`-byte) 96×96 cross-host parity fixture exercising
/// every `DrawList` opcode, 1-point polyline round dots, translucent compositing, and clip restore.
pub fn paint_canonical_parity_96x96(p: &mut impl CanvasPainter) {
    p.clear(ColorRgba::rgb(10, 20, 30));
    p.fill_rect(4.0, 4.0, 24.0, 24.0, ColorRgba::rgb(220, 38, 38));
    p.fill_rounded_rect(34.0, 4.0, 24.0, 24.0, 6.0, ColorRgba::rgb(16, 185, 129));
    p.fill_circle(76.0, 16.0, 10.0, ColorRgba::rgb(37, 99, 235));
    p.fill_rect(4.0, 30.0, 24.0, 8.0, ColorRgba::rgba(255, 255, 255, 128));
    p.stroke_line(4.0, 42.0, 92.0, 42.0, 4.0, ColorRgba::rgb(245, 158, 11));
    p.stroke_polyline(
        &[(6.0, 62.0), (48.0, 52.0), (90.0, 62.0)],
        4.0,
        ColorRgba::rgb(236, 72, 153),
    );
    p.stroke_polyline(&[(84.0, 80.0)], 6.0, ColorRgba::rgb(251, 146, 60));
    p.clip_rect(10.0, 70.0, 30.0, 20.0);
    p.fill_rect(0.0, 70.0, 70.0, 20.0, ColorRgba::rgb(255, 255, 255));
    p.restore_clip();
    p.fill_rect(52.0, 74.0, 16.0, 12.0, ColorRgba::rgb(56, 189, 248));
}

/// Records [`paint_canonical_parity_96x96`] into an immutable flat-word [`DrawList`].
pub fn canonical_parity_96x96_draw_list() -> DrawList {
    DrawList::record(paint_canonical_parity_96x96)
}

enum ProbeRule {
    Rgb { expected: [u8; 3], translucent: bool },
    MinRedBlue { min_r: u8, min_b: u8 },
}

struct ProbeSpec {
    label: &'static str,
    x: u32,
    y: u32,
    rule: ProbeRule,
}

const PROBES: &[ProbeSpec] = &[
    ProbeSpec { label: "clear", x: 2, y: 2, rule: ProbeRule::Rgb { expected: [10, 20, 30], translucent: false } },
    ProbeSpec { label: "fill_rect", x: 16, y: 16, rule: ProbeRule::Rgb { expected: [220, 38, 38], translucent: false } },
    ProbeSpec { label: "rounded_rect_center", x: 46, y: 16, rule: ProbeRule::Rgb { expected: [16, 185, 129], translucent: false } },
    ProbeSpec { label: "rounded_rect_corner_bg", x: 34, y: 4, rule: ProbeRule::Rgb { expected: [10, 20, 30], translucent: false } },
    ProbeSpec { label: "fill_circle", x: 76, y: 16, rule: ProbeRule::Rgb { expected: [37, 99, 235], translucent: false } },
    ProbeSpec { label: "translucent_blend", x: 16, y: 34, rule: ProbeRule::Rgb { expected: [133, 138, 143], translucent: true } },
    ProbeSpec { label: "stroke_line", x: 48, y: 42, rule: ProbeRule::Rgb { expected: [245, 158, 11], translucent: false } },
    ProbeSpec { label: "polyline_apex", x: 48, y: 52, rule: ProbeRule::MinRedBlue { min_r: 201, min_b: 121 } },
    ProbeSpec { label: "single_point_polyline_dot", x: 84, y: 80, rule: ProbeRule::Rgb { expected: [251, 146, 60], translucent: false } },
    ProbeSpec { label: "clipped_rect_inside", x: 25, y: 80, rule: ProbeRule::Rgb { expected: [255, 255, 255], translucent: false } },
    ProbeSpec { label: "clipped_rect_outside", x: 50, y: 80, rule: ProbeRule::Rgb { expected: [10, 20, 30], translucent: false } },
    ProbeSpec { label: "post_restore_clip_rect", x: 60, y: 80, rule: ProbeRule::Rgb { expected: [56, 189, 248], translucent: false } },
];

/// Verifies every canonical 96×96 pixel probe via `sample(x, y) -> [r, g, b, a]` (straight RGBA8).
///
/// `opaque_tol` is the per-channel tolerance for opaque probes (`0` for bit-exact Skia, `2` for
/// cross-rasterizer color-space / sRGB rounding); translucent alpha-blend always allows `<= 2`.
pub fn verify_canonical_parity_96x96(
    mut sample: impl FnMut(u32, u32) -> [u8; 4],
    opaque_tol: u8,
) -> Result<(), String> {
    for probe in PROBES {
        let px = sample(probe.x, probe.y);
        match probe.rule {
            ProbeRule::Rgb { expected, translucent } => {
                let tol = if translucent { opaque_tol.max(2) } else { opaque_tol };
                let ok = px[0].abs_diff(expected[0]) <= tol
                    && px[1].abs_diff(expected[1]) <= tol
                    && px[2].abs_diff(expected[2]) <= tol
                    && px[3] == 255;
                if !ok {
                    return Err(format!(
                        "probe '{}' at ({}, {}): expected [{}, {}, {}, 255] (±{}), got {:?}",
                        probe.label, probe.x, probe.y, expected[0], expected[1], expected[2], tol, px
                    ));
                }
            }
            ProbeRule::MinRedBlue { min_r, min_b } => {
                if px[0] < min_r || px[2] < min_b || px[3] != 255 {
                    return Err(format!(
                        "probe '{}' at ({}, {}): expected r>={}, b>={}, a==255, got {:?}",
                        probe.label, probe.x, probe.y, min_r, min_b, px
                    ));
                }
            }
        }
    }
    Ok(())
}
