//! Top-Layer Portal Clip Escape card for Kitchen Sink (`overlays` section).
//!
//! Verifies ABI v9 cross-platform portal reparenting: overlays declared inside a narrow
//! `overflow: hidden` box hoist into the root top layer across Skia, Web, and native hosts.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, Overflow};
use nativeview_ui::{
    use_theme, use_toast, Alignment, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card,
    CardVariant, Dialog, Placement, Popover, PositionOptions, Side, ToastOptions, ToastVariant,
};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;
use crate::sections::{title_text_style, ui_bold_style, ui_muted_style};

#[component]
pub fn PortalClipDemoCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let toast = use_toast();
    let clipped_popover_open = LocalSignal::new(false);
    let sticky_popover_open = LocalSignal::new(false);
    let sticky_dialog_open = LocalSignal::new(false);
    let clipped_dialog_open = LocalSignal::new(false);

    view! {
        Card(
            test_id: "ks-portal-clip-card",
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
                    .gap(8.0),
            ) {
                Text(
                    move || copy("Top-Layer Portal Reparenting", pseudo.get()),
                    style: title_text_style,
                )
                Badge(label: "overflow: hidden", variant: BadgeVariant::Accent)
            }
            Text(
                "Overlays declared inside this narrow overflow: hidden box hoist into the root top layer across Skia, Web, and all native hosts.",
                style: ui_muted_style,
            )
            Node(
                test_id: "ks-portal-clip-box",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_px(280.0)
                        .max_width_pct(100.0)
                        .min_height_px(104.0)
                        .overflow(Overflow::Hidden)
                        .padding(10.0)
                        .radius(theme.radius.md)
                        .bg(theme.surface.sunken)
                        .border(1.0, theme.border.strong)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(8.0)
                },
            ) {
                Popover(
                    test_id: "ks-portal-clipped-popover",
                    open: clipped_popover_open,
                    trigger_label: "Clipped Popover",
                    position_options: PositionOptions {
                        placement: Placement::from_side_align(Side::Bottom, Alignment::Start),
                        offset: 8.0,
                        flip: true,
                        shift: true,
                        viewport_padding: 8.0,
                        ..Default::default()
                    },
                    on_open_change: move |next: bool| clipped_popover_open.set(next),
                ) {
                    Node(style: TypedStyle::new().width_px(240.0).flex_col().gap(8.0)) {
                        Text("Escaped overflow: hidden", style: ui_bold_style)
                        Text(
                            "This anchored popover renders unclipped above its narrow overflow: hidden parent and stays interactive outside the parent clip box.",
                            style: ui_muted_style,
                        )
                        Button(
                            test_id: "ks-portal-clipped-popover-close",
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            on_press: move |()| clipped_popover_open.set(false),
                        ) {
                            Text("Got it")
                        }
                    }
                }
                Popover(
                    test_id: "ks-sticky-popover",
                    open: sticky_popover_open,
                    close_on_escape: false,
                    trigger_label: "Sticky Popover",
                    on_open_change: move |next: bool| sticky_popover_open.set(next),
                ) {
                    Node(style: TypedStyle::new().width_px(240.0).flex_col().gap(8.0)) {
                        Text("Ignores Escape", style: ui_bold_style)
                        Text(
                            "close_on_escape: false. Escape passes to the overlay beneath; an outside press still dismisses it.",
                            style: ui_muted_style,
                        )
                    }
                }
                Button(
                    id: "ks-sticky-dialog-trigger",
                    test_id: "ks-sticky-dialog-trigger",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| sticky_dialog_open.set(true),
                ) {
                    Text("Sticky Dialog")
                }
                Dialog(
                    test_id: "ks-sticky-dialog",
                    open: sticky_dialog_open,
                    previous_focus: "ks-sticky-dialog-trigger",
                    close_on_escape: false,
                    close_on_backdrop: true,
                    title: "Ignores Escape",
                    description: "close_on_escape: false, close_on_backdrop: true. Escape keeps it open; a backdrop press closes it on every host.",
                    on_open_change: move |next: bool| sticky_dialog_open.set(next),
                ) {
                    Node(style: TypedStyle::new().flex_row().padding_top(8.0)) {
                        Button(
                            test_id: "ks-sticky-dialog-close",
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            on_press: move |()| sticky_dialog_open.set(false),
                        ) {
                            Text("Close")
                        }
                    }
                }
                Button(
                    id: "ks-portal-clipped-dialog-trigger",
                    test_id: "ks-portal-clipped-dialog-trigger",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |()| clipped_dialog_open.set(true),
                ) {
                    Text("Clipped Dialog")
                }
                Button(
                    test_id: "ks-portal-clipped-toast-trigger",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        toast.push(
                            ToastOptions::new("Manual Top-Layer Toast")
                                .with_description(
                                    "Non-blocking toast: outside clicks & Escape do not dismiss it.",
                                )
                                .with_variant(ToastVariant::Info),
                        );
                    },
                ) {
                    Text("Manual Toast")
                }
                Dialog(
                    test_id: "ks-portal-clipped-dialog",
                    open: clipped_dialog_open,
                    previous_focus: "ks-portal-clipped-dialog-trigger",
                    title: "Hoisted Modal Dialog",
                    description: "Declared inside ks-portal-clip-box (overflow: hidden) yet centered in the root top layer with backdrop scroll lock.",
                    on_open_change: move |next: bool| clipped_dialog_open.set(next),
                    on_close: move |()| clipped_dialog_open.set(false),
                ) {
                    Node(
                        style: TypedStyle::new()
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0)
                            .padding_top(8.0),
                    ) {
                        Button(
                            test_id: "ks-portal-clipped-dialog-close",
                            variant: ButtonVariant::Primary,
                            size: ButtonSize::Sm,
                            on_press: move |()| clipped_dialog_open.set(false),
                        ) {
                            Text("Close Portal Dialog")
                        }
                    }
                }
            }
        }
    }
}
