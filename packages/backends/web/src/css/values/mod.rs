//! CSS/HTML serialization of core value types. Core crates stay format-free; every keyword,
//! track list, color, gradient, shadow, and transform string is produced here.

mod calc;
mod grid;
mod mask;
pub(crate) mod mask_cutout;
#[cfg(test)] mod tests;

pub use calc::write_calc_expr;
pub use grid::write_grid_tracks;
pub(crate) use grid::{write_auto_tracks_decl, write_line_decl, write_placement_decl, write_template_tracks_decl};
pub use mask::write_mask_res_decls;
pub(crate) use mask::write_mask_value;

use nativeview_abi::num::{format_f64_fixed, write_f32, write_u64};
use nativeview_abi::ColorRgba;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::layout_ext::{LayoutDirection, PositionMode};
use nativeview_tables::paint::{normalize_stops, BackgroundFill, GradientStop};
use nativeview_tables::tables::{
    AlignContent, AlignItems, AlignSelf, BackfaceVisibility, BackgroundFillView, BoxShadow,
    BoxSizing, ContainerType, Display, FlexDirection, FlexWrap, GridAutoFlow, JustifyContent,
    Overflow, OverflowAnchor, OverflowWrap, OverscrollBehavior, PointerEvents, TextAlign,
    TextDecorationStyle, Transform, TransformStyle, UserSelect, Visibility, WhiteSpace, WordBreak,
};
use nativeview_tables::transform::{safe_skew_deg, Transform2D};
use nativeview_tables::wide_color::{ColorSpace, WideColor};

/// CSS / HTML keyword of a core enum (`cursor`, `display`, `overflow`, `position`, `dir`).
///
/// A default value has the keyword CSS starts from (`normal` for [`AlignItems::Stretch`]): a node
/// writes nothing for it, and a rule that goes back to it must end at the same.
pub trait Keyword: Copy {
    /// Returns the lowercase CSS / HTML keyword string for `self`.
    fn keyword(self) -> &'static str;
}

macro_rules! css_keywords {
    ($($ty:ident { $($variant:ident => $kw:literal),+ $(,)? })+) => {
        $(impl Keyword for $ty {
            #[inline]
            fn keyword(self) -> &'static str {
                match self {
                    $($ty::$variant => $kw),+
                }
            }
        })+
    };
}

css_keywords! {
    CursorKind {
        Auto => "auto", Default => "default", Pointer => "pointer", Text => "text",
        Grab => "grab", Grabbing => "grabbing", NotAllowed => "not-allowed",
        ColResize => "col-resize", RowResize => "row-resize", Move => "move",
        Crosshair => "crosshair", Progress => "progress", Wait => "wait",
        Copy => "copy", Alias => "alias",
    }
    Display {
        Flex => "flex", None => "none", Grid => "grid", Block => "block",
        Inline => "inline", InlineBlock => "inline-block", InlineFlex => "inline-flex",
        Contents => "contents",
    }
    Overflow {
        Visible => "visible", Hidden => "hidden", Scroll => "scroll", Auto => "auto", Clip => "clip",
    }
    ContainerType { Normal => "normal", InlineSize => "inline-size", Size => "size" }
    PositionMode { Static => "static", Relative => "relative", Absolute => "absolute", Sticky => "sticky", Fixed => "fixed" }
    LayoutDirection { Ltr => "ltr", Rtl => "rtl" }
    UserSelect {
        Auto => "auto", None => "none", Text => "text", All => "all",
    }
    TextAlign {
        Start => "start", End => "end", Left => "left", Right => "right", Center => "center",
        Justify => "justify",
    }
    TextDecorationStyle {
        Solid => "solid", Double => "double", Dotted => "dotted", Dashed => "dashed", Wavy => "wavy",
    }
    ColorSpace {
        Srgb => "srgb", DisplayP3 => "display-p3", Rec2020 => "rec2020",
        LinearSrgb => "srgb-linear", LinearDisplayP3 => "display-p3-linear",
    }
    GridAutoFlow {
        Row => "row", Column => "column", RowDense => "row dense", ColumnDense => "column dense",
    }
    FlexDirection {
        Column => "column", Row => "row", ColumnReverse => "column-reverse",
        RowReverse => "row-reverse",
    }
    FlexWrap { NoWrap => "nowrap", Wrap => "wrap", WrapReverse => "wrap-reverse" }
    JustifyContent {
        FlexStart => "normal", Center => "center", FlexEnd => "flex-end",
        SpaceBetween => "space-between", SpaceAround => "space-around",
        SpaceEvenly => "space-evenly",
    }
    AlignItems {
        Stretch => "normal", FlexStart => "flex-start", Center => "center", FlexEnd => "flex-end",
        Baseline => "baseline",
    }
    AlignSelf {
        Auto => "auto", Stretch => "stretch", FlexStart => "flex-start", Center => "center",
        FlexEnd => "flex-end", Baseline => "baseline",
    }
    AlignContent {
        Stretch => "normal", FlexStart => "flex-start", Center => "center", FlexEnd => "flex-end",
        SpaceBetween => "space-between", SpaceAround => "space-around",
        SpaceEvenly => "space-evenly",
    }
    BoxSizing { BorderBox => "border-box", ContentBox => "content-box" }
    Visibility { Inherit => "inherit", Visible => "visible", Hidden => "hidden" }
    WhiteSpace {
        Normal => "normal", NoWrap => "nowrap", Pre => "pre", PreWrap => "pre-wrap",
        PreLine => "pre-line", BreakSpaces => "break-spaces",
    }
    WordBreak {
        Normal => "normal", BreakAll => "break-all", KeepAll => "keep-all",
        BreakWord => "break-word",
    }
    OverflowWrap { Normal => "normal", Anywhere => "anywhere", BreakWord => "break-word" }
    OverscrollBehavior { Auto => "auto", Contain => "contain", None => "none" }
    OverflowAnchor { Auto => "auto", None => "none" }
    PointerEvents { Auto => "auto", None => "none" }
}

