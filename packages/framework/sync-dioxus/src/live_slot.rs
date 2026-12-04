//! Declarative Shadow DOM live streaming boundaries ([`LiveSlot`] and [`LiveInputSlot`])
//! emitting `StreamBoundary` rows with `StreamSlotRole::Output` and `StreamSlotRole::Input`
//! so one Dioxus component tree serves local-first multiplayer AND 0-JS HTML DSD streaming.

use dioxus_core::Element;
use dioxus_core_macro::{component, Props};
use nativeview_dioxus::{rsx, TypedStyle};
pub use nativeview_web_html::{
    NvStreamSlot, StreamBoundary, StreamSlotRole, NV_STREAM_SLOT_ATTR,
    NV_STREAM_SLOT_ROLE_ATTR,
};

/// Replaceable live output slot emitting `StreamBoundary { stream_slot: id, slot_role: Some(Output) }`.
#[component]
pub fn LiveSlot(
    id: String,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
    children: Element,
) -> Element {
    rsx! {
        NvStreamSlot {
            slot_id: id,
            role: StreamSlotRole::Output,
            test_id: test_id,
            nv_style: nv_style,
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
    #[props(default)] nv_style: Option<TypedStyle>,
    children: Element,
) -> Element {
    rsx! {
        NvStreamSlot {
            slot_id: id,
            role: StreamSlotRole::Input,
            test_id: test_id,
            nv_style: nv_style,
            {children}
        }
    }
}
