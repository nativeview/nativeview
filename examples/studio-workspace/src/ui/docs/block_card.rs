//! Individual block card & inline editor leaves for `ActiveView::Docs`.

use nativeview_reactive::{ReadSignal, untrack};
use nativeview_style::{cn, tw, StyleSpec, TypedStyle};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, Card, CardVariant, Input};
use nativeview_view::{Show, View, component, view};

use crate::state::{DocBlock, DocBlockKind};
use crate::theme::badge_min_w;
use crate::ui::store::use_studio;
use crate::ui::style::{studio_control_class, use_studio_style};

fn block_card_class(kind: DocBlockKind) -> StyleSpec {
    match kind {
        DocBlockKind::Checklist { checked: true } => {
            tw!("w-full shrink-0 rounded-lg border bg-success-subtle border-success-border")
        }
        DocBlockKind::Code => tw!("w-full shrink-0 rounded-lg border bg-sunken border-border"),
        DocBlockKind::Callout => {
            tw!("w-full shrink-0 rounded-lg border bg-accent border-accent-foreground")
        }
        _ => tw!("w-full shrink-0 rounded-lg border bg-card border-border"),
    }
}

fn block_text_class(kind: DocBlockKind) -> StyleSpec {
    match kind {
        DocBlockKind::Heading1 => tw!("text-[14px] text-foreground"),
        DocBlockKind::Heading2 => tw!("text-[12px] text-accent-foreground"),
        DocBlockKind::Paragraph => tw!("text-[11px] text-muted-foreground"),
        DocBlockKind::Checklist { checked: true } => tw!("text-[11px] text-success-text"),
        DocBlockKind::Checklist { checked: false } => tw!("text-[11px] text-foreground"),
        DocBlockKind::Code => tw!("text-[10px] font-mono text-foreground"),
        DocBlockKind::Callout => tw!("text-[11px] text-foreground"),
    }
}

/// In-place editor of block `bid`: the only docs part subscribed to `doc_edit_draft`.
#[component]
fn DocBlockEditor(bid: u32) -> impl View {
    let store = use_studio();

    view! {
        Node(class: "w-full shrink-0 flex-row items-center gap-[5px]") {
            Node(class: "flex-1") {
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
                class: "w-[46px] h-[34px] min-h-[34px] shrink-0 px-0.5 rounded-md",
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
                class: cn((tw!("w-[50px] h-[34px] min-h-[34px] shrink-0 px-0.5"), studio_control_class(false, false))),
                nv_style: move || use_studio_style().xray_control(),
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

    let micro_btn = |enabled: bool| -> StyleSpec {
        cn((
            tw!("w-[22px] h-[18px] min-h-[18px] shrink-0 px-0 rounded-sm bg-subtle border border-border"),
            if enabled {
                tw!("opacity-100")
            } else {
                tw!("opacity-35")
            },
        ))
    };

    view! {
        Card(
            variant: CardVariant::Elevated,
            test_id: format!("doc-block-{bid}"),
            padding: move || use_studio_style().m.card_pad as f32,
            gap: move || use_studio_style().m.card_gap as f32,
            class: move || block_card_class(row.with(|(b, _, _)| b.kind)),
            nv_style: move || use_studio_style().xray_card(),
        ) {
            Node(class: "w-full shrink-0 flex-row justify-between items-center gap-1") {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: format!("doc-block-kind-{bid}"),
                    class: cn((tw!("min-h-[18px] shrink-0 px-1"), studio_control_class(false, true))),
                    nv_style: move || {
                        let kind_lbl = row.with(|(b, _, _)| b.kind.label());
                        let mut st = TypedStyle::new().min_width_px(badge_min_w(kind_lbl) as f32);
                        st.merge(&use_studio_style().xray_control());
                        st
                    },
                    on_press: move |()| {
                        store.update(|st| {
                            let _ = st.cycle_doc_block_kind(bid);
                        });
                    },
                ) {
                    Text(move || row.with(|(b, _, _)| b.kind.label()))
                }
                Node(class: "flex-row items-center gap-1 shrink-0") {
                    Button(
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        test_id: format!("doc-block-up-{bid}"),
                        class: move || micro_btn(row.with(|(_, up, _)| *up)),
                        nv_style: move || use_studio_style().xray_control(),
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
                        class: move || micro_btn(row.with(|(_, _, down)| *down)),
                        nv_style: move || use_studio_style().xray_control(),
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
                        class: "min-w-[34px] min-h-[18px] shrink-0 px-0 rounded-sm bg-subtle border border-border",
                        nv_style: move || use_studio_style().xray_control(),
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
                        class: "w-[22px] h-[18px] min-h-[18px] shrink-0 px-0 rounded-sm",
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
                            Node(class: "w-full shrink-0 flex-row items-center gap-2") {
                                Button(
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Sm,
                                    test_id: format!("doc-check-{bid}"),
                                    accessibility_label: "Toggle checklist item",
                                    class: move || {
                                        let checked = matches!(
                                            row.with(|(b, _, _)| b.kind),
                                            DocBlockKind::Checklist { checked: true }
                                        );
                                        cn((
                                            tw!("w-[30px] h-[22px] min-h-[22px] shrink-0 px-0 rounded-full border"),
                                            if checked {
                                                tw!("bg-success-subtle border-success-border")
                                            } else {
                                                tw!("bg-subtle border-border")
                                            },
                                        ))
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
                                    class: move || {
                                        cn((block_text_class(row.with(|(b, _, _)| b.kind)), tw!("flex-1")))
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
                            class: move || block_text_class(row.with(|(b, _, _)| b.kind)),
                        )
                    }
                })
            })}
        }
    }
}
