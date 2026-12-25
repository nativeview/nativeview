//! Recursive cascading submenu renderer for [`super::dropdown::DropdownMenu`], composing
//! directly over [`nativeview_primitives::menu`] (`Sub`, `SubTrigger`, `SubContent`, `Item`)
//! so nested dropdown submenus inherit full [`nativeview_primitives::HoverCorridor`] protection.

use nativeview_reactive::Callback;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_view::{AnyView, ChildrenFn, Node, Prop, Text};

use crate::parts::CloseLatch;
use crate::components::overlays::dropdown::MenuItem;
use crate::theme::Layer;

/// Renders nested cascading submenu items for [`crate::DropdownMenu`].
#[allow(clippy::too_many_arguments)]
pub fn render_dropdown_sub_items<F>(
    items: &[MenuItem],
    base_id: &str,
    content_slot: &StyleSpec,
    item_slot: &StyleSpec,
    item_label_slot: &StyleSpec,
    resolve_panel_slots: F,
    latch: CloseLatch,
    on_select: Option<Callback<String>>,
    on_open_change: Option<Callback<bool>>,
) -> AnyView
where
    F: Fn(bool, bool, bool) -> (StyleSpec, StyleSpec, StyleSpec) + Copy + 'static,
{
    let mut children: Vec<AnyView> = Vec::with_capacity(items.len());
    for item in items {
        let item_id = item.id.clone();
        let item_tid = format!("{base_id}-item-{item_id}");
        let label = item.label.clone();
        let disabled = item.disabled;
        let destructive = item.destructive;
        let (_, item_spec, label_spec) = resolve_panel_slots(false, destructive, disabled);
        let item_cls = item_spec.merge(item_slot.clone());
        let label_cls = label_spec.merge(item_label_slot.clone());
        let label_view = Text(label)
            .data_slot("dropdown-menu-item-label")
            .class(label_cls);
        if item.is_submenu() {
            let sub_children = item.children.clone();
            let sub_id = format!("{base_id}-sub-{item_id}");
            let sub_content_tid = format!("{base_id}-sub-content-{item_id}");
            let sc = content_slot.clone();
            let sc_cls = sc.clone();
            let si = item_slot.clone();
            let sil = item_label_slot.clone();
            let b_sub = base_id.to_owned();
            let trig_body = Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .justify_content(
                            nativeview_tables::tables::JustifyContent::SpaceBetween.into(),
                        )
                        .align_items(nativeview_tables::tables::AlignItems::Center.into())
                        .width(nativeview_abi::Dimension::Percent(100.0)),
                )
                .child(label_view)
                .child(Text("\u{25B8}"));
            children.push(AnyView::new(
                nativeview_primitives::menu::Sub::builder()
                    .id(sub_id)
                    .children(AnyView::new((
                        nativeview_primitives::menu::SubTrigger::builder()
                            .test_id(item_tid)
                            .disabled(disabled)
                            .class(item_cls)
                            .children(AnyView::new(trig_body))
                            .build(),
                        nativeview_primitives::menu::SubContent::builder()
                            .test_id(sub_content_tid)
                            .class(Prop::Derived(Box::new(move || {
                                let (cs, _, _) = resolve_panel_slots(false, false, false);
                                cs.merge(sc_cls.clone())
                            })))
                            .nv_style(TypedStyle::new().z_index(Layer::Popover.z()))
                            .children(ChildrenFn::new(move || {
                                render_dropdown_sub_items(
                                    &sub_children,
                                    &b_sub,
                                    &sc,
                                    &si,
                                    &sil,
                                    resolve_panel_slots,
                                    latch,
                                    on_select,
                                    on_open_change,
                                )
                            }))
                            .build(),
                    )))
                    .build(),
            ));
        } else {
            children.push(AnyView::new(
                nativeview_primitives::menu::Item::builder()
                    .test_id(item_tid)
                    .disabled(disabled)
                    .close_on_select(false)
                    .class(item_cls)
                    .on_select(move |()| {
                        if !disabled && latch.is_open() {
                            if let Some(handler) = on_select {
                                let _ = handler.try_call(item_id.clone());
                            }
                            let _ = latch.close_callback(on_open_change);
                        }
                    })
                    .children(AnyView::new(label_view))
                    .build(),
            ));
        }
    }
    AnyView::new(children)
}
