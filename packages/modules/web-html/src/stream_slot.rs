//! Declarative Shadow DOM `<slot>` streaming marker component ([`NvStreamSlot`] / [`SuspenseSlot`])
//! and [`suspense_boundary_attr`] writing [`StreamBoundary`] directly via `nv_table`
//! (`feature = "dioxus"`).

use dioxus_core::Element;
use dioxus_core_macro::{component, Props};
use nativeview_dioxus::prelude::dioxus_elements;
use nativeview_dioxus::{rsx, table_attr, TableAttr, TypedStyle};

use crate::stream_boundary::{StreamBoundary, StreamSlotRole};

/// Builds a value-keyed [`TableAttr`] attaching `StreamBoundary { suspense: slot_id }` to a node.
#[inline]
pub fn suspense_boundary_attr(slot_id: impl Into<String>) -> TableAttr {
    table_attr::<StreamBoundary, _>(slot_id.into(), |tx, node, id| {
        tx.edit::<StreamBoundary>(node).suspense(id);
    })
}

/// Declarative async/streaming slot boundary emitting [`StreamBoundary`] (`data-nv-stream-slot` +
/// `data-nv-slot-role`) around fallback children so `nativeview-backend-web` + `StreamBoundaryWebSystem`
/// emit `<slot name="nv-slot-{slot_id}">...</slot>` inside Declarative Shadow DOM during Stage-1
/// SSR and stream Light DOM replacements out-of-order.
#[component]
pub fn NvStreamSlot(
    slot_id: String,
    #[props(default = StreamSlotRole::Output)] role: StreamSlotRole,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
    children: Element,
) -> Element {
    let boundary_attr = table_attr::<StreamBoundary, _>((slot_id, role), |tx, node, (id, r)| {
        tx.edit::<StreamBoundary>(node)
            .stream_slot(id)
            .slot_role(Some(*r));
    });
    rsx! {
        view {
            test_id: test_id,
            nv_table: boundary_attr,
            nv_style: nv_style,
            {children}
        }
    }
}

/// Ergonomic alias for [`NvStreamSlot`] (`SuspenseSlot { slot_id: "feed", ... }`).
pub use self::NvStreamSlot as SuspenseSlot;
pub use self::NvStreamSlotProps as SuspenseSlotProps;
