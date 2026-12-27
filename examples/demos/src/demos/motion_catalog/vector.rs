//! Composable cross-platform vector primitives built over `nativeview_ui::Icon` / `IconSource`
//! (backed by `nv.svg`), plus bespoke zero-network scenic photo cards and illustrated portraits.

use std::fmt::Write as _;

use nativeview_abi::ColorRgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Overflow, PointerEvents};
use nativeview_ui::{Icon, IconSize, IconSource};
use nativeview_view::{AnyView, IntoAnyView, Node};

/// Formats an SVG rounded-rectangle path using quadratic corner arcs.
#[must_use]
pub fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> String {
    let r = r.max(0.0).min(w * 0.5).min(h * 0.5);
    let x2 = x + w;
    let y2 = y + h;
    let mut s = String::with_capacity(112);
    let _ = write!(
        s,
        "M{:.2} {y:.2} L{:.2} {y:.2} Q{x2:.2} {y:.2} {x2:.2} {:.2} \
         L{x2:.2} {:.2} Q{x2:.2} {y2:.2} {:.2} {y2:.2} \
         L{:.2} {y2:.2} Q{x:.2} {y2:.2} {x:.2} {:.2} \
         L{x:.2} {:.2} Q{x:.2} {y:.2} {:.2} {y:.2} Z",
        x + r,
        x2 - r,
        y + r,
        y2 - r,
        x2 - r,
        x + r,
        y2 - r,
        y + r,
        x + r,
    );
    s
}

/// Formats a closed SVG circle path (`4` cubic Bézier quadrants, radial error < 0.03%).
#[must_use]
pub fn circle_path(cx: f32, cy: f32, r: f32) -> String {
    ellipse_path(cx, cy, r, r)
}

/// Formats a closed SVG ellipse path (`4` cubic Bézier quadrants).
#[must_use]
pub fn ellipse_path(cx: f32, cy: f32, rx: f32, ry: f32) -> String {
    let kx = rx * 0.552_284_8;
    let ky = ry * 0.552_284_8;
    let mut s = String::with_capacity(128);
    let _ = write!(
        s,
        "M{:.2} {:.2} \
         C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} \
         C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} \
         C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} \
         C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} Z",
        cx + rx,
        cy,
        cx + rx,
        cy + ky,
        cx + kx,
        cy + ry,
        cx,
        cy + ry,
        cx - kx,
        cy + ry,
        cx - rx,
        cy + ky,
        cx - rx,
        cy,
        cx - rx,
        cy - ky,
        cx - kx,
        cy - ry,
        cx,
        cy - ry,
        cx + kx,
        cy - ry,
        cx + rx,
        cy - ky,
        cx + rx,
        cy,
    );
    s
}

/// Formats an open SVG polyline (`M x0 y0 L x1 y1 ...`).
#[must_use]
pub fn polyline_path(pts: &[(f32, f32)]) -> String {
    let Some(&(x0, y0)) = pts.first() else {
        return String::new();
    };
    let mut s = String::with_capacity(pts.len() * 14);
    let _ = write!(s, "M{x0:.2} {y0:.2}");
    for &(x, y) in &pts[1..] {
        let _ = write!(s, " L{x:.2} {y:.2}");
    }
    s
}

/// Formats a smooth open Catmull-Rom cubic Bézier spline through `pts`.
#[must_use]
pub fn smooth_curve_path(pts: &[(f32, f32)]) -> String {
    if pts.len() < 2 {
        return polyline_path(pts);
    }
    let mut s = String::with_capacity(pts.len() * 36);
    let _ = write!(s, "M{:.2} {:.2}", pts[0].0, pts[0].1);
    let n = pts.len();
    for i in 0..(n - 1) {
        let p0 = if i == 0 { pts[0] } else { pts[i - 1] };
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = if i + 2 < n { pts[i + 2] } else { pts[n - 1] };
        let c1x = p1.0 + (p2.0 - p0.0) / 6.0;
        let c1y = p1.1 + (p2.1 - p0.1) / 6.0;
        let c2x = p2.0 - (p3.0 - p1.0) / 6.0;
        let c2y = p2.1 - (p3.1 - p1.1) / 6.0;
        let _ = write!(
            s,
            " C{c1x:.2} {c1y:.2} {c2x:.2} {c2y:.2} {:.2} {:.2}",
            p2.0, p2.1
        );
    }
    s
}

