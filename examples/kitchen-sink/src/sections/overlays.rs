//! Section 4: Overlays & Feedback — `Dialog`, `Modal`, `Popover` (with `positioning.rs`
//! placement switcher), `DropdownMenu`, `Tooltip`, `ToastProvider`/`ToastViewport` triggers,
//! and multi-detent `BottomSheet` (`Peek` / `Half` / `Full`).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, use_toast, Alignment, Badge, BadgeVariant, BottomSheet, Button, ButtonSize,
    ButtonVariant, Card, CardVariant, Dialog, DropdownMenu, MenuItem, Modal, Placement, Popover,
    PositionOptions, Separator, SheetDetent, Side, ToastOptions, ToastVariant, Tooltip,
    TooltipTrigger,
};
use nativeview_view::{component, view, View};

use crate::i18n_copy::copy;
use crate::sections::desktop_menu_card::DesktopMenuDemoCard;
use crate::sections::portal_clip_card::PortalClipDemoCard;
use crate::sections::{responsive_two_col, responsive_two_col_cell, tv_focus_group, SectionHeader};
use crate::shell::AppHandle;

const PLACEMENTS: [(&str, Placement); 6] = [
    ("Top", Placement::from_side_align(Side::Top, Alignment::Center)),
    ("Bottom", Placement::from_side_align(Side::Bottom, Alignment::Center)),
    ("Left", Placement::from_side_align(Side::Left, Alignment::Center)),
    ("Right", Placement::from_side_align(Side::Right, Alignment::Center)),
    ("BottomStart", Placement::from_side_align(Side::Bottom, Alignment::Start)),
    ("TopEnd", Placement::from_side_align(Side::Top, Alignment::End)),
];

