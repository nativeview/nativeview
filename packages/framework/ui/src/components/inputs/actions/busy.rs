//! Busy state shared by [`super::Button`] and [`super::IconButton`]: the content keeps its box and
//! turns transparent, and the indicator is drawn on top of it. Swapping the content for the
//! indicator would resize the button and move everything next to it.

use nativeview_reactive::CopyProp;
use nativeview_style::{tw, StyleSpec};
use nativeview_view::{AriaProps, Node, Show, Text, View};

/// `content` with its paint hidden while `loading`. Opacity instead of `visibility`, because the
/// content is the accessible name of a button without a label of its own.
pub(super) fn busy_content_class(loading: CopyProp<bool>, content: StyleSpec) -> StyleSpec {
    if loading.get() {
        content.merge(tw!("opacity-0"))
    } else {
        content
    }
}

/// Dots centered over the nearest positioned ancestor (the button root) while `loading`. They are
/// out of flow, so they never count towards its size. Text, so terminals show them as well.
pub(super) fn busy_indicator(
    loading: CopyProp<bool>,
    class: impl Fn() -> StyleSpec + Clone + 'static,
) -> impl View {
    Show::new(loading, move || {
        Node::new()
            .aria(AriaProps::new().hidden(true))
            .class(tw!("absolute inset-0 flex flex-row items-center justify-center pointer-events-none animate-pulse"))
            .child(Text("•••").data_slot("button-spinner").class(class.clone()))
    })
}
