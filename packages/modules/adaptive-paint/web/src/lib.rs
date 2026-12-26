//! Light and dark colors of adaptive paint in the browser.
//!
//! Every channel with a dark color becomes a CSS `light-dark()` declaration after the fixed light
//! one, so the browser picks the color from the inherited `color-scheme` and switches without a
//! commit. A browser without `light-dark()` keeps the light color.

use nativeview_abi::ColorRgba;
use nativeview_adaptive_paint::{AdaptivePaint, SystemColor, default_system_fallbacks};
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::{WebTableCaps, WebTableRegistry, WebTableSystem};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSlot};
use nativeview_tables::tables::{Typography, Visual};

/// Installs adaptive paint into the renderer's stylesheet.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(AdaptivePaintWebSystem);
}

/// Writes the [`AdaptivePaint`] channels of a node into its CSS rule.
pub struct AdaptivePaintWebSystem;

impl WebTableSystem for AdaptivePaintWebSystem {
    fn slot(&self) -> TableSlot {
        AdaptivePaint::slot()
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::STRUCTURAL_CSS | WebTableCaps::STYLE_BY_ROW
    }

    fn write_structural_css(&self, store: &NodeStore, node: NodeId, _: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<AdaptivePaint>(node) else {
            return;
        };
        let visual = store.try_row::<Visual>(node);
        let text = store.try_row::<Typography>(node);
        write_channel("background-color", visual.map(|v| v.background()), row.dark_bg(), row.bg_system(), out);
        write_channel("color", text.map(|t| t.color()), row.dark_fg(), row.fg_system(), out);
        write_channel("border-color", visual.map(|v| v.border_color()), row.dark_border(), row.border_system(), out);
    }
}

/// `property:light-dark(<light>,<dark>);` when the channel has a dark color of its own or a role.
fn write_channel(property: &str, light: Option<Rgba>, dark: Option<Rgba>, role: SystemColor, out: &mut String) {
    let fallbacks = (role != SystemColor::None).then(|| default_system_fallbacks(role));
    let Some(dark) = dark.map(ColorRgba::from).or(fallbacks.map(|(_, dark)| dark)) else {
        return;
    };
    let light = light
        .map(ColorRgba::from)
        .or(fallbacks.map(|(light, _)| light))
        .unwrap_or(ColorRgba::TRANSPARENT);
    out.push_str(property);
    out.push_str(":light-dark(");
    light.write_css(out);
    out.push(',');
    dark.write_css(out);
    out.push_str(");");
}
