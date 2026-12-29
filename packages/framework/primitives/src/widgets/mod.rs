//! Unstyled, accessible, compound Radix/Base-UI-style primitive namespaces.

#[cfg(feature = "button")]
pub mod accordion;
#[cfg(feature = "checkbox")]
pub mod checkbox;
pub mod choice_group;
#[cfg(feature = "button")]
pub mod collapsible;
pub mod data_table;
#[cfg(feature = "button")]
pub mod dialog;
pub mod forms;
pub mod glide;
#[cfg(feature = "overlays")]
pub mod hover_card;
#[cfg(feature = "button")]
pub mod menu;
pub mod overlays;
#[cfg(feature = "button")]
pub mod popover;
#[cfg(feature = "button")]
pub mod radio_group;
pub mod rotary_dial;
#[cfg(feature = "button")]
pub mod select;
pub mod selection_area;
#[cfg(feature = "button")]
pub mod sheet;
pub mod sidebar;
pub mod slider;
pub mod swipe_reveal;
#[cfg(feature = "button")]
pub mod switch;
#[cfg(feature = "button")]
pub mod tabs;
#[cfg(feature = "overlays")]
pub mod tooltip;

/// Decodes a finite `f64` from a custom event payload (either 8-byte little-endian IEEE 754 or
/// trimmed ASCII decimal text).
#[inline]
pub(crate) fn parse_custom_f64(ev: &nativeview_store::ValidatedEvent<'_>) -> Option<f64> {
    let raw = ev.custom_data();
    if raw.len() == 8 {
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(raw);
        let v = f64::from_le_bytes(bytes);
        if v.is_finite() {
            return Some(v);
        }
    }
    core::str::from_utf8(raw)
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

/// Builds a headless slot [`nativeview_view::Node`] with `data-slot`, `class`, optional reactive
/// `nv_style`, and `with` modifiers.
pub(crate) fn styled_slot_node(
    slot: &'static str,
    class: nativeview_view::Prop<nativeview_style::StyleSpec>,
    nv_style: nativeview_view::OptProp<nativeview_style::TypedStyle>,
    with: nativeview_view::ModifierList,
) -> nativeview_view::Node {
    let nv_copy = nv_style.into_copy();
    let mut node = nativeview_view::Node::new()
        .data_slot(slot)
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || nativeview_reactive::untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node
}