#[component]
pub fn OverlaysSection(handle: AppHandle) -> impl View {
    let toast = use_toast();

    let dialog_open = LocalSignal::new(false);
    let modal_open = LocalSignal::new(false);
    let popover_open = LocalSignal::new(false);
    let placement_idx = LocalSignal::new(4usize);
    let menu_open = LocalSignal::new(false);
    let menu_selected = LocalSignal::new("None".to_owned());
    let sheet_open = LocalSignal::new(false);
    let sheet_detent_idx = LocalSignal::new(1usize);
    let sheet_detent_label = LocalSignal::new("Half (50%)".to_owned());
    let sheet_opener = LocalSignal::new("ks-sheet-half");

    let pseudo = move || handle.read_state().pseudo_locale;

    let menu_items = vec![
        MenuItem::new("inspect", "Inspect Scene Graph"),
        MenuItem::new("snapshot", "Capture Binary Snapshot"),
        MenuItem::new("locked", "Disabled Action").disabled(true),
        MenuItem::new("clear", "Reset Session").destructive(true),
    ];

    let placement_entries: Vec<(usize, &'static str)> = PLACEMENTS
        .iter()
        .enumerate()
        .map(|(i, (lbl, _))| (i, *lbl))
        .collect();

    view! {
        Node(
            test_id: "section-overlays",
            style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),
        ) {
            SectionHeader(
                title: move || copy("Overlays & Feedback", pseudo()),
                subtitle: move || copy(
                    "Focus-trapped Dialog & Modal, positioning.rs Popover, DropdownMenu, Tooltip, live ToastProvider queue, and multi-detent BottomSheet.",
                    pseudo(),
                ),
                tag: "8 Overlays",
            )

            // Toast Notification Triggers
            Card(
                test_id: "ks-toasts-card",
                variant: CardVariant::Elevated,
                padding: 16.0,
                gap: 12.0,
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                ) {
                    Text(
                        move || copy("ToastProvider & ToastViewport", pseudo()),
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.title.size)
                                .line_height_ratio(theme.typography.title.line_height)
                                .font_weight(700)
                                .color(theme.text.primary)
                        },
                    )
                    Badge(
                        label: move || format!("Active Toasts: {}", toast.items().len()),
                        variant: BadgeVariant::Accent,
                    )
                }
                Node(
                    with: tv_focus_group("ks-toasts-shelf"),
                    style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                ) {
                    Button(
                        test_id: "ks-toast-info",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            toast.push(
                                ToastOptions::new("Sync Ready")
                                    .with_description("Binary snapshot persisted in < 1ms.")
                                    .with_variant(ToastVariant::Info),
                            );
                        },
                    ) {
                        Text(move || copy("Fire Info Toast", pseudo()))
                    }
                    Button(
                        test_id: "ks-toast-success",
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            toast.push(
                                ToastOptions::new("Build Verified")
                                    .with_description("Zero Clippy warnings across native & wasm32.")
                                    .with_variant(ToastVariant::Success),
                            );
                        },
                    ) {
                        Text(move || copy("Fire Success Toast", pseudo()))
                    }
                    Button(
                        test_id: "ks-toast-warning",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            toast.push(
                                ToastOptions::new("High Memory Budget")
                                    .with_description("Approaching 85% of viewport texture cache.")
                                    .with_variant(ToastVariant::Warning),
                            );
                        },
                    ) {
                        Text(move || copy("Fire Warning Toast", pseudo()))
                    }
                    Button(
                        test_id: "ks-toast-error",
                        variant: ButtonVariant::Destructive,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            toast.push(
                                ToastOptions::new("Connection Interrupted")
                                    .with_description("Hot-reload socket reconnecting with backoff.")
                                    .with_variant(ToastVariant::Danger),
                            );
                        },
                    ) {
                        Text(move || copy("Fire Error Toast", pseudo()))
                    }
                    Button(
                        test_id: "ks-toast-clear",
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        on_press: move |()| toast.clear(),
                    ) {
                        Text(move || copy("Clear Toasts", pseudo()))
                    }
                }
            }

            // Dialog, Modal & BottomSheet Row
            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Card(
                        test_id: "ks-dialog-modal-card",
                        variant: CardVariant::Outlined,
                        padding: 16.0,
                        gap: 12.0,
                    ) {
                        Text(
                            move || copy("Dialog & Modal", pseudo()),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.title.size)
                                    .line_height_ratio(theme.typography.title.line_height)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Text(
                            "Both trap keyboard focus and dismiss via Escape or backdrop click.",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .color(theme.text.tertiary)
                            },
                        )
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
                                Text(move || copy("Open Dialog", pseudo()))
                            }
                            Button(
                                id: "ks-open-modal",
                                test_id: "ks-open-modal",
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                on_press: move |()| modal_open.set(true),
                            ) {
                                Text(move || copy("Open Modal", pseudo()))
                            }
                        }
                    }
                }

                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Card(
                        test_id: "ks-sheet-card",
                        variant: CardVariant::Outlined,
                        padding: 16.0,
                        gap: 12.0,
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
                                move || copy("Multi-Detent BottomSheet", pseudo()),
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.title.size)
                                        .line_height_ratio(theme.typography.title.line_height)
                                        .font_weight(700)
                                        .color(theme.text.primary)
                                },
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

            // Popover (with Placement switcher), DropdownMenu, Tooltip
            Card(
                test_id: "ks-popover-dropdown-card",
                variant: CardVariant::Outlined,
                padding: 16.0,
                gap: 12.0,
            ) {
                Text(
                    move || copy("Popover (positioning.rs), DropdownMenu & Tooltip", pseudo()),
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
                        .gap(6.0)
                        .align_items(FlexAlign::Center),
                ) {
                    for entry in placement_entries key |&(i, _)| i {
                        Button(
                            test_id: format!("ks-placement-{}", entry.peek().1),
                            variant: move || {
                                if placement_idx.get() == entry.peek().0 {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                }
                            },
                            size: ButtonSize::Sm,
                            on_press: move |()| placement_idx.set(entry.peek().0),
                        ) {
                            Text(entry.peek().1)
                        }
                    }
                }
                Text(
                    move || {
                        let lbl = PLACEMENTS[placement_idx.get() % PLACEMENTS.len()].0;
                        format!(
                            "Live anchored placement: {lbl} (top-layer CSS Anchor Positioning / Skia overlay with flip & shift)"
                        )
                    },
                    test_id: "ks-positioning-readout",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.ui.size)
                            .line_height_ratio(theme.typography.ui.line_height)
                            .color(theme.text.tertiary)
                    },
                )
                Separator()
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(12.0)
                        .align_items(FlexAlign::FlexStart),
                ) {
                    Popover(
                        test_id: "ks-popover",
                        open: popover_open,
                        trigger_label: move || copy("Toggle Popover", pseudo()),
                        position_options: move || {
                            let active = PLACEMENTS[placement_idx.get() % PLACEMENTS.len()];
                            Some(PositionOptions {
                                placement: active.1,
                                offset: 8.0,
                                flip: true,
                                shift: true,
                                viewport_padding: 8.0,
                                ..Default::default()
                            })
                        },
                        on_open_change: move |next: bool| popover_open.set(next),
                    ) {
                        Node(style: TypedStyle::new().flex_col().gap(6.0)) {
                            Text(
                                move || {
                                    let lbl = PLACEMENTS[placement_idx.get() % PLACEMENTS.len()].0;
                                    format!("Anchored Popover ({lbl})")
                                },
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .line_height_ratio(theme.typography.ui.line_height)
                                        .font_weight(700)
                                        .color(theme.text.primary)
                                },
                            )
                            Text(
                                "Anchored live to the trigger with collision flip & shift.",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .line_height_ratio(theme.typography.ui.line_height)
                                        .color(theme.text.tertiary)
                                },
                            )
                        }
                    }

                    DropdownMenu(
                        test_id: "ks-dropdown",
                        open: menu_open,
                        trigger_label: move || format!("Actions ({})", menu_selected.get()),
                        items: menu_items,
                        on_open_change: move |next: bool| menu_open.set(next),
                        on_select: move |id: String| {
                            menu_selected.set(id.clone());
                            menu_open.set(false);
                            toast.push(
                                ToastOptions::new(format!("Menu selected: {id}"))
                                    .with_variant(ToastVariant::Info),
                            );
                        },
                    )

                    Tooltip(
                        test_id: "ks-tooltip",
                        content: "Hover or focus accessible tooltip overlay",
                        trigger: TooltipTrigger::Wrapper,
                    ) {
                        Node(style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .padding_xy(theme.spacing.md, theme.spacing.sm)
                                .radius(theme.radius.md)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.default)
                        }) {
                            Text(
                                move || copy("Hover / Focus Tooltip", pseudo()),
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.body.size)
                                        .font_weight(500)
                                        .color(theme.text.primary)
                                },
                            )
                        }
                    }
                }
            }

            PortalClipDemoCard(pseudo: pseudo)

            DesktopMenuDemoCard(handle: handle)

            // Active Overlays
            Dialog(
                test_id: "ks-dialog",
                open: dialog_open,
                previous_focus: "ks-open-dialog",
                title: move || Some(copy("Confirm Deployment", pseudo())),
                description: move || Some(copy("Dialog isolates keyboard focus and restores focus on close.", pseudo())),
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
                        Text(move || copy("Close Dialog", pseudo()))
                    }
                }
            }

            Modal(
                test_id: "ks-modal",
                open: modal_open,
                previous_focus: "ks-open-modal",
                title: move || Some(copy("Inspect NV Surface", pseudo())),
                description: move || Some(copy("Modal alias shares the same focus-trapped Dialog surface.", pseudo())),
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
                        Text(move || copy("Dismiss Modal", pseudo()))
                    }
                }
            }

            BottomSheet(
                test_id: "ks-bottom-sheet",
                open: sheet_open,
                previous_focus: move || Some(sheet_opener.get()),
                detents: vec![SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
                initial_detent: sheet_detent_idx,
                viewport_height: 760.0,
                title: move || Some(copy("Multi-Detent BottomSheet", pseudo())),
                on_dismiss: move |()| sheet_open.set(false),
                on_detent_change: move |d: SheetDetent| {
                    let (idx, lbl) = match d {
                        SheetDetent::Peek => (Some(0), "Peek (25%)"),
                        SheetDetent::Half => (Some(1), "Half (50%)"),
                        SheetDetent::Full => (Some(2), "Full (92%)"),
                        SheetDetent::Custom(_) => (None, "Custom"),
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
                        Text(move || copy("Close Sheet", pseudo()))
                    }
                }
            }
        }
    }
}
