//! Compact numeric, color, XML attribute, and geometric path formatting helpers.

use nativeview_abi::ColorRgba;
use nativeview_engine::shape::{PathVerb, emit_box_shape};
use nativeview_engine::LayoutRect;
use nativeview_tables::shape::{BoxShape, CornerKind, CornerSpec};
use nativeview_tables::tables::CornerCurve;

use super::defs::DefId;

/// Maximum absolute coordinate emitted into path and geometry attributes.
pub(crate) const MAX_COORD_ABS: f32 = 1e6;

#[inline]
pub(crate) const fn fill_rule_str(shape: &BoxShape) -> &'static str {
    match shape.fill_rule() {
        nativeview_tables::ShapeFillRule::NonZero => "nonzero",
        nativeview_tables::ShapeFillRule::EvenOdd => "evenodd",
    }
}

/// Writes ` name="url(#id)"`.
pub(crate) fn write_ref_attr(out: &mut String, prefix: &str, name: &str, id: DefId) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    id.write_url(prefix, out);
    out.push('"');
}

/// Opens a `<g>` whose `name` attribute (`clip-path`, `mask`) refers to `id`.
pub(crate) fn open_ref_group(out: &mut String, prefix: &str, name: &str, id: DefId) {
    out.push_str("<g");
    write_ref_attr(out, prefix, name, id);
    out.push('>');
}

/// The box with one uniform corner `radius` as a [`BoxShape`].
pub(crate) fn rrect_shape(radius: f32, curve: CornerCurve) -> BoxShape {
    let kind = if curve == CornerCurve::Continuous { CornerKind::Squircle } else { CornerKind::Round };
    BoxShape::Rect { corners: [CornerSpec::new(radius, kind); 4] }
}

/// Sanitizes a coordinate to a finite value within `[-MAX_COORD_ABS, MAX_COORD_ABS]`.
#[inline]
pub(crate) fn sanitize_coord(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-MAX_COORD_ABS, MAX_COORD_ABS)
    } else {
        0.0
    }
}

pub(crate) use nativeview_abi::finite_non_neg_f32 as safe_radius;

/// Writes `v` rounded to at most 3 fractional digits without trailing zeros or `-0`.
#[inline]
pub(crate) fn write_num(out: &mut String, v: f32) {
    nativeview_abi::num::write_f32(out, sanitize_coord(v));
}

pub(super) fn write_fixed(out: &mut String, v: f32, places: u8) {
    let mut buffer = [0; 24];
    let value = nativeview_abi::num::format_f64_fixed(&mut buffer, f64::from(v), places);
    out.push_str(value.trim_end_matches('0').trim_end_matches('.'));
}

#[inline]
pub(crate) fn write_alpha(out: &mut String, a: f32) {
    write_fixed(out, nativeview_abi::num::finite_or_f32(a, 1.0).clamp(0.0, 1.0), 4);
}

#[inline]
pub(crate) fn write_font_coord(out: &mut String, v: f32) {
    write_fixed(out, sanitize_coord(v), 1);
}

/// XML 1.0 Char production, including its two excluded BMP noncharacters.
pub(crate) fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
}

/// Trusted plugin markup can contain user text from the module's own escaping routine.
/// Remove XML-forbidden characters in-place, touching only the appended fragment.
pub(crate) fn write_fragment(out: &mut String, write: impl FnOnce(&mut String)) {
    let start = out.len();
    write(out);
    let Some(first_bad) = out.get(start..).and_then(|t| t.char_indices().find_map(|(i, c)| (!xml_char(c)).then_some(i))) else {
        return;
    };
    // SAFETY: `start` and `first_bad` are UTF-8 char boundaries; we copy complete valid UTF-8
    // characters within `&mut vec[start..]` (`write_pos <= read`) and truncate at `start + write_pos`.
    let vec = unsafe { out.as_mut_vec() };
    let slice = &mut vec[start..];
    let (mut read, mut write_pos) = (first_bad, first_bad);
    while read < slice.len() {
        let b0 = slice[read];
        let len = (if b0 < 0x80 { 1usize } else if b0 < 0xE0 { 2 } else if b0 < 0xF0 { 3 } else { 4 }).min(slice.len() - read);
        if core::str::from_utf8(&slice[read..read + len]).ok().and_then(|s| s.chars().next()).is_some_and(xml_char) {
            if write_pos != read { slice.copy_within(read..read + len, write_pos); }
            write_pos += len;
        }
        read += len;
    }
    vec.truncate(start + write_pos);
}

