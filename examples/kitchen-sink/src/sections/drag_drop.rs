//! Drag-and-drop showcase: reorderable `<Draggable>` items and multi-file `<DropZone>` with
//! declarative `:drag-over` highlight, `DragFileEntry` metadata readout, and zero idle listeners
//! when this section is not mounted.

use std::rc::Rc;

use nativeview_abi::{DragSourceKind, FlexAlign, FlexJustify, ValidatedEvent};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{DragAcceptMask, DropEffect};
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant,
    Draggable, DropZone,
};
use nativeview_view::{component, view, EventCx, EventListener, Prop, View};

use crate::i18n_copy::copy;

const INITIAL_ITEMS: [&str; 3] = ["Alpha", "Beta", "Gamma"];

#[component]
pub fn DragDropShowcase(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let order = LocalSignal::new(INITIAL_ITEMS.map(str::to_owned).to_vec());
    let last_drop_summary = LocalSignal::new("Drop an item or OS files here".to_owned());
    let dropped_handles = LocalSignal::new(String::new());
    let drag_leave_count = LocalSignal::new(0u32);
    let last_source_kind = LocalSignal::new("none".to_owned());

    let indexed_order = Memo::new(move || {
        order
            .get()
            .into_iter()
            .enumerate()
            .collect::<Vec<(usize, String)>>()
    });

    let on_file_dragleave: EventListener = Rc::new(move |_: &mut EventCx<'_, ValidatedEvent<'_>>| {
        drag_leave_count.set(drag_leave_count.peek() + 1);
    });

    let on_file_drop: EventListener = Rc::new(move |ev: &mut EventCx<'_, ValidatedEvent<'_>>| {
        let source_kind = ev.event().drag_source_kind();
        let Some(payload) = ev.decode_drag_payload() else {
            return;
        };
        if !payload.files().is_empty() {
            let summary = payload
                .files()
                .iter()
                .map(|f| format!("{} ({}B, {})", f.name, f.size_bytes, f.mime))
                .collect::<Vec<_>>()
                .join("; ");
            let handles = payload
                .files()
                .iter()
                .filter(|f| f.handle_id.is_valid())
                .map(|f| f.handle_id.raw().to_string())
                .collect::<Vec<_>>()
                .join(",");
            last_drop_summary.set(format!("Files[{}]: {summary}", payload.files().len()));
            dropped_handles.set(handles);
            last_source_kind.set(
                if source_kind == DragSourceKind::ExternalOs {
                    "external"
                } else {
                    "internal"
                }
                .to_owned(),
            );
        } else {
            let val = if !payload.custom().is_empty() {
                String::from_utf8_lossy(payload.custom()).into_owned()
            } else {
                payload
                    .text()
                    .map(str::to_owned)
                    .unwrap_or_else(|| payload.mime().to_owned())
            };
            last_drop_summary.set(format!("Dropped: {val}"));
            dropped_handles.set(String::new());
            last_source_kind.set("internal".to_owned());
        }
    });

    view! {
        Card(
            test_id: "ks-drag-drop-card",
            variant: CardVariant::Outlined,
            padding: 16.0,
            gap: 12.0,
        ) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Text(
                    move || copy("Drag & Drop (Internal Reorder + OS Files)", pseudo.get()),
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.title.size)
                            .line_height_ratio(theme.typography.title.line_height)
                            .font_weight(700)
                            .color(theme.text.primary)
                    },
                )
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(6.0),
                ) {
                    Badge(
                        label: move || format!("Order: {}", order.with(|o| o.join(", "))),
                        variant: BadgeVariant::Neutral,
                    )
                    Button(
                        test_id: "ks-drag-reset",
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            order.set(INITIAL_ITEMS.map(str::to_owned).to_vec());
                            last_drop_summary.set("Drop an item or OS files here".to_owned());
                            dropped_handles.set(String::new());
                            drag_leave_count.set(0);
                            last_source_kind.set("none".to_owned());
                        },
                    ) {
                        Text(move || copy("Reset", pseudo.get()))
                    }
                }
            }

            // Reorderable draggable cards: drop any card onto another card to reorder.
            Node(
                test_id: "ks-drag-list",
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(10.0),
            ) {
                for entry in indexed_order key |(_, name)| name.clone() {
                    DropZone(
                        test_id: move || Some(format!("ks-drag-slot-{}", entry.get().0)),
                        accept: DragAcceptMask::INTERNAL | DragAcceptMask::CUSTOM | DragAcceptMask::TEXT,
                        drop_effect: DropEffect::Move,
                        nv_style: move || {
                            TypedStyle::new()
                                .padding(4.0)
                                .radius(10.0)
                                .border(1.0, use_theme().border.default)
                        },
                        ondrop: Rc::new(move |ev: &mut EventCx<'_, ValidatedEvent<'_>>| {
                            let Some(payload) = ev.decode_drag_payload() else {
                                return;
                            };
                            let target_name = entry.peek().1;
                            let dragged = if !payload.custom().is_empty() {
                                String::from_utf8_lossy(payload.custom()).into_owned()
                            } else {
                                payload.text().map(str::to_owned).unwrap_or_default()
                            };
                            if !dragged.is_empty() && dragged != target_name {
                                let mut next = order.peek();
                                if let (Some(from_i), Some(to_i)) = (
                                    next.iter().position(|x| x == &dragged),
                                    next.iter().position(|x| x == &target_name),
                                ) {
                                    let moved = next.remove(from_i);
                                    next.insert(to_i, moved);
                                    order.set(next);
                                    last_drop_summary
                                        .set(format!("Moved {dragged} before {target_name}"));
                                    last_source_kind.set("internal".to_owned());
                                }
                            }
                        }) as EventListener,
                    ) {
                        Draggable(
                            test_id: format!("ks-drag-item-{}", entry.peek().1),
                            drag_mime: "application/x-nv-ks-item",
                            drag_data: entry.peek().1,
                            drop_effect: DropEffect::Move,
                            nv_style: move || {
                                TypedStyle::new()
                                    .padding_xy(14.0, 10.0)
                                    .radius(8.0)
                                    .border(1.0, use_theme().border.default)
                                    .gap(2.0)
                            },
                        ) {
                            Text(
                                move || entry.get().1,
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .line_height_ratio(theme.typography.ui.line_height)
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                },
                            )
                            Text(
                                "Drag to reorder",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.caption.size)
                                        .line_height_ratio(theme.typography.caption.line_height)
                                        .color(theme.text.tertiary)
                                },
                            )
                        }
                    }
                }
            }

            // Multi-file + internal DropZone with child text (for nested-child dragleave verification)
            DropZone(
                test_id: "ks-file-drop-zone",
                accept: DragAcceptMask::FILES
                    | DragAcceptMask::INTERNAL
                    | DragAcceptMask::TEXT
                    | DragAcceptMask::CUSTOM,
                drop_effect: DropEffect::Copy,
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .padding(18.0)
                    .radius(10.0)
                    .gap(6.0)
                    .align_items(FlexAlign::Center),
                ondragleave: on_file_dragleave,
                ondrop: on_file_drop,
            ) {
                Text(
                    move || copy("Drop OS Files or Draggable Cards Here", pseudo.get()),
                    test_id: "ks-file-drop-child-label",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.ui.size)
                            .line_height_ratio(theme.typography.ui.line_height)
                            .font_weight(600)
                            .color(theme.status.accent.text)
                    },
                )
                Text(
                    move || last_drop_summary.get(),
                    test_id: "ks-drop-status",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.ui.size)
                            .line_height_ratio(theme.typography.ui.line_height)
                            .color(theme.text.primary)
                    },
                )
                Text(
                    move || {
                        let order_label = order.with(|o| o.join(", "));
                        format!(
                            "order=[{order_label}] kind={} leaves={} handles=[{}]",
                            last_source_kind.get(),
                            drag_leave_count.get(),
                            dropped_handles.get(),
                        )
                    },
                    test_id: "ks-drag-meta",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .color(theme.text.tertiary)
                    },
                )
            }
        }
    }
}