/// Formats a closed smooth area path underneath `pts` down to `baseline_y`.
#[must_use]
pub fn smooth_area_path(pts: &[(f32, f32)], baseline_y: f32) -> String {
    let (Some(&(x0, _)), Some(&(xn, _))) = (pts.first(), pts.last()) else {
        return String::new();
    };
    let mut s = smooth_curve_path(pts);
    let _ = write!(s, " L{xn:.2} {baseline_y:.2} L{x0:.2} {baseline_y:.2} Z");
    s
}

/// Renders a static multicolor filled vector illustration at `(w, h)` logical px.
#[must_use]
pub fn filled_svg(
    vb_w: f32,
    vb_h: f32,
    width_px: f32,
    height_px: f32,
    layers: &[(&str, ColorRgba)],
) -> AnyView {
    let src = IconSource::from_filled_paths(vb_w, vb_h, layers).unwrap_or_default();
    Icon::new(src)
        .size(IconSize::Px(width_px.max(height_px)))
        .nv_style(
            TypedStyle::new()
                .width_px(width_px)
                .height_px(height_px)
                .pointer_events(PointerEvents::None),
        )
        .into_any_view()
}

/// Renders a reactive multicolor filled vector graphic at `(width_px, height_px)`.
#[must_use]
pub fn filled_svg_reactive(
    vb_w: f32,
    vb_h: f32,
    width_px: f32,
    height_px: f32,
    build: impl Fn() -> Vec<(String, ColorRgba)> + 'static,
) -> AnyView {
    Icon::new(move || {
        let owned = build();
        let refs: Vec<(&str, ColorRgba)> = owned.iter().map(|(d, c)| (d.as_str(), *c)).collect();
        IconSource::from_filled_paths(vb_w, vb_h, &refs).unwrap_or_default()
    })
    .size(IconSize::Px(width_px.max(height_px)))
    .nv_style(
        TypedStyle::new()
            .width_px(width_px)
            .height_px(height_px)
            .pointer_events(PointerEvents::None),
    )
    .into_any_view()
}

/// Renders a reactive single-color stroked vector graphic at `(width_px, height_px)`.
#[must_use]
pub fn stroked_svg_reactive(
    vb_w: f32,
    vb_h: f32,
    width_px: f32,
    height_px: f32,
    stroke_width: f32,
    paths: impl Fn() -> Vec<String> + 'static,
    tint: impl Fn() -> ColorRgba + 'static,
) -> AnyView {
    Icon::new(move || {
        let owned = paths();
        let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
        IconSource::from_stroked_paths(vb_w, vb_h, stroke_width, &refs)
    })
    .size(IconSize::Px(width_px.max(height_px)))
    .tint(move || Some(tint()))
    .nv_style(
        TypedStyle::new()
            .width_px(width_px)
            .height_px(height_px)
            .pointer_events(PointerEvents::None),
    )
    .into_any_view()
}

/// Renders a static stroked vector icon (square `size_px × size_px`) tinted reactively.
#[must_use]
pub fn stroked_icon(
    vb: f32,
    size_px: f32,
    stroke_width: f32,
    paths: &'static [&'static str],
    tint: impl Fn() -> ColorRgba + 'static,
) -> AnyView {
    Icon::new(IconSource::from_stroked_paths(vb, vb, stroke_width, paths))
        .size(IconSize::Px(size_px))
        .tint(move || Some(tint()))
        .nv_style(
            TypedStyle::new()
                .width_px(size_px)
                .height_px(size_px)
                .pointer_events(PointerEvents::None),
        )
        .into_any_view()
}

/// Renders a static single-path filled icon (square `size_px × size_px`) tinted reactively.
#[must_use]
pub fn solid_icon(
    vb: f32,
    size_px: f32,
    path: &'static str,
    color: impl Fn() -> ColorRgba + 'static,
) -> AnyView {
    Icon::new(move || {
        IconSource::from_filled_paths(vb, vb, &[(path, color())]).unwrap_or_default()
    })
    .size(IconSize::Px(size_px))
    .nv_style(
        TypedStyle::new()
            .width_px(size_px)
            .height_px(size_px)
            .pointer_events(PointerEvents::None),
    )
    .into_any_view()
}

