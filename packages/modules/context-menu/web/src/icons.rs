//! Icon color unpacking (`Rgba` -> CSS `rgba(r, g, b, a)`) and compact inline SVG icon rendering
//! for Web context-menu actions and submenus (`Monochrome`, `Hierarchical`, `Multicolor`).

use nativeview_backend_web::html::write_attr;
use nativeview_context_menu::MenuIconRenderingMode;
use nativeview_store::Rgba;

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

/// Unpacks an engine `Rgba` word with its alpha scaled by `alpha_scale` (for hierarchical tinted
/// backdrops).
#[must_use]
pub fn unpack_rgba_scaled_alpha_css(packed: u32, alpha_scale: f32) -> String {
    let c = Rgba(packed);
    let a = format_css_alpha((f32::from(c.a()) / 255.0) * alpha_scale);
    format!("rgba({}, {}, {}, {a})", c.r(), c.g(), c.b())
}

/// Returns the `data-icon-rendering` token for `mode`.
#[inline]
#[must_use]
pub const fn icon_rendering_attr(mode: MenuIconRenderingMode) -> &'static str {
    match mode {
        MenuIconRenderingMode::Automatic => "automatic",
        MenuIconRenderingMode::Monochrome => "monochrome",
        MenuIconRenderingMode::Hierarchical => "hierarchical",
        MenuIconRenderingMode::Multicolor => "multicolor",
    }
}

fn svg_inner_for_icon(name: &str, hierarchical: bool) -> &'static str {
    match name {
        "pin" | "pin.fill" => {
            if hierarchical || name.ends_with(".fill") {
                "<path d=\"M5.5 2.5h5l-.8 4.2 1.8 1.8v1H4.5v-1l1.8-1.8z\" fill=\"currentColor\" fill-opacity=\"0.25\"/><path d=\"M5.5 2.5h5l-.8 4.2 1.8 1.8v1H4.5v-1l1.8-1.8zM8 9.5V14\"/>"
            } else {
                "<path d=\"M5.5 2.5h5l-.8 4.2 1.8 1.8v1H4.5v-1l1.8-1.8zM8 9.5V14\"/>"
            }
        }
        "doc.on.doc" | "doc.on.doc.fill" | "copy" => {
            if hierarchical {
                "<rect x=\"5.5\" y=\"4.5\" width=\"7\" height=\"9\" rx=\"1.5\" fill=\"currentColor\" fill-opacity=\"0.22\"/><rect x=\"5.5\" y=\"4.5\" width=\"7\" height=\"9\" rx=\"1.5\"/><path d=\"M10.5 4.5V3a1.5 1.5 0 0 0-1.5-1.5H4A1.5 1.5 0 0 0 2.5 3v7.5A1.5 1.5 0 0 0 4 12h1.5\"/>"
            } else {
                "<rect x=\"5.5\" y=\"4.5\" width=\"7\" height=\"9\" rx=\"1.5\"/><path d=\"M10.5 4.5V3a1.5 1.5 0 0 0-1.5-1.5H4A1.5 1.5 0 0 0 2.5 3v7.5A1.5 1.5 0 0 0 4 12h1.5\"/>"
            }
        }
        "square.and.arrow.up" | "share" => {
            if hierarchical {
                "<rect x=\"3\" y=\"6.5\" width=\"10\" height=\"7\" rx=\"1.5\" fill=\"currentColor\" fill-opacity=\"0.2\" stroke=\"none\"/><path d=\"M5.5 6.5H4A1.5 1.5 0 0 0 2.5 8v4.5A1.5 1.5 0 0 0 4 14h8a1.5 1.5 0 0 0 1.5-1.5V8A1.5 1.5 0 0 0 12 6.5h-1.5\"/><path d=\"M8 10V2.5M5.5 5 8 2.5 10.5 5\"/>"
            } else {
                "<path d=\"M5.5 6.5H4A1.5 1.5 0 0 0 2.5 8v4.5A1.5 1.5 0 0 0 4 14h8a1.5 1.5 0 0 0 1.5-1.5V8A1.5 1.5 0 0 0 12 6.5h-1.5\"/><path d=\"M8 10V2.5M5.5 5 8 2.5 10.5 5\"/>"
            }
        }
        "list.bullet" | "list" => {
            "<circle cx=\"3.5\" cy=\"4.5\" r=\"1\" fill=\"currentColor\" stroke=\"none\"/><circle cx=\"3.5\" cy=\"8\" r=\"1\" fill=\"currentColor\" stroke=\"none\"/><circle cx=\"3.5\" cy=\"11.5\" r=\"1\" fill=\"currentColor\" stroke=\"none\"/><path d=\"M6.5 4.5h7M6.5 8h7M6.5 11.5h7\"/>"
        }
        "link" => {
            "<path d=\"M6.5 9.5 9.5 6.5\"/><path d=\"M7 11.5 5.5 13a2.5 2.5 0 0 1-3.5-3.5L3.5 8\"/><path d=\"M9 4.5 10.5 3A2.5 2.5 0 0 1 14 6.5L12.5 8\"/>"
        }
        "doc.text" | "doc" => {
            if hierarchical {
                "<path d=\"M4 2h5.5L13 5.5V13a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z\" fill=\"currentColor\" fill-opacity=\"0.2\"/><path d=\"M9 2v3.5h3.5M5.5 8.5h5M5.5 11h3.5\"/>"
            } else {
                "<path d=\"M4 2h5.5L13 5.5V13a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z\"/><path d=\"M9 2v3.5h3.5M5.5 8.5h5M5.5 11h3.5\"/>"
            }
        }
        "clock" | "clock.fill" => {
            if hierarchical {
                "<circle cx=\"8\" cy=\"8\" r=\"5.5\" fill=\"currentColor\" fill-opacity=\"0.18\"/><path d=\"M8 5v3.2l2.2 1.3\"/>"
            } else {
                "<circle cx=\"8\" cy=\"8\" r=\"5.5\"/><path d=\"M8 5v3.2l2.2 1.3\"/>"
            }
        }
        "trash" | "trash.fill" => {
            "<path d=\"M3 4.5h10M6 4.5V3a1 1 0 0 1 1-1h2a1 1 0 0 1 1 1v1.5M4.5 4.5l.6 8.2a1 1 0 0 0 1 .8h3.8a1 1 0 0 0 1-.8l.6-8.2\"/>"
        }
        "star" | "star.fill" => {
            "<path d=\"m8 2 1.8 3.7 4 .6-2.9 2.8.7 4-3.6-1.9-3.6 1.9.7-4-2.9-2.8 4-.6z\" fill=\"currentColor\" fill-opacity=\"0.22\"/>"
        }
        "heart" | "heart.fill" => {
            "<path d=\"M8 13.5 3.2 8.7a3.2 3.2 0 0 1 4.5-4.5L8 4.5l.3-.3a3.2 3.2 0 0 1 4.5 4.5z\" fill=\"currentColor\" fill-opacity=\"0.22\"/>"
        }
        "checkmark" | "checkmark.circle" => {
            "<circle cx=\"8\" cy=\"8\" r=\"5.5\" fill=\"currentColor\" fill-opacity=\"0.16\"/><path d=\"M5.3 8.2 7.2 10l3.5-3.8\"/>"
        }
        "plus" | "plus.circle" => "<path d=\"M8 3v10M3 8h10\"/>",
        "pencil" => "<path d=\"M3 13l1-3.5L11.2 2.3a1.2 1.2 0 0 1 1.7 1.7L5.7 11.2z\"/>",
        "folder" | "folder.fill" => {
            "<path d=\"M2.5 4.5A1.5 1.5 0 0 1 4 3h2.3l1.4 1.5H12A1.5 1.5 0 0 1 13.5 6v6A1.5 1.5 0 0 1 12 13.5H4A1.5 1.5 0 0 1 2.5 12z\" fill=\"currentColor\" fill-opacity=\"0.18\"/>"
        }
        _ => {
            if hierarchical {
                "<circle cx=\"8\" cy=\"8\" r=\"4.5\" fill=\"currentColor\" fill-opacity=\"0.22\"/><circle cx=\"8\" cy=\"8\" r=\"2\" fill=\"currentColor\" stroke=\"none\"/>"
            } else {
                "<circle cx=\"8\" cy=\"8\" r=\"4.5\"/><circle cx=\"8\" cy=\"8\" r=\"1.5\" fill=\"currentColor\" stroke=\"none\"/>"
            }
        }
    }
}