/// Appends `<property><value>;` (`property` ends with its colon).
#[inline]
pub(crate) fn write_decl(property: &str, value: &str, out: &mut String) {
    out.push_str(property);
    out.push_str(value);
    out.push(';');
}

/// Appends the canonical CSS value of `self`.
pub trait WriteCss {
    /// Serializes `self` as a CSS property value into `out`.
    fn write_css(&self, out: &mut String);
}


/// `<v>px`, or bare `0` (non-finite and `-0` canonicalize to `0`).
pub fn write_px(v: f32, out: &mut String) {
    let start = out.len();
    write_f32(out, super::canonical_f32(v));
    if &out[start..] != "0" {
        out.push_str("px");
    }
}

/// `<v>px`, always keeping the `px` unit even when `v` formats as `0` (required inside CSS
/// `calc()` and typed `<length>` / `<length-percentage>` custom properties).
#[inline]
pub fn write_calc_px(v: f32, out: &mut String) {
    write_f32(out, super::canonical_f32(v));
    out.push_str("px");
}

/// `<v>%`, never unitless: `0%` of an indefinite size resolves like `auto`/`content`, unlike the
/// length `0` (non-finite and `-0` canonicalize to `0%`).
pub fn write_pct(v: f32, out: &mut String) {
    write_f32(out, super::canonical_f32(v));
    out.push('%');
}

/// Compact, injection-free CSS color: `#rrggbb`, `transparent`, or `rgba(r,g,b,a)`.
impl WriteCss for ColorRgba {
    fn write_css(&self, out: &mut String) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let c = *self;
        if c.a == 255 {
            out.push('#');
            for ch in [c.r, c.g, c.b] {
                out.push(HEX[usize::from(ch >> 4)] as char);
                out.push(HEX[usize::from(ch & 15)] as char);
            }
        } else if c.a == 0 {
            out.push_str("transparent");
        } else {
            out.push_str("rgba(");
            for ch in [c.r, c.g, c.b] {
                write_u64(out, u64::from(ch));
                out.push(',');
            }
            write_f32(out, f32::from(c.a) / 255.0);
            out.push(')');
        }
    }
}

/// `<color> <offset>%` stop list (leading commas); sorts unnormalized lists, pads 0/1 stops.
pub(super) fn write_stops<I>(stops: I, out: &mut String)
where
    I: ExactSizeIterator<Item = GradientStop> + Clone,
{
    let write_one = |s: GradientStop, out: &mut String| {
        out.push(',');
        s.color.write_css(out);
        out.push(' ');
        write_f32(out, s.offset.clamp(0.0, 1.0) * 100.0);
        out.push('%');
    };
    match stops.len() {
        0 => out.push_str(",transparent 0%,transparent 100%"),
        1 => {
            if let Some(s) = stops.clone().next() {
                write_one(GradientStop { offset: 0.0, ..s }, out);
                write_one(GradientStop { offset: 1.0, ..s }, out);
            }
        }
        _ => {
            let mut prev = 0.0f32;
            let sorted = stops.clone().all(|s| {
                let ok = s.offset.is_finite() && (prev..=1.0).contains(&s.offset);
                prev = s.offset;
                ok
            });
            if sorted {
                stops.for_each(|s| write_one(s, out));
            } else {
                normalize_stops(stops.collect()).into_iter().for_each(|s| write_one(s, out));
            }
        }
    }
}

