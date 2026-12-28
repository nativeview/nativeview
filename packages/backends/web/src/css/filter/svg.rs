//! Functions with no CSS shorthand (`Matrix`, `Dilate`, `Erode`, `DirectionalBlur`, and drop
//! shadows with a `spread`) as SVG filter primitives in an inline `data:` URL, written straight
//! into the CSS value (`<` / `>` percent-encoded, sRGB like the CSS shorthand functions).

use nativeview_abi::num::write_f32;
use nativeview_store::Rgba;
use nativeview_tables::filter::{ColorMatrix, Filter};

/// Largest directional blur kernel radius in pixels (`feConvolveMatrix` order `2r + 1`).
const MAX_KERNEL_RADIUS: i32 = 12;

/// Writes `url("data:…#f")` wrapping the primitives `body` writes.
fn svg_url(out: &mut String, body: impl FnOnce(&mut String)) {
    out.push_str("url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg'%3E%3Cfilter id='f' x='-50%25' y='-50%25' width='200%25' height='200%25' color-interpolation-filters='sRGB'%3E");
    body(out);
    out.push_str("%3C/filter%3E%3C/svg%3E#f\")");
}

fn num(out: &mut String, v: f32) {
    write_f32(out, v);
}

fn color_matrix(out: &mut String, m: &ColorMatrix) {
    out.push_str("%3CfeColorMatrix values='");
    for (k, c) in m.0.iter().enumerate() {
        if k > 0 {
            out.push(' ');
        }
        num(out, *c);
    }
    out.push_str("'/%3E");
}

fn morphology(out: &mut String, input: &str, erode: bool, x: f32, y: f32, result: &str) {
    out.push_str("%3CfeMorphology in='");
    out.push_str(input);
    out.push_str(if erode { "' operator='erode' radius='" } else { "' operator='dilate' radius='" });
    num(out, x);
    out.push(' ');
    num(out, y);
    out.push_str("' result='");
    out.push_str(result);
    out.push_str("'/%3E");
}

/// A Gaussian of deviation `sigma` along `angle_deg`: an axis-aligned `feGaussianBlur` when the
/// angle is a multiple of 90°, else an `feConvolveMatrix` line kernel (radius `<= 12` px).
fn directional_gaussian(out: &mut String, sigma: f32, angle_deg: f32) {
    let (s, c) = angle_deg.to_radians().sin_cos();
    if s.abs() < 1e-4 || c.abs() < 1e-4 {
        out.push_str("%3CfeGaussianBlur stdDeviation='");
        num(out, if c.abs() > 0.5 { sigma } else { 0.0 });
        out.push(' ');
        num(out, if s.abs() > 0.5 { sigma } else { 0.0 });
        out.push_str("'/%3E");
        return;
    }
    let r = ((3.0 * sigma).ceil() as i32).clamp(1, MAX_KERNEL_RADIUS);
    let n = (2 * r + 1) as usize;
    let mut kernel = [0.0f32; (2 * MAX_KERNEL_RADIUS as usize + 1) * (2 * MAX_KERNEL_RADIUS as usize + 1)];
    let mut sum = 0.0;
    for t in -r..=r {
        let w = (-(t * t) as f32 / (2.0 * sigma * sigma)).exp();
        let (kx, ky) = ((t as f32 * c).round() as i32 + r, (t as f32 * s).round() as i32 + r);
        kernel[ky as usize * n + kx as usize] += w;
        sum += w;
    }
    out.push_str("%3CfeConvolveMatrix order='");
    out.push_str(&n.to_string());
    out.push_str("' edgeMode='none' preserveAlpha='false' divisor='");
    num(out, sum);
    out.push_str("' kernelMatrix='");
    for (i, k) in kernel[..n * n].iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        num(out, *k);
    }
    out.push_str("'/%3E");
}

fn flood(out: &mut String, color: Rgba) {
    out.push_str("%3CfeFlood flood-color='rgb(");
    out.push_str(&format!("{},{},{}", color.r(), color.g(), color.b()));
    out.push_str(")' flood-opacity='");
    num(out, f32::from(color.a()) / 255.0);
    out.push_str("'/%3E");
}

/// Whether `f` is written as an SVG `url()` (CSS has no function for it).
pub(super) fn needs_svg(f: &Filter) -> bool {
    match *f {
        Filter::Matrix(_) | Filter::Dilate { .. } | Filter::Erode { .. } | Filter::DirectionalBlur { .. } => true,
        Filter::DropShadow { spread, .. } => spread != 0.0,
        _ => false,
    }
}

/// Writes `f`, for which [`needs_svg`] holds, as an SVG filter URL.
pub(super) fn write_svg_function(f: &Filter, out: &mut String) {
    match *f {
        Filter::Matrix(m) => svg_url(out, |o| color_matrix(o, &m)),
        Filter::Dilate { x, y } => svg_url(out, |o| morphology(o, "SourceGraphic", false, x, y, "m")),
        Filter::Erode { x, y } => svg_url(out, |o| morphology(o, "SourceGraphic", true, x, y, "m")),
        Filter::DirectionalBlur { angle, blur } => svg_url(out, |o| directional_gaussian(o, blur, angle)),
        Filter::DropShadow { x, y, blur, spread, color } => svg_url(out, |o| {
            morphology(o, "SourceAlpha", spread < 0.0, spread.abs(), spread.abs(), "m");
            o.push_str("%3CfeGaussianBlur in='m' stdDeviation='");
            num(o, blur);
            o.push_str("' result='b'/%3E%3CfeOffset in='b' dx='");
            num(o, x);
            o.push_str("' dy='");
            num(o, y);
            o.push_str("' result='o'/%3E");
            flood(o, color);
            o.push_str("%3CfeComposite in2='o' operator='in' result='s'/%3E%3CfeMerge%3E%3CfeMergeNode in='s'/%3E%3CfeMergeNode in='SourceGraphic'/%3E%3C/feMerge%3E");
        }),
        _ => debug_assert!(false, "{f:?} is a CSS function"),
    }
}
