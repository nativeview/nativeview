//! Aligned Flight Search demo.

use nativeview_abi::ColorRgba;
use nativeview_style::TypedStyle;
use nativeview_view::{AnyView, IntoAnyView, Node, Text};

/// Compact gallery preview for the Aligned Flight Search demo.
#[must_use]
pub fn preview() -> AnyView {
    Node::new()
        .style(
            TypedStyle::col()
                .gap(6.0)
                .padding(16.0)
                .bg(ColorRgba::rgb(0xF8, 0xFA, 0xFC))
                .border_radius(14.0),
        )
        .children((
            Text("Aligned Flight Search").style(
                TypedStyle::new()
                    .font_size(15.0)
                    .font_weight(600)
                    .color(ColorRgba::rgb(0x0F, 0x17, 0x2A)),
            ),
            Text("SFO → NRT · Inline autocomplete").style(
                TypedStyle::new()
                    .font_size(12.0)
                    .color(ColorRgba::rgb(0x18, 0x38, 0xD8)),
            ),
        ))
        .into_any_view()
}

/// Full interactive Aligned Flight Search demo view.
#[must_use]
pub fn view() -> AnyView {
    preview()
}
