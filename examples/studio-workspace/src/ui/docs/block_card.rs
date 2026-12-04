//! Individual block card & inline editor leaves for `ActiveView::Docs`.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::{ReadSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, Card, CardVariant, Input, Theme};
use nativeview_view::{Show, View, component, view};

use crate::state::{DocBlock, DocBlockKind};
use crate::theme::badge_min_w;
use crate::ui::store::use_studio;
use crate::ui::style::{
    Outline, StudioStyleExt, fixed_dims, min_w_dims, row_center, text_style, use_studio_style,
};

/// `(background, text, border)` of a block card.
const fn block_colors(t: &Theme, kind: DocBlockKind) -> (ColorRgba, ColorRgba, ColorRgba) {
    match kind {
        DocBlockKind::Heading1 => (t.surface.raised, t.text.primary, t.border.default),
        DocBlockKind::Heading2 => (t.surface.raised, t.text.link, t.border.default),
        DocBlockKind::Paragraph => (t.surface.raised, t.text.secondary, t.border.default),
        DocBlockKind::Checklist { checked: true } => (
            t.status.success.subtle,
            t.status.success.text,
            t.status.success.border,
        ),
        DocBlockKind::Checklist { checked: false } => {
            (t.surface.raised, t.text.primary, t.border.default)
        }
        DocBlockKind::Code => (t.surface.sunken, t.syntax.plain, t.border.default),
        DocBlockKind::Callout => (
            t.status.accent.subtle,
            t.text.primary,
            t.status.accent.border,
        ),
    }
}

const fn block_font_size(kind: DocBlockKind) -> f32 {
    match kind {
        DocBlockKind::Heading1 => 14.0,
        DocBlockKind::Heading2 => 12.0,
        DocBlockKind::Code => 10.0,
        _ => 11.0,
    }
}

/// In-place editor of block `bid`: the only docs part subscribed to `doc_edit_draft`.
#[component]
fn DocBlockEditor(bid: u32) -> impl View {
    let store = use_studio();

    view! {
        Node(style: row_center(5.0).width_pct(100.0).flex_shrink(0.0)) {
            Node(style: TypedStyle::new().flex_1()) {
                Input(
                    test_id: format!("doc-block-input-{bid}"),
                    placeholder: "Edit block text...",
                    value: move || store.doc_edit_draft.with(|d| d.text.clone()),
                    accessibility_label: "Edit document block text",
                    on_change: move |txt: String| store.update(|st| st.set_doc_edit_draft(txt)),
                    on_submit: move |_: String| {
                        store.update(|st| {
                            let _ = st.commit_doc_block_edit();
                        });
                    },
                )
            }
            Button(
                variant: ButtonVariant::Primary,
                size: ButtonSize::Sm,
                test_id: format!("doc-block-save-{bid}"),
                nv_style: move || {
                    let s = use_studio_style();
                    s.compact_control(fixed_dims(46.0, 34.0), 2, s.m.button_radius, None)
                },
                on_press: move |()| {
                    store.update(|st| {
                        let _ = st.commit_doc_block_edit();
                    });
                },
            ) {
                "Save"
            }
            Button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                test_id: format!("doc-block-cancel-{bid}"),
                nv_style: move || {
                    let s = use_studio_style();
                    s.compact_control(fixed_dims(50.0, 34.0), 2, s.m.button_radius, Some(false))
                },
                on_press: move |()| store.update(|st| st.cancel_edit_doc_block()),
            ) {
                "Cancel"
            }
        }
    }
}