/// Curated offline scenic vector illustrations used by the Photo Strip and Fanned Photo Stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhotoScene {
    /// Mediterranean cobblestone lane with vintage red car and tile facade.
    TuscanAlley,
    /// Sunlit ochre Italian wall with tall teal shutters and greenery.
    YellowBalcony,
    /// Sunlit ripe oranges nestled in deep emerald citrus foliage.
    Oranges,
    /// Turquoise Amalfi coastal cove with limestone cliffs and sailboats.
    AmalfiCove,
    /// Emerald alpine lake framed by snowy peaks and pine trees.
    AlpineLake,
    /// Spring sakura cherry blossoms with crimson lantern accents.
    CherryBlossoms,
    /// Sun-drenched pink tulips over lush garden stems.
    PinkTulips,
    /// Vibrant orange basketball backboard and white net against blue sky.
    BasketballHoop,
}

impl PhotoScene {
    /// Accessible title for this scenic photo.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::TuscanAlley => "Cobblestone lane with vintage red car",
            Self::YellowBalcony => "Sunlit yellow Mediterranean balcony",
            Self::Oranges => "Sunlit Mediterranean oranges on tree",
            Self::AmalfiCove => "Turquoise coastal cove with sailboats",
            Self::AlpineLake => "Alpine mountain lake under clear sky",
            Self::CherryBlossoms => "Spring cherry blossoms and lantern",
            Self::PinkTulips => "Sunlit pink tulips in bloom",
            Self::BasketballHoop => "Orange basketball hoop against blue sky",
        }
    }

    /// Vector layers in a `0 0 120 120` viewBox.
    fn layers(self) -> &'static [(&'static str, ColorRgba)] {
        const TUSCAN_ALLEY: &[(&str, ColorRgba)] = &[
            ("M0 0 H120 V120 H0 Z", ColorRgba::rgb(0xE8, 0xDF, 0xD3)),
            ("M0 0 H54 V108 H0 Z", ColorRgba::rgb(0xF3, 0xEC, 0xE2)),
            ("M6 12 H24 V38 H6 Z M28 12 H46 V38 H28 Z", ColorRgba::rgb(0x3B, 0x62, 0xA8)),
            ("M6 46 H24 V74 H6 Z M28 46 H46 V74 H28 Z", ColorRgba::rgb(0x2E, 0x52, 0x94)),
            ("M54 0 H120 V90 H54 Z", ColorRgba::rgb(0xD8, 0xC8, 0xB4)),
            ("M0 84 H120 V120 H0 Z", ColorRgba::rgb(0x8D, 0x86, 0x7E)),
            ("M48 64 Q80 54 114 66 L116 96 H44 Z", ColorRgba::rgb(0xC9, 0x2A, 0x2A)),
            ("M56 67 Q78 60 100 67 L98 78 H54 Z", ColorRgba::rgb(0x2B, 0x35, 0x45)),
            ("M56 96 A9 9 0 1 0 74 96 A9 9 0 1 0 56 96 Z", ColorRgba::rgb(0x1E, 0x20, 0x24)),
            ("M90 96 A9 9 0 1 0 108 96 A9 9 0 1 0 90 96 Z", ColorRgba::rgb(0x1E, 0x20, 0x24)),
            ("M0 0 Q24 22 52 14 Q36 34 0 28 Z", ColorRgba::rgb(0xC2, 0x25, 0x5C)),
            ("M14 4 Q32 16 48 6 Q40 20 18 18 Z", ColorRgba::rgb(0xE6, 0x49, 0x80)),
        ];
        const YELLOW_BALCONY: &[(&str, ColorRgba)] = &[
            ("M0 0 H120 V120 H0 Z", ColorRgba::rgb(0xF1, 0xC4, 0x53)),
            ("M0 0 H120 V30 H0 Z", ColorRgba::rgb(0xF6, 0xD3, 0x6D)),
            ("M28 18 H92 V108 H28 Z", ColorRgba::rgb(0x2F, 0x5E, 0x4E)),
            ("M34 24 H58 V102 H34 Z M62 24 H86 V102 H62 Z", ColorRgba::rgb(0x3D, 0x78, 0x64)),
            ("M20 74 H100 V82 H20 Z M24 82 H96 V112 H24 Z", ColorRgba::rgb(0x25, 0x2B, 0x2E)),
            ("M28 84 H92 V106 H28 Z", ColorRgba::rgb(0xF1, 0xC4, 0x53)),
            ("M36 82 H40 V108 H36 Z M50 82 H54 V108 H50 Z M66 82 H70 V108 H66 Z M80 82 H84 V108 H80 Z", ColorRgba::rgb(0x25, 0x2B, 0x2E)),
            ("M44 64 Q60 50 78 66 Q66 78 44 74 Z", ColorRgba::rgb(0x2F, 0x7D, 0x32)),
            ("M52 56 Q62 46 72 58 Q64 66 52 62 Z", ColorRgba::rgb(0x52, 0xB7, 0x88)),
            ("M74 60 Q88 54 96 68 Q86 76 74 72 Z", ColorRgba::rgb(0xD9, 0x48, 0x0F)),
        ];
        const ORANGES: &[(&str, ColorRgba)] = &[
            ("M0 0 H120 V120 H0 Z", ColorRgba::rgb(0x1B, 0x43, 0x32)),
            ("M0 0 Q55 30 120 8 V64 Q60 80 0 54 Z", ColorRgba::rgb(0x2D, 0x6A, 0x4F)),
            ("M8 62 Q40 42 74 68 Q46 96 8 88 Z", ColorRgba::rgb(0x1E, 0x56, 0x3D)),
            ("M58 14 Q94 2 120 34 Q96 58 64 46 Z", ColorRgba::rgb(0x40, 0x91, 0x6C)),
            ("M20 42 A22 22 0 1 0 64 42 A22 22 0 1 0 20 42 Z", ColorRgba::rgb(0xF7, 0x7F, 0x00)),
            ("M28 36 A9 9 0 1 0 46 36 A9 9 0 1 0 28 36 Z", ColorRgba::rgb(0xFC, 0xA3, 0x11)),
            ("M60 72 A25 25 0 1 0 110 72 A25 25 0 1 0 60 72 Z", ColorRgba::rgb(0xEB, 0x6A, 0x00)),
            ("M68 64 A10 10 0 1 0 88 64 A10 10 0 1 0 68 64 Z", ColorRgba::rgb(0xFB, 0x92, 0x3C)),
            ("M12 92 A20 20 0 1 0 52 92 A20 20 0 1 0 12 92 Z", ColorRgba::rgb(0xF9, 0x84, 0x04)),
            ("M70 18 Q76 12 82 18 Q76 24 70 18 Z M82 22 Q88 16 94 22 Q88 28 82 22 Z", ColorRgba::rgb(0xFF, 0xFA, 0xEB)),
            ("M78 20 A4 4 0 1 0 86 20 A4 4 0 1 0 78 20 Z", ColorRgba::rgb(0xFB, 0xBF, 0x24)),
        ];
        const AMALFI_COVE: &[(&str, ColorRgba)] = &[
            ("M0 0 H120 V46 H0 Z", ColorRgba::rgb(0x7D, 0xC4, 0xFA)),
            ("M0 40 H120 V120 H0 Z", ColorRgba::rgb(0x0E, 0x9A, 0xA7)),
            ("M0 58 Q60 48 120 62 V120 H0 Z", ColorRgba::rgb(0x16, 0xB8, 0xC4)),
            ("M0 18 Q26 26 42 54 Q30 92 0 108 Z", ColorRgba::rgb(0x9C, 0x89, 0x76)),
            ("M0 24 Q20 34 32 54 Q18 70 0 74 Z", ColorRgba::rgb(0x4F, 0x77, 0x2D)),
            ("M120 12 Q92 22 76 58 Q88 94 120 112 Z", ColorRgba::rgb(0x8A, 0x78, 0x67)),
            ("M120 20 Q96 32 88 58 Q102 74 120 82 Z", ColorRgba::rgb(0x3B, 0x6E, 0x32)),
            ("M48 72 L64 72 L60 78 L52 78 Z", ColorRgba::rgb(0xFF, 0xFF, 0xFF)),
            ("M56 56 L56 72 L64 70 Z", ColorRgba::rgb(0xF8, 0xFA, 0xFC)),
            ("M34 94 L46 94 L43 99 L37 99 Z", ColorRgba::rgb(0xFF, 0xFF, 0xFF)),
            ("M68 96 L82 96 L79 101 L71 101 Z", ColorRgba::rgb(0xFF, 0xFF, 0xFF)),
        ];
        const ALPINE_LAKE: &[(&str, ColorRgba)] = &[
            ("M0 0 H120 V64 H0 Z", ColorRgba::rgb(0x8E, 0xCA, 0xE6)),
            ("M0 16 Q32 4 64 18 Q94 30 120 14 V64 H0 Z", ColorRgba::rgb(0xB8, 0xDF, 0xF2)),
            ("M0 64 L32 22 L62 64 Z", ColorRgba::rgb(0x52, 0x68, 0x7A)),
            ("M24 32 L32 22 L42 36 L34 33 L29 38 Z", ColorRgba::rgb(0xF8, 0xFA, 0xFC)),
            ("M42 64 L82 16 L120 64 Z", ColorRgba::rgb(0x3D, 0x52, 0x66)),
            ("M70 30 L82 16 L94 32 L85 28 L78 34 Z", ColorRgba::rgb(0xFF, 0xFF, 0xFF)),
            ("M0 62 H120 V120 H0 Z", ColorRgba::rgb(0x1D, 0x7A, 0x8A)),
            ("M0 78 Q58 70 120 82 V120 H0 Z", ColorRgba::rgb(0x2A, 0x9D, 0x8F)),
            ("M0 54 L18 76 L0 90 Z M102 52 L120 74 L120 96 L96 78 Z", ColorRgba::rgb(0x1B, 0x43, 0x32)),
        ];
        const CHERRY_BLOSSOMS: &[(&str, ColorRgba)] = &[
            ("M0 0 H120 V120 H0 Z", ColorRgba::rgb(0xF7, 0xE4, 0xEC)),
            ("M0 78 H120 V120 H0 Z", ColorRgba::rgb(0x3D, 0x2B, 0x3D)),
            ("M18 74 H48 V120 H18 Z", ColorRgba::rgb(0x59, 0x3E, 0x52)),
            ("M34 54 A10 12 0 1 0 54 54 A10 12 0 1 0 34 54 Z", ColorRgba::rgb(0xE0, 0x31, 0x31)),
            ("M74 62 A8 10 0 1 0 90 62 A8 10 0 1 0 74 62 Z", ColorRgba::rgb(0xFA, 0x52, 0x52)),
            ("M0 28 Q46 36 96 14 L100 20 Q50 44 0 36 Z", ColorRgba::rgb(0x4A, 0x32, 0x38)),
            ("M12 18 A18 16 0 1 0 48 18 A18 16 0 1 0 12 18 Z", ColorRgba::rgb(0xFF, 0xB3, 0xC6)),
            ("M42 26 A20 18 0 1 0 82 26 A20 18 0 1 0 42 26 Z", ColorRgba::rgb(0xFF, 0xC8, 0xDD)),
            ("M74 16 A22 18 0 1 0 118 16 A22 18 0 1 0 74 16 Z", ColorRgba::rgb(0xFF, 0x9E, 0xBB)),
            ("M54 14 A10 10 0 1 0 74 14 A10 10 0 1 0 54 14 Z", ColorRgba::rgb(0xFF, 0xF0, 0xF5)),
        ];
        const PINK_TULIPS: &[(&str, ColorRgba)] = &[
            ("M0 0 H120 V120 H0 Z", ColorRgba::rgb(0xD8, 0xEC, 0xD2)),
            ("M0 56 H120 V120 H0 Z", ColorRgba::rgb(0x40, 0x91, 0x6C)),
            ("M22 68 Q34 88 26 120 H36 Q42 88 32 68 Z", ColorRgba::rgb(0x2D, 0x6A, 0x4F)),
            ("M56 54 Q64 84 58 120 H68 Q72 84 64 54 Z", ColorRgba::rgb(0x1B, 0x43, 0x32)),
            ("M88 64 Q94 90 90 120 H100 Q104 90 96 64 Z", ColorRgba::rgb(0x2D, 0x6A, 0x4F)),
            ("M12 46 Q26 24 42 46 Q42 74 27 74 Q12 74 12 46 Z", ColorRgba::rgb(0xF0, 0x65, 0x95)),
            ("M44 30 Q62 6 80 30 Q80 62 62 62 Q44 62 44 30 Z", ColorRgba::rgb(0xE6, 0x49, 0x80)),
            ("M52 24 Q62 12 72 26 Q68 46 62 46 Q56 46 52 24 Z", ColorRgba::rgb(0xFF, 0x85, 0xA1)),
            ("M76 44 Q92 22 108 44 Q108 72 92 72 Q76 72 76 44 Z", ColorRgba::rgb(0xF7, 0x83, 0xAC)),
            ("M84 40 Q92 30 100 42 Q96 58 92 58 Q88 58 84 40 Z", ColorRgba::rgb(0xFF, 0xB3, 0xC6)),
        ];
        const BASKETBALL_HOOP: &[(&str, ColorRgba)] = &[
            ("M0 0 H120 V120 H0 Z", ColorRgba::rgb(0x2D, 0x74, 0xC4)),
            ("M0 0 H120 V52 H0 Z", ColorRgba::rgb(0x48, 0x95, 0xEF)),
            ("M76 74 L92 120 H80 L66 74 Z", ColorRgba::rgb(0x1C, 0x25, 0x33)),
            ("M28 18 L104 30 L96 84 L20 72 Z", ColorRgba::rgb(0xE8, 0x5D, 0x1A)),
            ("M33 24 L98 34 L91 78 L26 68 Z", ColorRgba::rgb(0xF3, 0x72, 0x2C)),
            ("M46 42 L76 47 L73 68 L43 63 Z", ColorRgba::rgb(0xFF, 0xFF, 0xFF)),
            ("M50 46 L72 50 L70 64 L48 60 Z", ColorRgba::rgb(0xF3, 0x72, 0x2C)),
            ("M34 62 Q52 54 70 64 Q52 72 34 62 Z", ColorRgba::rgb(0xC9, 0x2A, 0x2A)),
            ("M36 64 L44 96 L60 98 L68 66 L58 68 L54 92 L48 92 L44 66 Z", ColorRgba::rgb(0xF8, 0xFA, 0xFC)),
        ];
        match self {
            Self::TuscanAlley => TUSCAN_ALLEY,
            Self::YellowBalcony => YELLOW_BALCONY,
            Self::Oranges => ORANGES,
            Self::AmalfiCove => AMALFI_COVE,
            Self::AlpineLake => ALPINE_LAKE,
            Self::CherryBlossoms => CHERRY_BLOSSOMS,
            Self::PinkTulips => PINK_TULIPS,
            Self::BasketballHoop => BASKETBALL_HOOP,
        }
    }

    /// Renders this scenic illustration inside a clipped rounded box of `(w, h)`.
    #[must_use]
    pub fn render(self, w: f32, h: f32, radius: f32) -> AnyView {
        Node::new()
            .style(
                TypedStyle::new()
                    .width_px(w)
                    .height_px(h)
                    .radius(radius)
                    .overflow(Overflow::Hidden)
                    .flex_shrink(0.0),
            )
            .child(filled_svg(120.0, 120.0, w, h, self.layers()))
            .into_any_view()
    }
}