#[inline]
pub(crate) fn sanitize_rect(r: LayoutRect) -> LayoutRect {
    // A visible span can be twice the coordinate limit. Preserve in-range lengths to
    // avoid rounding away a subpixel width at a distant origin.
    let axis = |start: f32, length: f32| {
        let lo = sanitize_coord(start);
        let end = start + length;
        let hi = end.clamp(-MAX_COORD_ABS, MAX_COORD_ABS);
        let span = if lo == start && hi == end { length } else { hi - lo };
        (lo, span.max(0.0))
    };
    let (x, width) = axis(r.x, r.width);
    let (y, height) = axis(r.y, r.height);
    LayoutRect { x, y, width, height }
}

pub(crate) fn write_rect_attrs(out: &mut String, r: LayoutRect) {
    write_region(out, sanitize_rect(r));
}

/// Filter bounds already include clamped source coordinates, padding on both sides
/// and a possible rotation. Clamping the extent again can cut off the entire source.
pub(super) fn write_region(out: &mut String, r: LayoutRect) {
    write_values(out, [(" x", r.x), (" y", r.y), (" width", r.width), (" height", r.height)]);
}

pub(super) fn write_values(out: &mut String, attrs: impl IntoIterator<Item = (&'static str, f32)>) {
    for (name, value) in attrs {
        out.push_str(name);
        out.push_str("=\"");
        nativeview_abi::num::write_f32(out, value);
        out.push('"');
    }
}

pub(crate) fn viewport_edge(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v.clamp(0.001, MAX_COORD_ABS) } else { 1.0 }
}

/// Writes a small scale factor (e.g. `font_size / units_per_em`) with up to 7 fractional digits,
/// trimming trailing zeros so `units_per_em = 2048` scales stay exact across wide viewports.
#[inline]
pub(crate) fn write_scale(out: &mut String, v: f32) {
    let scaled = (f64::from(sanitize_coord(v)) * 10_000_000.0).round() as i64;
    let magnitude = scaled.unsigned_abs();
    if scaled < 0 { out.push('-'); }
    nativeview_abi::num::write_u64(out, magnitude / 10_000_000);
    let frac = magnitude % 10_000_000;
    if frac != 0 {
        // A leading 1 pads the seven decimal places, then drops out of the slice.
        let mut buf = [0; 10];
        let padded = nativeview_abi::num::format_u32_ascii(10_000_000 + frac as u32, &mut buf);
        out.push('.');
        out.push_str(padded[1..].trim_end_matches('0'));
    }
}

pub(crate) use nativeview_abi::write_hex_rgb;

pub(super) fn write_paint(out: &mut String, color: ColorRgba, paint: &str, opacity: &str) {
    out.push_str(paint);
    write_hex_rgb(out, color);
    out.push('"');
    if color.a < 255 {
        out.push_str(opacity);
        write_alpha(out, f32::from(color.a) / 255.0);
        out.push('"');
    }
}

pub(crate) fn write_fill_attrs(out: &mut String, color: ColorRgba) {
    write_paint(out, color, " fill=\"", " fill-opacity=\"");
}

pub(crate) fn write_stroke_attrs(out: &mut String, color: ColorRgba) {
    write_paint(out, color, " stroke=\"", " stroke-opacity=\"");
}

pub(super) fn write_position(out: &mut String, x: f32, y: f32) {
    nativeview_abi::num::write_f32(out, x);
    out.push(' ');
    nativeview_abi::num::write_f32(out, y);
}

pub(super) fn write_pair(out: &mut String, x: f32, y: f32) {
    write_position(out, sanitize_coord(x), sanitize_coord(y));
}

/// Formats one [`PathVerb`] into an SVG `d="..."` buffer.
#[inline]
pub(crate) fn write_path_verb(out: &mut String, verb: PathVerb, first: &mut bool) {
    if !*first {
        out.push(' ');
    }
    *first = false;
    match verb {
        PathVerb::MoveTo(x, y) | PathVerb::LineTo(x, y) => {
            out.push(if matches!(verb, PathVerb::MoveTo(..)) { 'M' } else { 'L' });
            write_pair(out, x, y);
        }
        PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
            out.push('C');
            write_pair(out, c1x, c1y);
            out.push(' ');
            write_pair(out, c2x, c2y);
            out.push(' ');
            write_pair(out, x, y);
        }
        PathVerb::Close => out.push('Z'),
    }
}

/// Appends a closed axis-aligned rectangle subpath (`M l t H r V b H l Z`) to `out`.
#[inline]
pub(crate) fn write_rect_subpath(out: &mut String, l: f32, t: f32, r: f32, b: f32, first: &mut bool) {
    if !*first {
        out.push(' ');
    }
    *first = false;
    out.push('M');
    write_pair(out, l, t);
    out.push('H');
    write_num(out, r);
    out.push('V');
    write_num(out, b);
    out.push('H');
    write_num(out, l);
    out.push('Z');
}

