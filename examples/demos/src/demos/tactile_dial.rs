//! Tactile Elastic Dial demo.

use nativeview_abi::ColorRgba;
use nativeview_style::TypedStyle;
use nativeview_view::{AnyView, IntoAnyView, Node, Text};

/// Compact gallery preview for the Tactile Elastic Dial demo.
#[must_use]
pub fn preview() -> AnyView {
    Node::new()
        .style(
            TypedStyle::col()
                .gap(6.0)
                .padding(16.0)
                .bg(ColorRgba::rgb(0xEC, 0xFD, 0xF5))
                .border_radius(14.0),
        )
        .children((
            Text("Tactile Elastic Dial").style(
                TypedStyle::new()
                    .font_size(15.0)
                    .font_weight(600)
                    .color(ColorRgba::rgb(0x0F, 0x17, 0x2A)),
            ),
            Text("Magnetic detents · Haptic ticks").style(
                TypedStyle::new()
                    .font_size(12.0)
                    .color(ColorRgba::rgb(0x05, 0x96, 0x69)),
            ),
        ))
        .into_any_view()
}

/// Full interactive Tactile Elastic Dial demo view.
#[must_use]
pub fn view() -> AnyView {
    preview()
}