/// Seven stylized studio portrait avatars for the "After hours" live audio room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AvatarSpec {
    /// Participant display name.
    pub name: &'static str,
    backdrop: ColorRgba,
    shirt: ColorRgba,
    skin: ColorRgba,
    hair: ColorRgba,
    has_glasses: bool,
    hair_style: u8,
}

/// The 7 named participants in "After hours".
pub const ROOM_AVATARS: [AvatarSpec; 7] = [
    AvatarSpec {
        name: "Nia",
        backdrop: ColorRgba::rgb(0xF3, 0xE8, 0xE2),
        shirt: ColorRgba::rgb(0x2F, 0x36, 0x40),
        skin: ColorRgba::rgb(0xD8, 0x9B, 0x78),
        hair: ColorRgba::rgb(0x2B, 0x1D, 0x1A),
        has_glasses: false,
        hair_style: 0,
    },
    AvatarSpec {
        name: "Kai",
        backdrop: ColorRgba::rgb(0xE1, 0xEF, 0xE6),
        shirt: ColorRgba::rgb(0x3D, 0x6B, 0x52),
        skin: ColorRgba::rgb(0xE6, 0xB8, 0x9A),
        hair: ColorRgba::rgb(0x1E, 0x22, 0x28),
        has_glasses: true,
        hair_style: 1,
    },
    AvatarSpec {
        name: "Elle",
        backdrop: ColorRgba::rgb(0xDC, 0xEC, 0xF8),
        shirt: ColorRgba::rgb(0x3B, 0x6E, 0xA8),
        skin: ColorRgba::rgb(0xF1, 0xC9, 0xB0),
        hair: ColorRgba::rgb(0xC9, 0x9E, 0x67),
        has_glasses: false,
        hair_style: 2,
    },
    AvatarSpec {
        name: "Jax",
        backdrop: ColorRgba::rgb(0xF4, 0xEB, 0xD8),
        shirt: ColorRgba::rgb(0x24, 0x28, 0x30),
        skin: ColorRgba::rgb(0x8D, 0x55, 0x38),
        hair: ColorRgba::rgb(0x1B, 0x18, 0x17),
        has_glasses: false,
        hair_style: 3,
    },
    AvatarSpec {
        name: "Theo",
        backdrop: ColorRgba::rgb(0xE5, 0xE9, 0xF0),
        shirt: ColorRgba::rgb(0x2E, 0x34, 0x40),
        skin: ColorRgba::rgb(0xE0, 0xB0, 0x90),
        hair: ColorRgba::rgb(0x2D, 0x24, 0x20),
        has_glasses: false,
        hair_style: 1,
    },
    AvatarSpec {
        name: "June",
        backdrop: ColorRgba::rgb(0xF8, 0xE1, 0xDC),
        shirt: ColorRgba::rgb(0xC9, 0x4A, 0x3A),
        skin: ColorRgba::rgb(0xEC, 0xBE, 0xA0),
        hair: ColorRgba::rgb(0x5A, 0x33, 0x24),
        has_glasses: false,
        hair_style: 0,
    },
    AvatarSpec {
        name: "Milo",
        backdrop: ColorRgba::rgb(0xEB, 0xE7, 0xDF),
        shirt: ColorRgba::rgb(0x4A, 0x55, 0x68),
        skin: ColorRgba::rgb(0xD9, 0xA5, 0x82),
        hair: ColorRgba::rgb(0x46, 0x30, 0x22),
        has_glasses: false,
        hair_style: 3,
    },
];

