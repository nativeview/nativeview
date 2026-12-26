//! Interactive Shader Field demo.

use nativeview_abi::ColorRgba;
use nativeview_style::TypedStyle;
use nativeview_view::{AnyView, IntoAnyView, Node, Text};

/// Compact gallery preview for the Interactive Shader Field demo.
#[must_use]
pub fn preview() -> AnyView {
    Node::new()
        .style(
            TypedStyle::col()
                .gap(6.0)
                .padding(16.0)
                .bg(ColorRgba::rgb(0xEE, 0xF2, 0xFF))
                .border_radius(14.0),
        )
        .children((
            Text("Interactive Shader Field").style(
                TypedStyle::new()
                    .font_size(15.0)
                    .font_weight(600)
                    .color(ColorRgba::rgb(0x0F, 0x17, 0x2A)),
            ),
            Text("Pointer uniforms · Glass controls").style(
                TypedStyle::new()
                    .font_size(12.0)
                    .color(ColorRgba::rgb(0x63, 0x66, 0xF1)),
            ),
        ))
        .into_any_view()
}

/// Full interactive Interactive Shader Field demo view.
#[must_use]
pub fn view() -> AnyView {
    preview()
}