pub(super) fn write_linear<I>(angle_deg: f32, stops: I, out: &mut String)
where
    I: ExactSizeIterator<Item = GradientStop> + Clone,
{
    out.push_str("linear-gradient(");
    write_f32(out, if angle_deg.is_finite() { angle_deg } else { 180.0 });
    out.push_str("deg");
    write_stops(stops, out);
    out.push(')');
}

fn write_radial<I>(center: (f32, f32), radius: f32, stops: I, out: &mut String)
where
    I: ExactSizeIterator<Item = GradientStop> + Clone,
{
    let unit_pct = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) * 100.0 } else { 50.0 };
    let r_pct = if radius.is_finite() { radius.max(0.0) * 50.0 } else { 50.0 };
    out.push_str("radial-gradient(");
    write_f32(out, r_pct);
    out.push_str("% ");
    write_f32(out, r_pct);
    out.push_str("% at ");
    write_f32(out, unit_pct(center.0));
    out.push_str("% ");
    write_f32(out, unit_pct(center.1));
    out.push('%');
    write_stops(stops, out);
    out.push(')');
}

pub(super) fn write_conic<I>(center: (f32, f32), start_angle_rad: f32, stops: I, out: &mut String)
where
    I: ExactSizeIterator<Item = GradientStop> + Clone,
{
    let pct = |v: f32| if v.is_finite() { v * 100.0 } else { 50.0 };
    let deg = if start_angle_rad.is_finite() {
        start_angle_rad.to_degrees()
    } else {
        0.0
    };
    out.push_str("conic-gradient(from ");
    write_f32(out, super::canonical_f32(deg));
    out.push_str("deg at ");
    write_f32(out, super::canonical_f32(pct(center.0)));
    out.push_str("% ");
    write_f32(out, super::canonical_f32(pct(center.1)));
    out.push('%');
    write_stops(stops, out);
    out.push(')');
}

/// Sanitized CSS Color 4 `color(<space> r g b / a)` literal (alpha omitted when opaque).
impl WriteCss for WideColor {
    fn write_css(&self, out: &mut String) {
        let s = self.sanitized();
        let mut buf = [0u8; 24];
        out.push_str("color(");
        out.push_str(s.space.keyword());
        for c in [s.r, s.g, s.b] {
            out.push(' ');
            out.push_str(format_f64_fixed(&mut buf, f64::from(c), 5));
        }
        if (s.a - 1.0).abs() >= 1e-4 {
            out.push_str(" / ");
            out.push_str(format_f64_fixed(&mut buf, f64::from(s.a), 4));
        }
        out.push(')');
    }
}

/// Gradient (or solid color) CSS value of a background fill.
impl WriteCss for BackgroundFill {
    fn write_css(&self, out: &mut String) {
        match self {
            Self::Solid(c) => c.write_css(out),
            Self::WideSolid(c) => c.write_css(out),
            Self::Linear(lg) => write_linear(lg.angle_deg, lg.stops.iter().copied(), out),
            Self::Radial(rg) => write_radial(
                (rg.center_x, rg.center_y),
                rg.radius,
                rg.stops.iter().copied(),
                out,
            ),
            Self::Conic(cg) => write_conic(
                (cg.center_x, cg.center_y),
                cg.start_angle_rad,
                cg.stops.iter().copied(),
                out,
            ),
        }
    }
}

impl WriteCss for BackgroundFillView<'_> {
    fn write_css(&self, out: &mut String) {
        match *self {
            Self::Solid(c) => c.write_css(out),
            Self::WideSolid(c) => c.write_css(out),
            Self::Linear { angle_deg, stops } => write_linear(angle_deg, stops.iter(), out),
            Self::Radial { center_x, center_y, radius, stops } => {
                write_radial((center_x, center_y), radius, stops.iter(), out);
            }
            Self::Conic { center_x, center_y, start_angle_rad, stops } => {
                write_conic((center_x, center_y), start_angle_rad, stops.iter(), out);
            }
        }
    }
}

/// `background` of a box that has nothing but `fill`. A gradient covers the whole box, also under a
/// translucent border, as on native hosts. CSS starts it inside the border and repeats it there.
pub fn write_background_shorthand(fill: &BackgroundFillView<'_>, out: &mut String) {
    out.push_str("background:");
    fill.write_css(out);
    if !matches!(fill, BackgroundFillView::Solid(_) | BackgroundFillView::WideSolid(_)) {
        out.push_str(" border-box");
    }
    out.push(';');
}

