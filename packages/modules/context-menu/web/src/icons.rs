//! Inline SVG icons of Web menu rows, drawn from the shared [`nativeview_context_menu::icons`]
//! pictures.

use nativeview_backend_web::html::write_attr;
use nativeview_context_menu::icons::menu_icon;
use nativeview_store::Rgba;
use nativeview_svg::SvgPicture;

fn format_css_alpha(alpha: f32) -> String {
    let clamped = alpha.clamp(0.0, 1.0);
    if clamped <= 0.0005 {
        return "0".to_owned();
    }
    if clamped >= 0.9995 {
        return "1".to_owned();
    }
    let s = format!("{clamped:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Unpacks an engine `Rgba` word (`r | g << 8 | b << 16 | a << 24`) into CSS `rgba(r, g, b, a)`.
#[must_use]
pub fn unpack_rgba_css(packed: u32) -> String {
    let c = Rgba(packed);
    let a = format_css_alpha(f32::from(c.a()) / 255.0);
    format!("rgba({}, {}, {}, {a})", c.r(), c.g(), c.b())
}

/// Writes `<span class="{class}"><svg>…</svg></span>`; the picture draws in `currentColor`.
pub(crate) fn write_glyph(class: &str, picture: Option<&SvgPicture>, color: Option<u32>, out: &mut String) {
    out.push_str("<span aria-hidden=\"true\"");
    write_attr("class", class, out);
    if let Some(packed) = color {
        write_attr("style", &format!("color:{};", unpack_rgba_css(packed)), out);
    }
    out.push('>');
    if let Some(picture) = picture {
        out.push_str("<svg viewBox=\"");
        picture.write_view_box_into(out);
        out.push_str("\">");
        picture.write_svg_children_current_color_into(out);
        out.push_str("</svg>");
    }
    out.push_str("</span>");
}

/// Writes the icon cell of a menu row. An unknown icon name leaves the cell empty so labels stay
/// aligned.
pub fn render_icon_html(icon: &str, icon_color: Option<u32>, out: &mut String) {
    write_glyph("nv-cm-icon", menu_icon(icon).as_ref(), icon_color, out);
}