/// One document block with its micro-toolbar; swaps body to [`DocBlockEditor`] while editing.
#[component]
pub(super) fn DocBlockCard(row: ReadSignal<(DocBlock, bool, bool)>) -> impl View {
    let store = use_studio();
    let bid = untrack(|| row.with(|(b, _, _)| b.id));

    view! {
        Card(
            variant: CardVariant::Elevated,
            test_id: format!("doc-block-{bid}"),
            padding: move || use_studio_style().m.card_pad as f32,
            gap: move || use_studio_style().m.card_gap as f32,
            nv_style: move || {
                let s = use_studio_style();
                let kind = row.with(|(b, _, _)| b.kind);
                let (bg, _, border_color) = block_colors(&s.t, kind);
                let border = if s.xray() {
                    s.card()
                } else {
                    Outline {
                        width: 1,
                        color: border_color,
                    }
                };
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_shrink(0.0)
                    .padding(s.m.card_pad as f32)
                    .gap(s.m.card_gap as f32)
                    .bg(bg)
                    .radius(s.m.card_radius as f32)
                    .outline(border)
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_shrink(0.0)
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::Center)
                    .gap(4.0),
            ) {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: format!("doc-block-kind-{bid}"),
                    nv_style: move || {
                        let s = use_studio_style();
                        let kind_lbl = row.with(|(b, _, _)| b.kind.label());
                        s.compact_control(
                            min_w_dims(badge_min_w(kind_lbl) as f32, 18.0),
                            4,
                            s.m.pill_radius,
                            Some(false),
                        )
                    },
                    on_press: move |()| {
                        store.update(|st| {
                            let _ = st.cycle_doc_block_kind(bid);
                        });
                    },
                ) {
                    Text(move || row.with(|(b, _, _)| b.kind.label()))
                }
                Node(style: row_center(4.0).flex_shrink(0.0)) {
                    Button(
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        test_id: format!("doc-block-up-{bid}"),
                        nv_style: move || {
                            let s = use_studio_style();
                            let can_up = row.with(|(_, up, _)| *up);
                            let style = s.compact_control(
                                fixed_dims(22.0, 18.0),
                                0,
                                s.t.radius.sm as u32,
                                Some(false),
                            );
                            if can_up { style } else { style.opacity(0.35) }
                        },
                        on_press: move |()| {
                            store.update(|st| {
                                let _ = st.move_doc_block(bid, -1);
                            });
                        },
                    ) {
                        "^"
                    }
                    Button(
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        test_id: format!("doc-block-down-{bid}"),
                        nv_style: move || {
                            let s = use_studio_style();
                            let can_down = row.with(|(_, _, down)| *down);
                            let style = s.compact_control(
                                fixed_dims(22.0, 18.0),
                                0,
                                s.t.radius.sm as u32,
                                Some(false),
                            );
                            if can_down { style } else { style.opacity(0.35) }
                        },
                        on_press: move |()| {
                            store.update(|st| {
                                let _ = st.move_doc_block(bid, 1);
                            });
                        },
                    ) {
                        "v"
                    }
                    Button(
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        test_id: format!("doc-block-edit-{bid}"),
                        nv_style: move || {
                            let s = use_studio_style();
                            s.compact_control(
                                min_w_dims(34.0, 18.0),
                                0,
                                s.t.radius.sm as u32,
                                Some(false),
                            )
                        },
                        on_press: move |()| {
                            store.update(|st| {
                                let _ = st.begin_edit_doc_block(bid);
                            });
                        },
                    ) {
                        "Edit"
                    }
                    Button(
                        variant: ButtonVariant::Destructive,
                        size: ButtonSize::Sm,
                        test_id: format!("doc-block-del-{bid}"),
                        nv_style: move || {
                            let s = use_studio_style();
                            s.compact_control(
                                fixed_dims(22.0, 18.0),
                                0,
                                s.t.radius.sm as u32,
                                None,
                            )
                        },
                        on_press: move |()| {
                            store.update(|st| {
                                let _ = st.delete_doc_block(bid);
                            });
                        },
                    ) {
                        "x"
                    }
                }
            }

            {Show::new(
                move || store.docs.with(|d| d.doc_editing_block_id == Some(bid)),
                move || view! { DocBlockEditor(bid: bid) },
            )
            .fallback(move || {
                Show::new(
                    move || matches!(row.with(|(b, _, _)| b.kind), DocBlockKind::Checklist { .. }),
                    move || {
                        view! {
                            Node(style: row_center(8.0).width_pct(100.0).flex_shrink(0.0)) {
                                Button(
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Sm,
                                    test_id: format!("doc-check-{bid}"),
                                    accessibility_label: "Toggle checklist item",
                                    nv_style: move || {
                                        let s = use_studio_style();
                                        let checked = matches!(
                                            row.with(|(b, _, _)| b.kind),
                                            DocBlockKind::Checklist { checked: true }
                                        );
                                        s.compact_control(
                                            fixed_dims(30.0, 22.0),
                                            0,
                                            s.m.pill_radius,
                                            None,
                                        )
                                        .bg(if checked {
                                            s.t.status.success.subtle
                                        } else {
                                            s.t.surface.subtle
                                        })
                                        .border(
                                            1.0,
                                            if checked {
                                                s.t.status.success.border
                                            } else {
                                                s.t.border.default
                                            },
                                        )
                                    },
                                    on_press: move |()| {
                                        store.update(|st| {
                                            let _ = st.toggle_doc_checklist(bid);
                                        });
                                    },
                                ) {
                                    Text(move || {
                                        if matches!(
                                            row.with(|(b, _, _)| b.kind),
                                            DocBlockKind::Checklist { checked: true }
                                        ) {
                                            "[x]"
                                        } else {
                                            "[ ]"
                                        }
                                    })
                                }
                                Text(
                                    move || row.with(|(b, _, _)| b.text.clone()),
                                    style: move || {
                                        let s = use_studio_style();
                                        let kind = row.with(|(b, _, _)| b.kind);
                                        let (_, fg, _) = block_colors(&s.t, kind);
                                        text_style(fg, block_font_size(kind)).flex_1()
                                    },
                                )
                            }
                        }
                    },
                )
                .fallback(move || {
                    view! {
                        Text(
                            move || row.with(|(b, _, _)| b.text.clone()),
                            style: move || {
                                let s = use_studio_style();
                                let kind = row.with(|(b, _, _)| b.kind);
                                let (_, fg, _) = block_colors(&s.t, kind);
                                text_style(fg, block_font_size(kind))
                            },
                        )
                    }
                })
            })}
        }
    }
}