/// The background of a state / `@media` patch: an image takes the place of the color of the node, a
/// color that of its image.
pub fn write_background_decl(fill: &BackgroundFillView<'_>, out: &mut String) {
    if matches!(fill, BackgroundFillView::Solid(_) | BackgroundFillView::WideSolid(_)) {
        out.push_str("background-image:none;background-color:");
        fill.write_css(out);
        out.push(';');
    } else {
        write_background_shorthand(fill, out);
    }
}

impl WriteCss for BoxShadow {
    fn write_css(&self, out: &mut String) {
        let px = |v: f32, out: &mut String| {
            if !v.is_finite() || v == 0.0 {
                out.push('0');
            } else {
                write_f32(out, v);
                out.push_str("px");
            }
        };
        if self.inset {
            out.push_str("inset ");
        }
        px(self.offset_x, out);
        out.push(' ');
        px(self.offset_y, out);
        if self.blur_radius != 0.0 || self.spread_radius != 0.0 {
            out.push(' ');
            px(self.blur_radius.max(0.0), out);
            if self.spread_radius != 0.0 {
                out.push(' ');
                px(self.spread_radius, out);
            }
        }
        out.push(' ');
        ColorRgba::from(self.color).write_css(out);
    }
}

/// Comma-separated `box-shadow` value (`none` when empty).
pub fn write_box_shadows(shadows: impl IntoIterator<Item = BoxShadow>, out: &mut String) {
    let start = out.len();
    for (i, s) in shadows.into_iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        s.write_css(out);
    }
    if out.len() == start {
        out.push_str("none");
    }
}

/// Writes the CSS `transform` property *value* (without `transform:` or `;`) for `tf` into `out`.
/// Returns `true` when at least one geometric transform op was written.
pub fn write_transform_value(tf: &Transform2D, out: &mut String) -> bool {
    const EPS: f32 = 1e-6;
    let or = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
    let (tx, ty, tz) = (or(tf.translate_x, 0.0), or(tf.translate_y, 0.0), or(tf.translate_z, 0.0));
    let (sx, sy) = (or(tf.scale_x, 1.0), or(tf.scale_y, 1.0));
    let (rz, rx, ry) = (or(tf.rotate_deg, 0.0), or(tf.rotate_x, 0.0), or(tf.rotate_y, 0.0));
    let (kx, ky) = (safe_skew_deg(tf.skew_x), safe_skew_deg(tf.skew_y));
    let has_t2 = tx.abs() > EPS || ty.abs() > EPS;
    let has_tz = tz.abs() > EPS;
    let has_s = (sx - 1.0).abs() > EPS || (sy - 1.0).abs() > EPS;
    let has_rz = rz.abs() > EPS;
    let has_rx = rx.abs() > EPS;
    let has_ry = ry.abs() > EPS;
    let has_kx = kx.abs() > EPS;
    let has_ky = ky.abs() > EPS;

    if !(has_t2 || has_tz || has_s || has_rz || has_rx || has_ry || has_kx || has_ky) {
        return false;
    }

    let mut sep = "";
    if tf.has_perspective() {
        out.push_str("perspective(");
        write_px(tf.perspective, out);
        out.push(')');
        sep = " ";
    }
    if has_tz {
        out.push_str(sep);
        out.push_str("translate3d(");
        write_px(tx, out);
        out.push(',');
        write_px(ty, out);
        out.push(',');
        write_px(tz, out);
        out.push(')');
        sep = " ";
    } else if has_t2 {
        out.push_str(sep);
        out.push_str("translate(");
        write_px(tx, out);
        out.push(',');
        write_px(ty, out);
        out.push(')');
        sep = " ";
    }
    if has_s {
        out.push_str(sep);
        out.push_str("scale(");
        write_f32(out, sx);
        if (sx - sy).abs() > EPS {
            out.push(',');
            write_f32(out, sy);
        }
        out.push(')');
        sep = " ";
    }
    for (name, deg) in [("rotate(", rz), ("rotateX(", rx), ("rotateY(", ry), ("skewX(", kx), ("skewY(", ky)] {
        if deg.abs() > EPS {
            out.push_str(sep);
            out.push_str(name);
            write_f32(out, deg);
            out.push_str("deg)");
            sep = " ";
        }
    }
    true
}

