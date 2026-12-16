//! Browser `wasm32` surface lifecycle, controllers, pairing, popups, snapshots, and SSR bindings.

#[cfg(target_arch = "wasm32")]
pub mod api;
pub mod color_scheme;
#[cfg(target_arch = "wasm32")]
pub mod controller;
pub mod device_tier;
#[cfg(target_arch = "wasm32")]
pub mod drag;
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub mod hotreload;
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub mod pair;
#[cfg(all(target_arch = "wasm32", feature = "multi-window"))]
pub mod popup;
#[cfg(target_arch = "wasm32")]
pub(crate) mod registry;
pub mod safe_area;
#[cfg(target_arch = "wasm32")]
pub mod snapshot;
#[cfg(all(target_arch = "wasm32", feature = "ssr"))]
pub mod ssr;
#[cfg(target_arch = "wasm32")]
pub(crate) mod view_host;
#[cfg(target_arch = "wasm32")]
pub mod wake;

/// Resolves an element's solid sRGB background through the browser's CSS cascade.
#[cfg(all(target_arch = "wasm32", feature = "computed-style"))]
pub fn computed_srgb_background(element: &web_sys::Element) -> Option<nativeview_store::Rgba> {
    use nativeview_style_syntax::{CssColorExpr, parse_color_expr};

    let style = web_sys::window()?.get_computed_style(element).ok()??;
    let color = style.get_property_value("background-color").ok()?;
    let CssColorExpr::Rgb { r, g, b, alpha } = parse_color_expr(&color).ok()? else {
        return None;
    };
    Some(nativeview_store::Rgba::new(
        r.round() as u8,
        g.round() as u8,
        b.round() as u8,
        (alpha.unwrap_or(1.0) * 255.0).round() as u8,
    ))
}