/// Appends a closed circular or G2 continuous (squircle) rounded-rectangle subpath to `out`.
pub(crate) fn write_rrect_subpath(
    out: &mut String,
    rect: LayoutRect,
    radius: f32,
    curve: CornerCurve,
    first: &mut bool,
) {
    if !rect.is_finite_non_empty() { return; }
    let r = safe_radius(radius).min(rect.width * 0.5).min(rect.height * 0.5);
    if r <= 0.01 {
        write_rect_subpath(out, rect.x, rect.y, rect.x + rect.width, rect.y + rect.height, first);
        return;
    }
    write_box_shape_subpath(out, rect, &rrect_shape(r, curve), 0.0, first);
}

pub(super) type Point = (f32, f32);

/// Allow for accumulated rounding in relative path coordinates and layout translation.
pub(super) fn roundoff((x, y): Point) -> f32 { x.abs().max(y.abs()) * (4. * f32::EPSILON) }

fn split([start, c1, c2, end]: [Point; 4], t: f32) -> [[Point; 4]; 2] {
    let at = |a: Point, b: Point| (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
    let (a, m, d) = (at(start, c1), at(c1, c2), at(c2, end));
    let (a2, d2) = (at(a, m), at(m, d));
    let center = at(a2, d2);
    [[start, a, a2, center], [center, d2, d, end]]
}

/// Partition at every change of normal quadrant before flattening. For each
/// derivative a*t² + 2*b*t + c, use the product of roots for the smaller root.
/// The same formula gives the single linear root when a = 0.
fn monotone(mut curve: [Point; 4], mut emit: impl FnMut([Point; 4])) {
    let mut cuts = [0.; 4];
    let mut n = 0;
    for axis in [curve.map(|p| p.0), curve.map(|p| p.1)] {
        let [p, u, v, q] = axis.map(f64::from);
        let (a, b, c) = (q - p + 3. * (u - v), p - 2. * u + v, u - p);
        let disc = b * b - a * c;
        if disc < 0. { continue; }
        let r = -b - disc.sqrt().copysign(b);
        for t in [(r / a) as f32, (c / r) as f32] {
            if t > 0. && t < 1. { cuts[n] = t; n += 1; }
        }
    }
    cuts[..n].sort_unstable_by(f32::total_cmp);
    let mut prev = 0.;
    for &t in &cuts[..n] {
        if t - prev <= f32::EPSILON { continue; }
        let [piece, rest] = split(curve, (t - prev) / (1. - prev));
        emit(piece);
        curve = rest;
        prev = t;
    }
    emit(curve);
}

/// The control hull bounds the distance from the finite chord, including
/// coincident endpoints and collinear reversals. Work in layout pixels before
/// scaling by the pen. Six bisections bound output to 64 pieces per cubic.
fn subdivide(points: [Point; 4], depth: u8, emit: &mut impl FnMut([Point; 4])) {
    let [(x, y), a, b, (u, v)] = points;
    let (dx, dy) = (u - x, v - y);
    let len2 = dx * dx + dy * dy;
    let deviation = |p: Point| {
        let (x, y) = (p.0 - x, p.1 - y);
        let t = if len2 > 0.0 { ((x * dx + y * dy) / len2).clamp(0., 1.) } else { 0. };
        (x - t * dx).hypot(y - t * dy)
    };
    if depth > 0 && deviation(a).max(deviation(b)) > 0.04 {
        for half in split(points, 0.5) { subdivide(half, depth - 1, emit); }
    } else {
        emit(points);
    }
}

#[derive(Default)]
struct CachedContour {
    rect: LayoutRect,
    shape: BoxShape,
    inset: f32,
    verbs: Vec<PathVerb>,
    facing: std::sync::OnceLock<Vec<super::sides::Edge>>,
}

/// Replay path and polygon verbs and lazy pen classifications across exports.
/// Shape (including the fill rule), layout, and inset determine the contour.
#[derive(Default)]
pub(super) struct ContourCache {
    slots: Vec<CachedContour>,
    used: usize,
}

impl ContourCache {
    pub fn rewind(&mut self) {
        self.slots.truncate(self.used);
        self.used = 0;
    }

    pub fn contour<'a>(&'a mut self, rect: LayoutRect, shape: &'a BoxShape, inset: f32) -> Contour<'a> {
        let mut path = Contour::new(rect, shape, inset);
        if matches!(shape, BoxShape::Path(_) | BoxShape::RoundedPolygon(_)) {
            // The outer clip, the dashed centerline and the inner edge can have distinct offsets.
            let matches = |p: &CachedContour| p.rect == rect && p.inset == inset && &p.shape == shape;
            if !self.slots[..self.used].last().is_some_and(matches) {
                if self.used == self.slots.len() { self.slots.push(Default::default()); }
                self.used += 1;
            }
            let slot = &mut self.slots[self.used - 1];
            if !matches(slot) {
                (slot.rect, slot.shape, slot.inset) = (rect, shape.clone(), inset);
                slot.verbs.clear();
                slot.facing.take();
                path.emit(|v| slot.verbs.push(v));
            }
            path.cached = Some(slot);
        }
        path
    }
}

/// One source of engine geometry for bounds, clips and strokes.
#[derive(Clone, Copy)]
pub(super) struct Contour<'a> {
    pub rect: LayoutRect,
    pub shape: &'a BoxShape,
    inset: f32,
    cached: Option<&'a CachedContour>,
}