fn write_origin_pair(x: f32, y: f32, out: &mut String) {
    let pct = |v: f32| (if v.is_finite() { v } else { 0.5 }).clamp(0.0, 1.0) * 100.0;
    write_f32(out, pct(x));
    out.push_str("% ");
    write_f32(out, pct(y));
    out.push('%');
}

/// Canonical `transform:`, `transform-origin:`, `perspective:`, `perspective-origin:`,
/// `transform-style:`, and `backface-visibility:` declarations of `tf`. With
/// `emit_identity_as_none` (sparse overrides / keyframes), identity ops emit `transform:none;`.
pub fn write_transform_decls(tf: &Transform2D, emit_identity_as_none: bool, out: &mut String) {
    let start = out.len();
    out.push_str("transform:");
    let wrote_ops = write_transform_value(tf, out);
    if wrote_ops {
        out.push(';');
    } else {
        out.truncate(start);
        if emit_identity_as_none {
            out.push_str("transform:none;");
        }
    }

    if !wrote_ops && tf.has_perspective() {
        out.push_str("perspective:");
        write_px(tf.perspective, out);
        out.push(';');
        if tf.has_custom_perspective_origin() {
            out.push_str("perspective-origin:");
            write_origin_pair(tf.perspective_origin_x, tf.perspective_origin_y, out);
            out.push(';');
        }
    }

    if tf.has_custom_origin() {
        out.push_str("transform-origin:");
        write_origin_pair(tf.origin_x, tf.origin_y, out);
        out.push(';');
    }

    if tf.transform_style == TransformStyle::Preserve3d {
        out.push_str("transform-style:preserve-3d;");
    }
    if tf.backface_visibility == BackfaceVisibility::Hidden {
        out.push_str("backface-visibility:hidden;");
    }
}

/// Mask-aware sparse-patch emission for `Transform` rules (`:hover`, `@media`, `@container`),
/// emitting only the CSS properties touched by `written_mask` so state patches (e.g.
/// `.hover(|s| s.rotate_y(180.0))`) never clobber untouched base properties like `preserve-3d`.
pub fn write_transform_patch_decls(tf: &Transform2D, written_mask: &[u32], out: &mut String) {
    use nativeview_store::prop_written;
    let ops_written = prop_written(written_mask, Transform::TRANSLATE_X)
        || prop_written(written_mask, Transform::TRANSLATE_Y)
        || prop_written(written_mask, Transform::TRANSLATE_Z)
        || prop_written(written_mask, Transform::SCALE_X)
        || prop_written(written_mask, Transform::SCALE_Y)
        || prop_written(written_mask, Transform::ROTATE_DEG)
        || prop_written(written_mask, Transform::ROTATE_X)
        || prop_written(written_mask, Transform::ROTATE_Y)
        || prop_written(written_mask, Transform::SKEW_X)
        || prop_written(written_mask, Transform::SKEW_Y);
    let persp_written = prop_written(written_mask, Transform::PERSPECTIVE);

    let mut wrote_ops = false;
    if ops_written {
        let start = out.len();
        out.push_str("transform:");
        wrote_ops = write_transform_value(tf, out);
        if wrote_ops {
            out.push(';');
        } else {
            out.truncate(start);
            out.push_str("transform:none;");
        }
    }

    if persp_written && !wrote_ops {
        if tf.has_perspective() {
            out.push_str("perspective:");
            write_px(tf.perspective, out);
            out.push(';');
        } else {
            out.push_str("perspective:none;");
        }
    }

    if prop_written(written_mask, Transform::PERSPECTIVE_ORIGIN_X)
        || prop_written(written_mask, Transform::PERSPECTIVE_ORIGIN_Y)
    {
        out.push_str("perspective-origin:");
        write_origin_pair(tf.perspective_origin_x, tf.perspective_origin_y, out);
        out.push(';');
    }

    if prop_written(written_mask, Transform::ORIGIN_X)
        || prop_written(written_mask, Transform::ORIGIN_Y)
    {
        out.push_str("transform-origin:");
        write_origin_pair(tf.origin_x, tf.origin_y, out);
        out.push(';');
    }

    if prop_written(written_mask, Transform::TRANSFORM_STYLE) {
        out.push_str(match tf.transform_style {
            TransformStyle::Preserve3d => "transform-style:preserve-3d;",
            TransformStyle::Flat => "transform-style:flat;",
        });
    }

    if prop_written(written_mask, Transform::BACKFACE_VISIBILITY) {
        out.push_str(match tf.backface_visibility {
            BackfaceVisibility::Hidden => "backface-visibility:hidden;",
            BackfaceVisibility::Visible => "backface-visibility:visible;",
        });
    }
}