/// Renders `<span class="nv-cm-icon" ...><svg ...></svg></span>` for a menu action or submenu.
pub fn render_icon_html(
    icon: &str,
    icon_color: Option<u32>,
    icon_rendering: MenuIconRenderingMode,
    out: &mut String,
) {
    out.push_str("<span class=\"nv-cm-icon\" aria-hidden=\"true\"");
    write_attr("data-icon", icon, out);
    write_attr("data-icon-rendering", icon_rendering_attr(icon_rendering), out);
    if let Some(packed) = icon_color {
        let color_css = unpack_rgba_css(packed);
        let style = match icon_rendering {
            MenuIconRenderingMode::Hierarchical => {
                let bg = unpack_rgba_scaled_alpha_css(packed, 0.14);
                format!("color:{color_css};background:{bg};")
            }
            MenuIconRenderingMode::Multicolor => {
                format!("color:{color_css};filter:saturate(1.25);")
            }
            MenuIconRenderingMode::Automatic | MenuIconRenderingMode::Monochrome => {
                format!("color:{color_css};")
            }
        };
        write_attr("style", &style, out);
    }
    out.push_str(
        "><svg viewBox=\"0 0 16 16\" width=\"16\" height=\"16\" fill=\"none\" \
         stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" \
         stroke-linejoin=\"round\">",
    );
    out.push_str(svg_inner_for_icon(
        icon,
        icon_rendering == MenuIconRenderingMode::Hierarchical,
    ));
    out.push_str("</svg></span>");
}