impl AvatarSpec {
    /// Renders a circular vector studio portrait at `diameter_px`.
    #[must_use]
    pub fn render(self, diameter_px: f32) -> AnyView {
        let mut layers: Vec<(&'static str, ColorRgba)> = Vec::with_capacity(10);
        layers.push(("M0 0 H64 V64 H0 Z", self.backdrop));
        // Back hair volume for fuller hair styles.
        match self.hair_style {
            0 => layers.push(("M14 26 Q14 8 32 8 Q50 8 50 26 L52 46 H12 Z", self.hair)),
            2 => layers.push(("M16 24 Q16 9 32 9 Q48 9 48 24 L49 44 H15 Z", self.hair)),
            3 => layers.push(("M15 24 Q18 7 32 7 Q46 7 49 24 Q44 30 32 30 Q20 30 15 24 Z", self.hair)),
            _ => layers.push(("M18 24 Q18 10 32 10 Q46 10 46 24 Z", self.hair)),
        }
        // Shoulders + neck + face.
        layers.push(("M10 64 Q14 46 32 46 Q50 46 54 64 Z", self.shirt));
        layers.push(("M27 39 H37 V49 H27 Z", self.skin));
        layers.push(("M20 27 A12 13 0 1 0 44 27 A12 13 0 1 0 20 27 Z", self.skin));
        // Hair bangs/fringe.
        layers.push(("M20 23 Q26 14 44 22 Q42 12 32 12 Q22 12 20 23 Z", self.hair));
        // Eyes and gentle smile.
        let eye_col = ColorRgba::rgb(0x1E, 0x20, 0x26);
        layers.push((
            "M26 27 A1.6 1.6 0 1 0 29.2 27 A1.6 1.6 0 1 0 26 27 Z \
             M34.8 27 A1.6 1.6 0 1 0 38 27 A1.6 1.6 0 1 0 34.8 27 Z",
            eye_col,
        ));
        layers.push(("M28.5 33 Q32 36 35.5 33 Q32 34.8 28.5 33 Z", ColorRgba::rgb(0xA6, 0x52, 0x48)));
        if self.has_glasses {
            layers.push((
                "M23.5 24.5 H30.5 V29.5 H23.5 Z M33.5 24.5 H40.5 V29.5 H33.5 Z M30.5 26.5 H33.5 V27.5 H30.5 Z",
                ColorRgba::rgba(0x1E, 0x22, 0x28, 0x55),
            ));
        }

        Node::new()
            .style(
                TypedStyle::new()
                    .width_px(diameter_px)
                    .height_px(diameter_px)
                    .radius(diameter_px * 0.5)
                    .overflow(Overflow::Hidden)
                    .flex_shrink(0.0),
            )
            .child(filled_svg(64.0, 64.0, diameter_px, diameter_px, &layers))
            .into_any_view()
    }
}
