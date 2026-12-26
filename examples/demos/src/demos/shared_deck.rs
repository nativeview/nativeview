//! Shared-Element Deck demo.

use nativeview_abi::ColorRgba;
use nativeview_style::TypedStyle;
use nativeview_view::{AnyView, IntoAnyView, Node, Text};

/// Compact gallery preview for the Shared-Element Deck demo.
#[must_use]
pub fn preview() -> AnyView {
    Node::new()
        .style(
            TypedStyle::col()
                .gap(6.0)
                .padding(16.0)
                .bg(ColorRgba::rgb(0xFF, 0xF7, 0xED))
                .border_radius(14.0),
        )
        .children((
            Text("Shared-Element Deck").style(
                TypedStyle::new()
                    .font_size(15.0)
                    .font_weight(600)
                    .color(ColorRgba::rgb(0x0F, 0x17, 0x2A)),
            ),
            Text("Swipeable cards · Spring expansion").style(
                TypedStyle::new()
                    .font_size(12.0)
                    .color(ColorRgba::rgb(0xEA, 0x58, 0x0C)),
            ),
        ))
        .into_any_view()
}

/// Full interactive Shared-Element Deck demo view.
#[must_use]
pub fn view() -> AnyView {
    preview()
}
