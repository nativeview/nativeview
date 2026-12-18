//! Dialog, Modal, and responsive multi-detent BottomSheet controls & active portal overlays
//! for the Kitchen Sink Overlays section.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_interop::traits::{use_trait, ContainerSize};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, BottomSheet, Button, ButtonSize, ButtonVariant, Dialog, Modal,
    SheetDetent,
};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;
use crate::sections::{responsive_two_col, responsive_two_col_cell, tv_focus_group, DemoStage};

#[component]
pub(super) fn DialogsAndSheetRow(
    pseudo: Prop<bool>,
    dialog_open: LocalSignal<bool>,
    modal_open: LocalSignal<bool>,
    sheet_open: LocalSignal<bool>,
    sheet_detent_idx: LocalSignal<usize>,
    sheet_detent_label: LocalSignal<String>,
    sheet_opener: LocalSignal<&'static str>,
) -> impl View {
    let pseudo = pseudo.into_copy();

    view! {
        Node(style: move || responsive_two_col(use_theme().text_scale)) {
            Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                DemoStage(
                    test_id: "ks-dialog-modal-card",
                    title: move || Some(copy("Dialog & Modal", pseudo.get())),
                    description: "Both trap keyboard focus and dismiss via Escape or backdrop click.",
                ) {
                    Node(
                        with: tv_focus_group("ks-dialog-shelf"),
                        style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                    ) {
                        Button(
                            id: "ks-open-dialog",
                            test_id: "ks-open-dialog",
                            variant: ButtonVariant::Primary,
                            size: ButtonSize::Sm,
                            on_press: move |()| dialog_open.set(true),
                        ) {
                            Text(move || copy("Open Dialog", pseudo.get()))
                        }
                        Button(
                            id: "ks-open-modal",
                            test_id: "ks-open-modal",
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            on_press: move |()| modal_open.set(true),
                        ) {
                            Text(move || copy("Open Modal", pseudo.get()))
                        }
                    }
                }
            }

            Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                DemoStage(
                    test_id: "ks-sheet-card",
                    title: move || Some(copy("Multi-Detent BottomSheet", pseudo.get())),
                ) {
                    Node(
                        style: TypedStyle::new()
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(6.0),
                    ) {
                        Text(
                            move || copy("Sizes dynamically from the live viewport height.", pseudo.get()),
                            class: "text-xs text-muted-foreground",
                        )
                        Badge(
                            label: sheet_detent_label,
                            variant: BadgeVariant::Neutral,
                        )
                    }
                    Node(
                        with: tv_focus_group("ks-sheet-shelf"),
                        style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                    ) {
                        Button(
                            id: "ks-sheet-peek",
                            test_id: "ks-sheet-peek",
                            variant: move || {
                                if sheet_detent_idx.get() == 0 {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            size: ButtonSize::Sm,
                            on_press: move |()| {
                                sheet_opener.set("ks-sheet-peek");
                                sheet_detent_idx.set(0);
                                sheet_detent_label.set("Peek (25%)".to_owned());
                                sheet_open.set(true);
                            },
                        ) {
                            Text("Peek")
                        }
                        Button(
                            id: "ks-sheet-half",
                            test_id: "ks-sheet-half",
                            variant: move || {
                                if sheet_detent_idx.get() == 1 {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            size: ButtonSize::Sm,
                            on_press: move |()| {
                                sheet_opener.set("ks-sheet-half");
                                sheet_detent_idx.set(1);
                                sheet_detent_label.set("Half (50%)".to_owned());
                                sheet_open.set(true);
                            },
                        ) {
                            Text("Half")
                        }
                        Button(
                            id: "ks-sheet-full",
                            test_id: "ks-sheet-full",
                            variant: move || {
                                if sheet_detent_idx.get() == 2 {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            size: ButtonSize::Sm,
                            on_press: move |()| {
                                sheet_opener.set("ks-sheet-full");
                                sheet_detent_idx.set(2);
                                sheet_detent_label.set("Full (92%)".to_owned());
                                sheet_open.set(true);
                            },
                        ) {
                            Text("Full")
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn ActiveOverlays(
    pseudo: Prop<bool>,
    dialog_open: LocalSignal<bool>,
    modal_open: LocalSignal<bool>,
    sheet_open: LocalSignal<bool>,
    sheet_detent_idx: LocalSignal<usize>,
    sheet_detent_label: LocalSignal<String>,
    sheet_opener: LocalSignal<&'static str>,
) -> impl View {
    let pseudo = pseudo.into_copy();

    view! {
        Dialog(
            test_id: "ks-dialog",
            open: dialog_open,
            previous_focus: "ks-open-dialog",
            title: move || Some(copy("Confirm Deployment", pseudo.get())),
            description: move || Some(copy("Dialog isolates keyboard focus and restores focus on close.", pseudo.get())),
            on_open_change: move |next: bool| dialog_open.set(next),
            on_close: move |()| dialog_open.set(false),
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(8.0)
                    .padding_top(8.0),
            ) {
                Button(
                    test_id: "ks-dialog-close",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |()| dialog_open.set(false),
                ) {
                    Text(move || copy("Close Dialog", pseudo.get()))
                }
            }
        }

        Modal(
            test_id: "ks-modal",
            open: modal_open,
            previous_focus: "ks-open-modal",
            title: move || Some(copy("Inspect NV Surface", pseudo.get())),
            description: move || Some(copy("Modal alias shares the same focus-trapped Dialog surface.", pseudo.get())),
            on_open_change: move |next: bool| modal_open.set(next),
            on_close: move |()| modal_open.set(false),
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(8.0)
                    .padding_top(8.0),
            ) {
                Button(
                    test_id: "ks-modal-close",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| modal_open.set(false),
                ) {
                    Text(move || copy("Dismiss Modal", pseudo.get()))
                }
            }
        }

        BottomSheet(
            test_id: "ks-bottom-sheet",
            open: sheet_open,
            previous_focus: move || Some(sheet_opener.get()),
            detents: vec![SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
            initial_detent: sheet_detent_idx,
            viewport_height: move || {
                let h = use_trait::<ContainerSize>().height;
                if h > 100.0 {
                    h
                } else {
                    760.0
                }
            },
            nv_style: Some(TypedStyle::new().max_height_pct(92.0)),
            title: move || Some(copy("Multi-Detent BottomSheet", pseudo.get())),
            on_dismiss: move |()| sheet_open.set(false),
            on_detent_change: move |d: SheetDetent| {
                let (idx, lbl) = match d {
                    SheetDetent::Peek => (Some(0), "Peek (25%)"),
                    SheetDetent::Half => (Some(1), "Half (50%)"),
                    SheetDetent::Full => (Some(2), "Full (92%)"),
                    SheetDetent::FitContent => (None, "Fit Content"),
                    SheetDetent::Px(_) => (None, "Fixed px"),
                    SheetDetent::Fraction(_) | SheetDetent::Custom(_) => (None, "Custom"),
                };
                if let Some(i) = idx {
                    sheet_detent_idx.set(i);
                }
                sheet_detent_label.set(lbl.to_owned());
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_col()
                    .align_items(FlexAlign::FlexStart)
                    .gap(10.0),
            ) {
                Text(
                    move || format!("Active detent: {}", sheet_detent_label.get()),
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.ui.size)
                            .line_height_ratio(theme.typography.ui.line_height)
                            .color(theme.text.primary)
                    },
                )
                Button(
                    test_id: "ks-sheet-close",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| sheet_open.set(false),
                ) {
                    Text(move || copy("Close Sheet", pseudo.get()))
                }
            }
        }
    }
}
