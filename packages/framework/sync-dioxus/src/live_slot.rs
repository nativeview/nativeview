//! Declarative Shadow DOM live streaming boundaries ([`LiveSlot`] and [`LiveInputSlot`])
//! emitting `StreamBoundary` rows with `StreamSlotRole::Output` and `StreamSlotRole::Input`
//! so one Dioxus component tree serves local-first multiplayer AND 0-JS HTML DSD streaming.

use dioxus_core::Element;
use dioxus_core_macro::{component, Props};
use nve_dioxus::{rsx, NveStreamSlot, TypedStyle};
pub use nve_tables::tables::{
    StreamBoundary, StreamSlotRole, NVE_STREAM_SLOT_ATTR, NVE_STREAM_SLOT_ROLE_ATTR,
};

/// Replaceable live output slot emitting `StreamBoundary { stream_slot: id, slot_role: Some(Output) }`.
#[component]
pub fn LiveSlot(
    id: String,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    children: Element,
) -> Element {
    rsx! {
        NveStreamSlot {
            slot_id: id,
            role: StreamSlotRole::Output,
            test_id: test_id,
            nve_style: nve_style,
            {children}
        }
    }
}

/// Stable input slot hosting active `<Form>` / `<input>` controls (never overwritten by live
/// server-pushed Light DOM updates), emitting `StreamBoundary { stream_slot: id, slot_role: Some(Input) }`.
#[component]
pub fn LiveInputSlot(
    id: String,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    children: Element,
) -> Element {
    rsx! {
        NveStreamSlot {
            slot_id: id,
            role: StreamSlotRole::Input,
            test_id: test_id,
            nve_style: nve_style,
            {children}
        }
    }
}