impl<'a> Contour<'a> {
    pub fn new(rect: LayoutRect, shape: &'a BoxShape, inset: f32) -> Self {
        Self { rect, shape, inset, cached: None }
    }

    pub fn emit(self, emit: impl FnMut(PathVerb)) {
        let r = self.rect;
        if let Some(cached) = self.cached {
            cached.verbs.iter().copied().for_each(emit);
        } else {
            emit_box_shape(self.shape, r.x, r.y, r.width, r.height, self.inset, emit);
        }
    }

    /// Share the adaptive chords across the pen clip, winding probes and dash
    /// measurement. Keep the control polygons too, for the arc-length upper bound.
    pub fn pieces(self, mut visit: impl FnMut(PathVerb, [Point; 4])) {
        let (mut start, mut cur) = ((0., 0.), (0., 0.));
        let mut snap = 0_f32;
        self.emit(|v| {
            // Snap the authored endpoint before subdivision. Otherwise the tiny
            // closing chord gets its own normal and can even cross the first chord.
            let mut endpoint = |p: Point| {
                snap = snap.max(roundoff(p));
                if (start.0 - p.0).hypot(start.1 - p.1) < snap { start } else { p }
            };
            let end = match v {
                PathVerb::MoveTo(x, y) => { start = (x, y); cur = start; snap = roundoff(start).max(1e-4); start }
                PathVerb::LineTo(x, y) => endpoint((x, y)),
                PathVerb::Close => start,
                PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                    let end = endpoint((x, y));
                    monotone([cur, (c1x, c1y), (c2x, c2y), end], |curve| subdivide(curve, 6, &mut |p| {
                        visit(PathVerb::LineTo(p[3].0, p[3].1), p);
                    }));
                    cur = end;
                    return;
                }
            };
            let v = if matches!(v, PathVerb::LineTo(..)) { PathVerb::LineTo(end.0, end.1) } else { v };
            visit(v, [cur, cur, end, end]);
            cur = end;
        });
    }

    pub fn facing(self) -> Option<&'a std::sync::OnceLock<Vec<super::sides::Edge>>> {
        self.cached.map(|p| &p.facing)
    }

    pub fn write(self, out: &mut String, first: &mut bool) -> bool {
        let mark = out.len();
        self.emit(|verb| write_path_verb(out, verb, first));
        out.len() > mark
    }

    /// The control-point hull in layout space. Only the serialized geometry is clipped.
    pub fn bounds(self) -> Option<LayoutRect> {
        let (mut min_x, mut min_y, mut max_x, mut max_y) =
            (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        let mut push = |x: f32, y: f32| {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        };
        self.emit(|verb| match verb {
            PathVerb::MoveTo(x, y) | PathVerb::LineTo(x, y) => push(x, y),
            PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                push(c1x, c1y);
                push(c2x, c2y);
                push(x, y);
            }
            PathVerb::Close => {}
        });
        min_x.is_finite().then_some(LayoutRect {
            x: min_x,
            y: min_y,
            width: (max_x - min_x).max(0.0),
            height: (max_y - min_y).max(0.0),
        })
    }
}

pub(crate) fn write_box_shape_subpath(out: &mut String, rect: LayoutRect, shape: &BoxShape, inset: f32, first: &mut bool) -> bool {
    Contour::new(rect, shape, inset).write(out, first)
}

