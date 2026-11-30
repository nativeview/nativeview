//! Section 4: Overlays & Feedback — `Dialog`, `Modal`, `Popover` (with `positioning.rs`
//! placement switcher), `DropdownMenu`, `Tooltip`, `ToastProvider`/`ToastViewport` triggers,
//! and multi-detent `BottomSheet` (`Peek` / `Half` / `Full`).

use nve_abi::{FlexAlign, FlexJustify};
use nve_dioxus::prelude::*;
use nve_ui::{
    use_theme, use_toast, Alignment, Badge, BadgeVariant, BottomSheet, Button, ButtonSize,
    ButtonVariant, Card, CardVariant, Dialog, DropdownMenu, MenuItem, Modal, Placement, Popover,
    PositionOptions, Separator, SheetDetent, Side, ToastOptions, ToastVariant, Tooltip, TooltipTrigger,
};

use crate::i18n_copy::copy;
use crate::sections::desktop_menu_card::DesktopMenuDemoCard;
use crate::sections::{responsive_two_col, responsive_two_col_cell, SectionHeader};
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
pub fn OverlaysSection(handle: AppHandle) -> Element {
    let theme = use_theme();
    let snap = handle.read_state();
    let pseudo = snap.pseudo_locale;
    let mut toast = use_toast();

    let mut dialog_open = use_signal(|| false);
    let mut modal_open = use_signal(|| false);
    let mut popover_open = use_signal(|| false);
    let mut placement_idx = use_signal(|| 4usize);
    let mut menu_open = use_signal(|| false);
    let mut menu_selected = use_signal(|| "None".to_owned());
    let mut sheet_open = use_signal(|| false);
    let mut sheet_detent_idx = use_signal(|| 1usize);
    let mut sheet_detent_label = use_signal(|| "Half (50%)".to_owned());
    let mut clipped_popover_open = use_signal(|| false);
    let mut sticky_popover_open = use_signal(|| false);
    let mut sticky_dialog_open = use_signal(|| false);
    let mut clipped_dialog_open = use_signal(|| false);

    let text_primary = theme.text.primary;
    let text_muted = theme.text.tertiary;
    let scale = theme.text_scale;
    let ui_sz = theme.typography.ui.size;
    let ui_lh = theme.typography.ui.line_height;
    let title_sz = theme.typography.title.size;
    let title_lh = theme.typography.title.line_height;

    let active_placement = PLACEMENTS[placement_idx() % PLACEMENTS.len()];
    let pos_opts = PositionOptions {
        placement: active_placement.1,
        offset: 8.0,
        flip: true,
        shift: true,
        viewport_padding: 8.0,
        ..Default::default()
    };

    let menu_items = vec![
        MenuItem::new("inspect", "Inspect Scene Graph"),
        MenuItem::new("snapshot", "Capture Binary Snapshot"),
        MenuItem::new("locked", "Disabled Action").disabled(true),
        MenuItem::new("clear", "Reset Session").destructive(true),
    ];

    rsx! {
        view {
            test_id: "section-overlays",
            nve_style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),

            SectionHeader {
                title: copy("Overlays & Feedback", pseudo),
                subtitle: copy("Focus-trapped Dialog & Modal, positioning.rs Popover, DropdownMenu, Tooltip, live ToastProvider queue, and multi-detent BottomSheet.", pseudo),
                tag: "8 Overlays".to_owned(),
            }

            // Toast Notification Triggers
            Card {
                test_id: Some("ks-toasts-card".to_owned()),
                variant: CardVariant::Elevated,
                padding: Some(16.0),
                gap: Some(12.0),
                view {
                    nve_style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                    text {
                        nve_style: TypedStyle::new().font_size(title_sz).line_height_ratio(title_lh).font_weight(700).color(text_primary),
                        "{copy(\"ToastProvider & ToastViewport\", pseudo)}"
                    }
                    Badge {
                        label: format!("Active Toasts: {}", toast.items().len()),
                        variant: BadgeVariant::Accent,
                    }
                }
                view {
                    nve_table: crate::sections::tv_focus_group("ks-toasts-shelf"),
                    nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                    Button {
                        test_id: Some("ks-toast-info".to_owned()),
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |_| {
                            toast.push(
                                ToastOptions::new("Sync Ready")
                                    .with_description("Binary snapshot persisted in < 1ms.")
                                    .with_variant(ToastVariant::Info),
                            );
                        },
                        text { "{copy(\"Fire Info Toast\", pseudo)}" }
                    }
                    Button {
                        test_id: Some("ks-toast-success".to_owned()),
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        on_press: move |_| {
                            toast.push(
                                ToastOptions::new("Build Verified")
                                    .with_description("Zero Clippy warnings across native & wasm32.")
                                    .with_variant(ToastVariant::Success),
                            );
                        },
                        text { "{copy(\"Fire Success Toast\", pseudo)}" }
                    }
                    Button {
                        test_id: Some("ks-toast-warning".to_owned()),
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |_| {
                            toast.push(
                                ToastOptions::new("High Memory Budget")
                                    .with_description("Approaching 85% of viewport texture cache.")
                                    .with_variant(ToastVariant::Warning),
                            );
                        },
                        text { "{copy(\"Fire Warning Toast\", pseudo)}" }
                    }
                    Button {
                        test_id: Some("ks-toast-error".to_owned()),
                        variant: ButtonVariant::Destructive,
                        size: ButtonSize::Sm,
                        on_press: move |_| {
                            toast.push(
                                ToastOptions::new("Connection Interrupted")
                                    .with_description("Hot-reload socket reconnecting with backoff.")
                                    .with_variant(ToastVariant::Danger),
                            );
                        },
                        text { "{copy(\"Fire Error Toast\", pseudo)}" }
                    }
                    Button {
                        test_id: Some("ks-toast-clear".to_owned()),
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        on_press: move |_| toast.clear(),
                        text { "{copy(\"Clear Toasts\", pseudo)}" }
                    }
                }
            }

            // Dialog, Modal & BottomSheet Row
            view {
                nve_style: responsive_two_col(scale),

                view {
                    nve_style: responsive_two_col_cell(scale),
                    Card {
                        test_id: Some("ks-dialog-modal-card".to_owned()),
                        variant: CardVariant::Outlined,
                        padding: Some(16.0),
                        gap: Some(12.0),
                        text {
                            nve_style: TypedStyle::new().font_size(title_sz).line_height_ratio(title_lh).font_weight(700).color(text_primary),
                            "{copy(\"Dialog & Modal\", pseudo)}"
                        }
                        text {
                            nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_muted),
                            "Both trap keyboard focus and dismiss via Escape or backdrop click."
                        }
                        view {
                            nve_table: crate::sections::tv_focus_group("ks-dialog-shelf"),
                            nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                            Button {
                                id: Some("ks-open-dialog".to_owned()),
                                test_id: Some("ks-open-dialog".to_owned()),
                                variant: ButtonVariant::Primary,
                                size: ButtonSize::Sm,
                                on_press: move |_| dialog_open.set(true),
                                text { "{copy(\"Open Dialog\", pseudo)}" }
                            }
                            Button {
                                test_id: Some("ks-open-modal".to_owned()),
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                on_press: move |_| modal_open.set(true),
                                text { "{copy(\"Open Modal\", pseudo)}" }
                            }
                        }
                    }
                }

                view {
                    nve_style: responsive_two_col_cell(scale),
                    Card {
                        test_id: Some("ks-sheet-card".to_owned()),
                        variant: CardVariant::Outlined,
                        padding: Some(16.0),
                        gap: Some(12.0),
                        view {
                            nve_style: TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(6.0),
                            text {
                                nve_style: TypedStyle::new().font_size(title_sz).line_height_ratio(title_lh).font_weight(700).color(text_primary),
                                "{copy(\"Multi-Detent BottomSheet\", pseudo)}"
                            }
                            Badge {
                                label: sheet_detent_label(),
                                variant: BadgeVariant::Neutral,
                            }
                        }
                        view {
                            nve_table: crate::sections::tv_focus_group("ks-sheet-shelf"),
                            nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                            Button {
                                test_id: Some("ks-sheet-peek".to_owned()),
                                variant: if sheet_detent_idx() == 0 {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                },
                                size: ButtonSize::Sm,
                                on_press: move |_| {
                                    sheet_detent_idx.set(0);
                                    sheet_detent_label.set("Peek (25%)".to_owned());
                                    sheet_open.set(true);
                                },
                                text { "Peek" }
                            }
                            Button {
                                test_id: Some("ks-sheet-half".to_owned()),
                                variant: if sheet_detent_idx() == 1 {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                },
                                size: ButtonSize::Sm,
                                on_press: move |_| {
                                    sheet_detent_idx.set(1);
                                    sheet_detent_label.set("Half (50%)".to_owned());
                                    sheet_open.set(true);
                                },
                                text { "Half" }
                            }
                            Button {
                                test_id: Some("ks-sheet-full".to_owned()),
                                variant: if sheet_detent_idx() == 2 {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                },
                                size: ButtonSize::Sm,
                                on_press: move |_| {
                                    sheet_detent_idx.set(2);
                                    sheet_detent_label.set("Full (92%)".to_owned());
                                    sheet_open.set(true);
                                },
                                text { "Full" }
                            }
                        }
                    }
                }
            }

            // Popover (with Placement switcher), DropdownMenu, Tooltip
            Card {
                test_id: Some("ks-popover-dropdown-card".to_owned()),
                variant: CardVariant::Outlined,
                padding: Some(16.0),
                gap: Some(12.0),
                text {
                    nve_style: TypedStyle::new().font_size(title_sz).line_height_ratio(title_lh).font_weight(700).color(text_primary),
                    "{copy(\"Popover (positioning.rs), DropdownMenu & Tooltip\", pseudo)}"
                }
                view {
                    nve_style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0)
                        .align_items(FlexAlign::Center),
                    for (idx, (label, _)) in PLACEMENTS.iter().enumerate() {
                        Button {
                            key: "{label}",
                            test_id: Some(format!("ks-placement-{label}")),
                            variant: if placement_idx() == idx {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Ghost
                            },
                            size: ButtonSize::Sm,
                            on_press: move |_| placement_idx.set(idx),
                            text { "{label}" }
                        }
                    }
                }
                text {
                    test_id: "ks-positioning-readout",
                    nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_muted),
                    "Live anchored placement: {active_placement.0} (top-layer CSS Anchor Positioning / Skia overlay with flip & shift)"
                }
                Separator {}
                view {
                    nve_style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(12.0)
                        .align_items(FlexAlign::FlexStart),
                    Popover {
                        test_id: Some("ks-popover".to_owned()),
                        open: popover_open(),
                        trigger_label: copy("Toggle Popover", pseudo),
                        position_options: Some(pos_opts),
                        on_open_change: move |next: bool| popover_open.set(next),
                        view {
                            nve_style: TypedStyle::new().flex_col().gap(6.0),
                            text {
                                nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).font_weight(700).color(text_primary),
                                "Anchored Popover ({active_placement.0})"
                            }
                            text {
                                nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_muted),
                                "Anchored live to the trigger with collision flip & shift."
                            }
                        }
                    }

                    DropdownMenu {
                        test_id: Some("ks-dropdown".to_owned()),
                        open: menu_open(),
                        trigger_label: format!("Actions ({})", menu_selected()),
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
                    }

                    Tooltip {
                        test_id: Some("ks-tooltip".to_owned()),
                        content: "Hover or focus accessible tooltip overlay".to_owned(),
                        // Static content: the wrapper is the keyboard-focusable trigger.
                        trigger: TooltipTrigger::Wrapper,
                        view {
                            nve_style: TypedStyle::new()
                                .padding_xy(theme.spacing.md, theme.spacing.sm)
                                .radius(theme.radius.md)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.default),
                            text {
                                nve_style: TypedStyle::new()
                                    .font_size(theme.typography.body.size)
                                    .font_weight(500)
                                    .color(text_primary),
                                "{copy(\"Hover / Focus Tooltip\", pseudo)}"
                            }
                        }
                    }
                }
            }

            // Top-Layer Portal Clip Escape (ABI v9 cross-platform portal reparenting)
            Card {
                test_id: Some("ks-portal-clip-card".to_owned()),
                variant: CardVariant::Outlined,
                padding: Some(16.0),
                gap: Some(12.0),
                view {
                    nve_style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                    text {
                        nve_style: TypedStyle::new().font_size(title_sz).line_height_ratio(title_lh).font_weight(700).color(text_primary),
                        "{copy(\"Top-Layer Portal Reparenting\", pseudo)}"
                    }
                    Badge {
                        label: "overflow: hidden".to_owned(),
                        variant: BadgeVariant::Accent,
                    }
                }
                text {
                    nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_muted),
                    "Overlays declared inside this narrow overflow: hidden box hoist into the root top layer across Skia, Web, and all native hosts."
                }
                view {
                    test_id: "ks-portal-clip-box",
                    nve_style: TypedStyle::new()
                        .width_px(280.0)
                        .min_height_px(104.0)
                        .overflow(nve_dioxus::Overflow::Hidden)
                        .padding(10.0)
                        .radius(theme.radius.md)
                        .bg(theme.surface.sunken)
                        .border(1.0, theme.border.strong)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(8.0),
                    Popover {
                        test_id: Some("ks-portal-clipped-popover".to_owned()),
                        open: clipped_popover_open(),
                        trigger_label: "Clipped Popover".to_owned(),
                        position_options: Some(PositionOptions {
                            placement: Placement::from_side_align(Side::Bottom, Alignment::Start),
                            offset: 8.0,
                            flip: true,
                            shift: true,
                            viewport_padding: 8.0,
                            ..Default::default()
                        }),
                        on_open_change: move |next: bool| clipped_popover_open.set(next),
                        view {
                            nve_style: TypedStyle::new().width_px(240.0).flex_col().gap(8.0),
                            text {
                                nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).font_weight(700).color(text_primary),
                                "Escaped overflow: hidden"
                            }
                            text {
                                nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_muted),
                                "This anchored popover renders unclipped above its narrow overflow: hidden parent and stays interactive outside the parent clip box."
                            }
                            Button {
                                test_id: Some("ks-portal-clipped-popover-close".to_owned()),
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                on_press: move |_| clipped_popover_open.set(false),
                                text { "Got it" }
                            }
                        }
                    }
                    Popover {
                        test_id: Some("ks-sticky-popover".to_owned()),
                        open: sticky_popover_open(),
                        close_on_escape: false,
                        trigger_label: "Sticky Popover".to_owned(),
                        on_open_change: move |next: bool| sticky_popover_open.set(next),
                        view {
                            nve_style: TypedStyle::new().width_px(240.0).flex_col().gap(8.0),
                            text {
                                nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).font_weight(700).color(text_primary),
                                "Ignores Escape"
                            }
                            text {
                                nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_muted),
                                "close_on_escape: false. Escape passes to the overlay beneath; an outside press still dismisses it."
                            }
                        }
                    }
                    Button {
                        test_id: Some("ks-sticky-dialog-trigger".to_owned()),
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |_| sticky_dialog_open.set(true),
                        text { "Sticky Dialog" }
                    }
                    Dialog {
                        test_id: Some("ks-sticky-dialog".to_owned()),
                        open: sticky_dialog_open(),
                        close_on_escape: false,
                        close_on_backdrop: true,
                        title: Some("Ignores Escape".to_owned()),
                        description: Some("close_on_escape: false, close_on_backdrop: true. Escape keeps it open; a backdrop press closes it on every host.".to_owned()),
                        on_open_change: move |next: bool| sticky_dialog_open.set(next),
                        view {
                            nve_style: TypedStyle::new().flex_row().padding_top(8.0),
                            Button {
                                test_id: Some("ks-sticky-dialog-close".to_owned()),
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                on_press: move |_| sticky_dialog_open.set(false),
                                text { "Close" }
                            }
                        }
                    }
                    Button {
                        test_id: Some("ks-portal-clipped-dialog-trigger".to_owned()),
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        on_press: move |_| clipped_dialog_open.set(true),
                        text { "Clipped Dialog" }
                    }
                    Button {
                        test_id: Some("ks-portal-clipped-toast-trigger".to_owned()),
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |_| {
                            toast.push(
                                ToastOptions::new("Manual Top-Layer Toast")
                                    .with_description("Non-blocking toast: outside clicks & Escape do not dismiss it.")
                                    .with_variant(ToastVariant::Info),
                            );
                        },
                        text { "Manual Toast" }
                    }
                    Dialog {
                        test_id: Some("ks-portal-clipped-dialog".to_owned()),
                        open: clipped_dialog_open(),
                        title: Some("Hoisted Modal Dialog".to_owned()),
                        description: Some("Declared inside ks-portal-clip-box (overflow: hidden) yet centered in the root top layer with backdrop scroll lock.".to_owned()),
                        on_open_change: move |next: bool| clipped_dialog_open.set(next),
                        on_close: move |_| clipped_dialog_open.set(false),
                        view {
                            nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0).padding_top(8.0),
                            Button {
                                test_id: Some("ks-portal-clipped-dialog-close".to_owned()),
                                variant: ButtonVariant::Primary,
                                size: ButtonSize::Sm,
                                on_press: move |_| clipped_dialog_open.set(false),
                                text { "Close Portal Dialog" }
                            }
                        }
                    }
                }
            }

            DesktopMenuDemoCard { handle }

            // Active Overlays
            Dialog {
                test_id: Some("ks-dialog".to_owned()),
                open: dialog_open(),
                title: Some(copy("Confirm Deployment", pseudo)),
                description: Some(copy("Dialog isolates keyboard focus and restores focus on close.", pseudo)),
                on_open_change: move |next: bool| dialog_open.set(next),
                on_close: move |_| dialog_open.set(false),
                view {
                    nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0).padding_top(8.0),
                    Button {
                        test_id: Some("ks-dialog-close".to_owned()),
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        on_press: move |_| dialog_open.set(false),
                        text { "{copy(\"Close Dialog\", pseudo)}" }
                    }
                }
            }

            Modal {
                test_id: Some("ks-modal".to_owned()),
                open: modal_open(),
                title: Some(copy("Inspect NVE Surface", pseudo)),
                description: Some(copy("Modal alias shares the same focus-trapped Dialog surface.", pseudo)),
                on_open_change: move |next: bool| modal_open.set(next),
                on_close: move |_| modal_open.set(false),
                view {
                    nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0).padding_top(8.0),
                    Button {
                        test_id: Some("ks-modal-close".to_owned()),
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |_| modal_open.set(false),
                        text { "{copy(\"Dismiss Modal\", pseudo)}" }
                    }
                }
            }

            BottomSheet {
                test_id: Some("ks-bottom-sheet".to_owned()),
                open: sheet_open(),
                detents: vec![SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
                initial_detent: sheet_detent_idx(),
                viewport_height: 760.0,
                title: Some(copy("Multi-Detent BottomSheet", pseudo)),
                on_dismiss: move |_| sheet_open.set(false),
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
                view {
                    nve_style: TypedStyle::new()
                        .flex_col()
                        .align_items(FlexAlign::FlexStart)
                        .gap(10.0),
                    text {
                        nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_primary),
                        "Active detent: {sheet_detent_label}"
                    }
                    Button {
                        test_id: Some("ks-sheet-close".to_owned()),
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |_| sheet_open.set(false),
                        text { "{copy(\"Close Sheet\", pseudo)}" }
                    }
                }
            }
        }
    }
}
