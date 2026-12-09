//! Top-Layer Portal Clip Escape card for Kitchen Sink (`overlays` section).
//!
//! Verifies ABI v9 cross-platform portal reparenting: overlays declared inside a narrow
//! `overflow: hidden` box hoist into the root top layer across Skia, Web, and native hosts.

use nativeview_reactive::LocalSignal;
use nativeview_ui::{
    use_toast, Alignment, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card,
    CardVariant, Dialog, Placement, Popover, PositionOptions, Side, ToastOptions, ToastVariant,
};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;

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
            class: "p-4 gap-3",
        ) {
            Node(class: "flex-row flex-wrap items-center justify-between gap-2") {
                Text(
                    move || copy("Top-Layer Portal Reparenting", pseudo.get()),
                    class: "text-lg font-bold text-foreground",
                )
                Badge(label: "overflow: hidden", variant: BadgeVariant::Accent)
            }
            Text(
                "Overlays declared inside this narrow overflow: hidden box hoist into the root top layer across Skia, Web, and all native hosts.",
                class: "text-sm text-muted-foreground",
            )
            Node(
                test_id: "ks-portal-clip-box",
                class: "w-[280px] max-w-full min-h-[104px] overflow-hidden p-2.5 rounded-md bg-sunken border border-border-strong flex-row flex-wrap items-center gap-2",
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
                    Node(class: "w-[240px] flex-col gap-2") {
                        Text("Escaped overflow: hidden", class: "text-sm font-bold text-foreground")
                        Text(
                            "This anchored popover renders unclipped above its narrow overflow: hidden parent and stays interactive outside the parent clip box.",
                            class: "text-sm text-muted-foreground",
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
                    Node(class: "w-[240px] flex-col gap-2") {
                        Text("Ignores Escape", class: "text-sm font-bold text-foreground")
                        Text(
                            "close_on_escape: false. Escape passes to the overlay beneath; an outside press still dismisses it.",
                            class: "text-sm text-muted-foreground",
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
                    Node(class: "flex-row pt-2") {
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
                    Node(class: "flex-row flex-wrap gap-2 pt-2") {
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