/// Writes `<rect ...` or `<path d="..."` opening for a rounded rect (caller finishes with attrs
/// and `/>`). Uses `<rect>` for circular corners and `<path>` for G2 continuous squircles.
pub(crate) fn write_rrect_element_open(
    out: &mut String,
    rect: LayoutRect,
    radius: f32,
    curve: CornerCurve,
) {
    let r = safe_radius(radius).min(rect.width * 0.5).min(rect.height * 0.5);
    if curve == CornerCurve::Continuous && r > 0.01 {
        out.push_str("<path d=\"");
        let mut first = true;
        write_rrect_subpath(out, rect, r, CornerCurve::Continuous, &mut first);
        out.push('"');
    } else {
        out.push_str("<rect");
        write_rect_attrs(out, rect);
        if r > 0.01 {
            out.push_str(" rx=\"");
            write_num(out, r);
            out.push('"');
        }
    }
}

/// Writes a 2D affine transform attribute (`transform="..."`) when non-identity.
pub(crate) fn write_transform_attr(out: &mut String, m: [f32; 6]) {
    if !m.iter().all(|v| v.is_finite()) {
        return;
    }
    let [a, b, c, d, tx, ty] = m;
    let is_translate = [a, b, c, d] == [1., 0., 0., 1.];
    if is_translate && tx.abs() < 5e-4 && ty.abs() < 5e-4 {
        return;
    }
    if is_translate {
        out.push_str(" transform=\"translate(");
    } else {
        out.push_str(" transform=\"matrix(");
        for v in [a, b, c, d] {
            write_scale(out, v);
            out.push(' ');
        }
    }
    write_pair(out, tx, ty);
    out.push_str(")\"");
}

/// Assembles the standalone `<svg ...><style>...</style><defs>...</defs><rect .../>...</svg>`
/// envelope from staged `defs` and `body` buffers into `out`.
pub(crate) fn write_vector_document_envelope(
    width: f32,
    height: f32,
    clear_color: Option<ColorRgba>,
    xml_declaration: bool,
    defs: &str,
    write_body: impl FnOnce(&mut String),
    out: &mut String,
) {
    let w = viewport_edge(width);
    let h = viewport_edge(height);
    if xml_declaration {
        out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    }
    out.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"");
    write_num(out, w);
    out.push_str("\" height=\"");
    write_num(out, h);
    out.push_str("\" viewBox=\"0 0 ");
    write_num(out, w);
    out.push(' ');
    write_num(out, h);
    // Surface matrices already contain their pivot. Scope CSS to the graphical leaves.
    out.push_str(r#"" class="nv-export"><style>:where(svg.nv-export :is(path,rect,circle,ellipse,line,polygon,polyline,image,use,text):not([transform],[transform-origin])){transform-box:fill-box;transform-origin:center}</style>"#);
    if !defs.is_empty() {
        out.push_str("<defs>");
        out.push_str(defs);
        out.push_str("</defs>");
    }
    if let Some(bg) = clear_color
        && bg.a > 0
    {
        out.push_str("<rect width=\"");
        write_num(out, w);
        out.push_str("\" height=\"");
        write_num(out, h);
        out.push('"');
        write_fill_attrs(out, bg);
        out.push_str("/>");
    }
    write_body(out);
    out.push_str("</svg>");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_fragment_compacts_only_appended_tail_in_place() {
        // Put a forbidden char in the prefix to prove `write_fragment` never rescans or mutates
        // `out[..start]`, while stripping every XML-forbidden char from the newly appended tail.
        let mut out = String::from("<prefix>\x01é</prefix>");
        write_fragment(&mut out, |s| {
            s.push_str("<g>a\0b\x1fcé\u{fffe}سلام\u{ffff}🎉d</g>");
        });
        assert_eq!(out, "<prefix>\x01é</prefix><g>abcéسلام🎉d</g>");
    }

    #[test]
    fn path_classification_is_retained_across_replay_and_invalidated_by_bounds_or_commands() {
        let mut cache = ContourCache::default();
        let rect = LayoutRect { x: 0., y: 0., width: 100., height: 100. };
        let path = BoxShape::from_svg_path("M0 0L100 100V0L0 100Z");
        let slot = cache.contour(rect, &path, 0.).facing().expect("path classification cache");
        assert!(slot.set(Vec::new()).is_ok());
        cache.rewind();
        assert!(cache.contour(rect, &path, 0.).facing().unwrap().get().is_some());
        for (bounds, shape) in [
            (LayoutRect { width: 80., ..rect }, path),
            (LayoutRect { width: 80., ..rect }, BoxShape::from_svg_path("M0 0L100 90V0L0 100Z")),
        ] {
            cache.rewind();
            let slot = cache.contour(bounds, &shape, 0.).facing().unwrap();
            assert!(slot.get().is_none());
            assert!(slot.set(Vec::new()).is_ok());
        }
    }
}
