//! Drag-and-drop showcase: reorderable `<Draggable>` items and multi-file `<DropZone>` with
//! declarative `:drag-over` highlight, `DragFileEntry` metadata readout, and zero idle listeners
//! when this section is not mounted.

use nativeview_abi::{DragSourceKind, FlexAlign, FlexJustify};
use nativeview_dioxus::prelude::*;
use nativeview_ui::{use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Draggable, DropZone};

use crate::i18n_copy::copy;

const INITIAL_ITEMS: [&str; 3] = ["Alpha", "Beta", "Gamma"];

#[component]
pub fn DragDropShowcase(pseudo: bool) -> Element {
    let theme = use_theme();
    let mut order = use_signal(|| INITIAL_ITEMS.map(str::to_owned).to_vec());
    let mut last_drop_summary = use_signal(|| "Drop an item or OS files here".to_owned());
    let mut dropped_handles = use_signal(String::new);
    let mut drag_leave_count = use_signal(|| 0u32);
    let mut last_source_kind = use_signal(|| "none".to_owned());

    let text_primary = theme.text.primary;
    let text_muted = theme.text.tertiary;
    let border = theme.border.default;
    let accent = theme.status.accent.text;
    let cap_sz = theme.typography.caption.size;
    let cap_lh = theme.typography.caption.line_height;
    let ui_sz = theme.typography.ui.size;
    let ui_lh = theme.typography.ui.line_height;
    let title_sz = theme.typography.title.size;
    let title_lh = theme.typography.title.line_height;

    let current_order = order.read().clone();
    let order_label = current_order.join(", ");
    let summary_text = last_drop_summary.read().clone();
    let handles_text = dropped_handles.read().clone();
    let leaves = drag_leave_count();
    let kind_text = last_source_kind.read().clone();

    rsx! {
        Card {
            test_id: Some("ks-drag-drop-card".to_owned()),
            variant: CardVariant::Outlined,
            padding: Some(16.0),
            gap: Some(12.0),

            view {
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
                text {
                    nv_style: TypedStyle::new().font_size(title_sz).line_height_ratio(title_lh).font_weight(700).color(text_primary),
                    "{copy(\"Drag & Drop (Internal Reorder + OS Files)\", pseudo)}"
                }
                view {
                    nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).align_items(FlexAlign::Center).gap(6.0),
                    Badge {
                        label: format!("Order: {order_label}"),
                        variant: BadgeVariant::Neutral,
                    }
                    Button {
                        test_id: Some("ks-drag-reset".to_owned()),
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        on_press: move |_| {
                            order.set(INITIAL_ITEMS.map(str::to_owned).to_vec());
                            last_drop_summary.set("Drop an item or OS files here".to_owned());
                            dropped_handles.set(String::new());
                            drag_leave_count.set(0);
                            last_source_kind.set("none".to_owned());
                        },
                        text { "{copy(\"Reset\", pseudo)}" }
                    }
                }
            }

            // Reorderable draggable cards: drop any card onto another card to reorder.
            view {
                test_id: "ks-drag-list",
                nv_style: TypedStyle::new().width_pct(100.0).flex_row().flex_wrap(FlexWrap::Wrap).gap(10.0),
                for (idx, item) in current_order.iter().enumerate() {
                    {
                        let target_name = item.clone();
                        let drag_name = item.clone();
                        rsx! {
                            DropZone {
                                key: "{target_name}",
                                test_id: Some(format!("ks-drag-slot-{idx}")),
                                accept: DragAcceptMask::INTERNAL | DragAcceptMask::CUSTOM | DragAcceptMask::TEXT,
                                drop_effect: DropEffect::Move,
                                nv_style: TypedStyle::new()
                                    .padding(4.0)
                                    .radius(10.0)
                                    .border(1.0, border),
                                ondrop: move |ev: DragEvent| {
                                    let dragged = if !ev.payload.custom.is_empty() {
                                        String::from_utf8_lossy(&ev.payload.custom).into_owned()
                                    } else {
                                        ev.payload.text.clone().unwrap_or_default()
                                    };
                                    if !dragged.is_empty() && dragged != target_name {
                                        let mut next = order.read().clone();
                                        if let (Some(from_i), Some(to_i)) = (
                                            next.iter().position(|x| x == &dragged),
                                            next.iter().position(|x| x == &target_name),
                                        ) {
                                            let moved = next.remove(from_i);
                                            next.insert(to_i, moved);
                                            order.set(next);
                                            last_drop_summary.set(format!("Moved {dragged} before {target_name}"));
                                            last_source_kind.set("internal".to_owned());
                                        }
                                    }
                                },
                                Draggable {
                                    test_id: Some(format!("ks-drag-item-{drag_name}")),
                                    drag_mime: Some("application/x-nv-ks-item".to_owned()),
                                    drag_data: Some(drag_name.clone()),
                                    drop_effect: DropEffect::Move,
                                    nv_style: TypedStyle::new()
                                        .padding_xy(14.0, 10.0)
                                        .radius(8.0)
                                        .border(1.0, border)
                                        .gap(2.0),
                                    text {
                                        nv_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).font_weight(600).color(text_primary),
                                        "{drag_name}"
                                    }
                                    text {
                                        nv_style: TypedStyle::new().font_size(cap_sz).line_height_ratio(cap_lh).color(text_muted),
                                        "Drag to reorder"
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Multi-file + internal DropZone with child text (for nested-child dragleave verification)
            DropZone {
                test_id: Some("ks-file-drop-zone".to_owned()),
                accept: DragAcceptMask::FILES | DragAcceptMask::INTERNAL | DragAcceptMask::TEXT | DragAcceptMask::CUSTOM,
                drop_effect: DropEffect::Copy,
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .padding(18.0)
                    .radius(10.0)
                    .gap(6.0)
                    .align_items(FlexAlign::Center),
                ondragleave: move |_| {
                    drag_leave_count.set(drag_leave_count() + 1);
                },
                ondrop: move |ev: DragEvent| {
                    if !ev.payload.files.is_empty() {
                        let summary = ev
                            .payload
                            .files
                            .iter()
                            .map(|f| format!("{} ({}B, {})", f.name, f.size_bytes, f.mime))
                            .collect::<Vec<_>>()
                            .join("; ");
                        let handles = ev
                            .payload
                            .files
                            .iter()
                            .filter(|f| f.handle_id.is_valid())
                            .map(|f| f.handle_id.raw().to_string())
                            .collect::<Vec<_>>()
                            .join(",");
                        last_drop_summary.set(format!("Files[{}]: {summary}", ev.payload.files.len()));
                        dropped_handles.set(handles);
                        last_source_kind.set(
                            if ev.source_kind == DragSourceKind::ExternalOs { "external" } else { "internal" }.to_owned(),
                        );
                    } else {
                        let val = if !ev.payload.custom.is_empty() {
                            String::from_utf8_lossy(&ev.payload.custom).into_owned()
                        } else {
                            ev.payload.text.clone().unwrap_or_else(|| ev.payload.mime.clone())
                        };
                        last_drop_summary.set(format!("Dropped: {val}"));
                        dropped_handles.set(String::new());
                        last_source_kind.set("internal".to_owned());
                    }
                },
                text {
                    test_id: "ks-file-drop-child-label",
                    nv_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).font_weight(600).color(accent),
                    "{copy(\"Drop OS Files or Draggable Cards Here\", pseudo)}"
                }
                text {
                    test_id: "ks-drop-status",
                    nv_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_primary),
                    "{summary_text}"
                }
                text {
                    test_id: "ks-drag-meta",
                    nv_style: TypedStyle::new().font_size(cap_sz).line_height_ratio(cap_lh).color(text_muted),
                    "order=[{order_label}] kind={kind_text} leaves={leaves} handles=[{handles_text}]"
                }
            }
        }
    }
}
