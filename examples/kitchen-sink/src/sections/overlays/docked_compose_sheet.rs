//! Apple Mail-style Docked Compose Sheet showcase (`SheetDock` + `use_sheet_dock` + `Sheet`):
//! - Open **New Message** to compose with native Mail header, hairline-separated `To:` /
//!   `Cc/Bcc:` / `Subject:` rows, and a full-height expanding message editor.
//! - Drag the sheet down (or tap the minimize button) to dock it into the bottom sheet lip.
//! - Drag UP on the docked draft bar (1:1 finger tracking) or tap it to spring the draft back open.

use nativeview_abi::{EdgeInsets, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::{tw, SlotRecipe, TypedStyle};
use nativeview_tables::tables::{CursorKind, Overflow, TextOverflow, WhiteSpace};
use nativeview_tables::{FlexWrap, StylePatchExt};
use nativeview_ui::{
    themed_icon, use_sheet_dock, use_theme, use_toast, use_window_safe_area_insets, Button,
    ButtonSize, ButtonVariant, Input, InputSlots, Pressable, Separator, Sheet, SheetDetent,
    SheetDock, SheetDockMetrics, SheetDockRecipe, SheetDockRecipeProps, SheetEdge, SheetSlots,
    ToastOptions, ToastVariant,
};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;
use crate::icons;
use crate::sections::DemoStage;

const DEFAULT_DRAFT_BODY: &str =
    "Hi team,\n\nSharing the updated motion specs and layout notes ahead of tomorrow's design review. Let me know if anything stands out.\n\nBest,\nAlex";

fn compose_row_input_slots() -> InputSlots {
    InputSlots {
        root: tw!("flex-1 min-w-0 gap-0"),
        field: tw!(
            "w-full min-w-0 min-h-0 px-0 py-1.5 border-0 hc:border-0 rounded-none bg-transparent \
             text-sm font-normal text-foreground focus:ring-0 focus:ring-offset-0 \
             focus-visible:ring-0 focus-visible:ring-offset-0"
        ),
        ..Default::default()
    }
}

fn compose_body_input_slots() -> InputSlots {
    InputSlots {
        root: tw!("flex-1 min-h-0 flex flex-col gap-0 w-full"),
        field: tw!(
            "flex-1 min-h-0 h-full w-full px-4 py-3 border-0 hc:border-0 rounded-none \
             bg-transparent text-base leading-relaxed font-normal text-foreground \
             focus:ring-0 focus:ring-offset-0 focus-visible:ring-0 focus-visible:ring-offset-0"
        ),
        ..Default::default()
    }
}

#[component]
pub(super) fn DockedComposeSheetStage(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let toast = use_toast();
    let has_draft = LocalSignal::new(false);
    let open = LocalSignal::new(false);
    let show_cc_bcc = LocalSignal::new(false);
    let recipient = LocalSignal::new("design@nativeview.org".to_owned());
    let cc = LocalSignal::new(String::new());
    let bcc = LocalSignal::new(String::new());
    let subject = LocalSignal::new(String::new());
    let body = LocalSignal::new(DEFAULT_DRAFT_BODY.to_owned());
    let compose_dock = use_sheet_dock("ks-mail-compose-draft");

    let display_title = move || {
        let s = subject.get();
        if s.trim().is_empty() {
            "New Message".to_owned()
        } else {
            s
        }
    };

    let reset_draft = move || {
        compose_dock.set_docked(false);
        open.set(false);
        has_draft.set(false);
        show_cc_bcc.set(false);
        recipient.set("design@nativeview.org".to_owned());
        cc.set(String::new());
        bcc.set(String::new());
        subject.set(String::new());
        body.set(DEFAULT_DRAFT_BODY.to_owned());
    };

    let can_send = move || !recipient.get().trim().is_empty();

    view! {
        DemoStage(
            test_id: "ks-docked-sheet-card",
            title: move || Some(copy("Docked Compose Sheet", pseudo.get())),
            description: "Compose a message, drag the sheet down to dock it at the bottom, and drag up or tap the docked bar to resume.",
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .gap(8.0),
            ) {
                Button(
                    id: "ks-docked-compose-open",
                    test_id: "ks-docked-compose-open",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        has_draft.set(true);
                        open.set(true);
                    },
                ) {
                    Text(move || {
                        if has_draft.get() && !open.get() {
                            copy("Resume Draft", pseudo.get())
                        } else {
                            copy("New Message", pseudo.get())
                        }
                    })
                }
                if has_draft.get() && !open.get() {
                    Button(
                        test_id: "ks-docked-compose-discard-inline",
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        on_press: move |()| reset_draft(),
                    ) {
                        Text(move || copy("Discard Draft", pseudo.get()))
                    }
                }
            }
        }

        if has_draft.get() {
            SheetDock(
                id: "ks-docked-compose-pill",
                dock: compose_dock,
                floating: true,
                test_id: "ks-docked-compose-pill",
                accessibility_label: move || format!("Resume {} draft", display_title()),
                on_press: move |()| open.set(true),
            ) {
                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .min_width_px(0.0),
                ) {
                    Text(
                        display_title,
                        class: "text-sm font-semibold text-foreground",
                        style: TypedStyle::new()
                            .overflow(Overflow::Hidden)
                            .white_space(WhiteSpace::NoWrap)
                            .text_overflow(TextOverflow::Ellipsis),
                    )
                }
            }
        }

        Sheet(
            test_id: "ks-docked-compose-sheet",
            open: open,
            edge: SheetEdge::Bottom,
            dock: compose_dock,
            detents: vec![SheetDetent::Full],
            show_handle: None,
            previous_focus: move || {
                if compose_dock.is_docked() {
                    Some("ks-docked-compose-pill")
                } else {
                    Some("ks-docked-compose-open")
                }
            },
            accessibility_label: display_title,
            slots: SheetSlots {
                content: tw!("flex-1 min-h-0 flex flex-col overflow-hidden"),
                ..Default::default()
            },
            dock_preview: move || {
                let dock_slots = SheetDockRecipe.resolve_slots(&SheetDockRecipeProps {
                    floating: true,
                    ..SheetDockRecipeProps::default()
                });
                view! {
                    Node(
                        style: move || {
                            let theme = use_theme();
                            let safe = use_window_safe_area_insets();
                            let metrics = SheetDockMetrics::from_theme(&theme);
                            let pad = metrics.content_padding(safe.bottom, true);
                            TypedStyle::new()
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .flex_col()
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::FlexStart)
                                .padding_insets(EdgeInsets {
                                    top: 0.0,
                                    right: pad.right,
                                    bottom: pad.bottom,
                                    left: pad.left,
                                })
                        },
                    ) {
                        Node(class: dock_slots.grabber) {
                            Node(class: dock_slots.grabber_bar) {}
                        }
                        Node(
                            class: dock_slots.content,
                            style: move || {
                                let theme = use_theme();
                                let safe = use_window_safe_area_insets();
                                let pad = SheetDockMetrics::from_theme(&theme)
                                    .content_padding(safe.bottom, true);
                                TypedStyle::new().padding_top(pad.top)
                            },
                        ) {
                            Text(
                                display_title,
                                class: "text-sm font-semibold text-foreground",
                                style: TypedStyle::new()
                                    .overflow(Overflow::Hidden)
                                    .white_space(WhiteSpace::NoWrap)
                                    .text_overflow(TextOverflow::Ellipsis),
                            )
                        }
                    }
                }
            },
            on_open_change: move |next: bool| open.set(next),
            on_dock: move |()| {
                has_draft.set(true);
                open.set(false);
            },
            on_close: move |()| reset_draft(),
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_col()
                    .flex_grow(1.0)
                    .flex_shrink(1.0)
                    .min_height_px(0.0)
                    .width_pct(100.0),
            ) {
                // Native Mail Compose Navigation Header (equal-width side slots for true optical title centering
                // and >= 44pt Apple HIG touch targets on every header action)
                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_shrink(0.0)
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0)
                        .padding_insets(EdgeInsets {
                            top: 0.0,
                            right: 12.0,
                            bottom: 4.0,
                            left: 10.0,
                        }),
                ) {
                    Node(
                        style: TypedStyle::new()
                            .flex_grow(1.0)
                            .flex_shrink(1.0)
                            .flex_basis_px(0.0)
                            .min_width_px(104.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::FlexStart),
                    ) {
                        Pressable(
                            test_id: "ks-docked-compose-close",
                            accessibility_label: "Cancel and discard draft",
                            nv_style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .flex_shrink(0.0)
                                    .min_height_px(44.0)
                                    .padding_insets(EdgeInsets::symmetric(0.0, 6.0))
                                    .radius(theme.radius.sm)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .cursor(CursorKind::Pointer)
                                    .on_hover_with(|p| p.bg(theme.state.hover))
                            },
                            on_press: move |()| reset_draft(),
                        ) {
                            Text(
                                move || copy("Cancel", pseudo.get()),
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(15.0)
                                        .font_weight(500)
                                        .color(theme.text.link)
                                },
                            )
                        }
                    }

                    Node(
                        style: TypedStyle::new()
                            .flex_shrink(1.0)
                            .min_width_px(0.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center),
                    ) {
                        Text(
                            display_title,
                            class: "text-base font-semibold text-foreground",
                            style: TypedStyle::new()
                                .overflow(Overflow::Hidden)
                                .white_space(WhiteSpace::NoWrap)
                                .text_overflow(TextOverflow::Ellipsis),
                        )
                    }

                    Node(
                        style: TypedStyle::new()
                            .flex_grow(1.0)
                            .flex_shrink(1.0)
                            .flex_basis_px(0.0)
                            .min_width_px(104.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::FlexEnd)
                            .gap(2.0),
                    ) {
                        Pressable(
                            test_id: "ks-docked-compose-minimize",
                            accessibility_label: "Dock draft to bottom bar",
                            nv_style: TypedStyle::new()
                                .width_px(44.0)
                                .height_px(44.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .cursor(CursorKind::Pointer),
                            on_press: move |()| compose_dock.minimize(),
                        ) {
                            Node(
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .width_px(30.0)
                                        .height_px(30.0)
                                        .radius(theme.radius.full)
                                        .bg(theme.surface.subtle)
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .justify_content(FlexJustify::Center)
                                        .on_hover_with(|p| p.bg(theme.state.hover))
                                },
                            ) {
                                Node(
                                    style: TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .justify_content(FlexJustify::Center)
                                        .rotate(90.0),
                                ) {
                                    {themed_icon(icons::CHEVRON_RIGHT, 15.0, |t| t.text.secondary)}
                                }
                            }
                        }

                        Pressable(
                            test_id: "ks-docked-compose-send",
                            accessibility_label: "Send message",
                            disabled: move || !can_send(),
                            nv_style: move || {
                                let enabled = can_send();
                                TypedStyle::new()
                                    .min_height_px(44.0)
                                    .min_width_px(56.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::Center)
                                    .cursor(if enabled {
                                        CursorKind::Pointer
                                    } else {
                                        CursorKind::NotAllowed
                                    })
                            },
                            on_press: move |()| {
                                if !can_send() {
                                    return;
                                }
                                let to_addr = recipient.get();
                                let subj = display_title();
                                toast.push(
                                    ToastOptions::new("Message Sent")
                                        .with_description(format!("{subj} to {to_addr}"))
                                        .with_variant(ToastVariant::Success),
                                );
                                reset_draft();
                            },
                        ) {
                            Node(
                                style: move || {
                                    let theme = use_theme();
                                    let enabled = can_send();
                                    TypedStyle::new()
                                        .height_px(30.0)
                                        .padding_insets(EdgeInsets::symmetric(0.0, 12.0))
                                        .radius(theme.radius.full)
                                        .bg(if enabled {
                                            theme.status.accent.solid
                                        } else {
                                            theme.surface.subtle
                                        })
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .justify_content(FlexJustify::Center)
                                },
                            ) {
                                Text(
                                    move || copy("Send", pseudo.get()),
                                    style: move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(13.0)
                                            .font_weight(600)
                                            .color(if can_send() {
                                                theme.status.accent.on_solid
                                            } else {
                                                theme.text.tertiary
                                            })
                                    },
                                )
                            }
                        }
                    }
                }

                Separator()

                // To: row
                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_shrink(0.0)
                        .min_height_px(42.0)
                        .padding_insets(EdgeInsets::symmetric(2.0, 16.0))
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0),
                ) {
                    Text(
                        "To:",
                        class: "shrink-0 text-sm font-normal text-muted-foreground",
                    )
                    Input(
                        test_id: "ks-docked-compose-to",
                        value: recipient,
                        placeholder: "Recipient",
                        accessibility_label: "To",
                        slots: compose_row_input_slots(),
                        on_change: move |v: String| recipient.set(v),
                    )
                }

                Node(style: TypedStyle::new().width_pct(100.0).padding_inline_start(16.0).flex_shrink(0.0)) {
                    Separator()
                }

                // Cc/Bcc, From row (collapsible like Apple Mail)
                if show_cc_bcc.get() {
                    Node(style: TypedStyle::new().width_pct(100.0).flex_col().flex_shrink(0.0)) {
                        Node(
                            style: TypedStyle::new()
                                .width_pct(100.0)
                                .min_height_px(42.0)
                                .padding_insets(EdgeInsets::symmetric(2.0, 16.0))
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(8.0),
                        ) {
                            Text("Cc:", class: "shrink-0 text-sm font-normal text-muted-foreground")
                            Input(
                                test_id: "ks-docked-compose-cc",
                                value: cc,
                                placeholder: "Copy recipients",
                                accessibility_label: "Cc",
                                slots: compose_row_input_slots(),
                                on_change: move |v: String| cc.set(v),
                            )
                        }
                        Node(style: TypedStyle::new().width_pct(100.0).padding_inline_start(16.0)) {
                            Separator()
                        }
                        Node(
                            style: TypedStyle::new()
                                .width_pct(100.0)
                                .min_height_px(42.0)
                                .padding_insets(EdgeInsets::symmetric(2.0, 16.0))
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(8.0),
                        ) {
                            Text("Bcc:", class: "shrink-0 text-sm font-normal text-muted-foreground")
                            Input(
                                test_id: "ks-docked-compose-bcc",
                                value: bcc,
                                placeholder: "Blind copy recipients",
                                accessibility_label: "Bcc",
                                slots: compose_row_input_slots(),
                                on_change: move |v: String| bcc.set(v),
                            )
                        }
                    }
                } else {
                    Pressable(
                        test_id: "ks-docked-compose-cc-toggle",
                        accessibility_label: "Show Cc and Bcc fields",
                        nv_style: TypedStyle::new()
                            .width_pct(100.0)
                            .flex_shrink(0.0)
                            .min_height_px(40.0)
                            .padding_insets(EdgeInsets::symmetric(2.0, 16.0))
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(6.0)
                            .cursor(CursorKind::Pointer),
                        on_press: move |()| show_cc_bcc.set(true),
                    ) {
                        Text(
                            "Cc/Bcc, From:",
                            class: "shrink-0 text-sm font-normal text-muted-foreground",
                        )
                        Text(
                            "you@nativeview.org",
                            class: "text-sm font-normal text-muted-foreground",
                        )
                    }
                }

                Node(style: TypedStyle::new().width_pct(100.0).padding_inline_start(16.0).flex_shrink(0.0)) {
                    Separator()
                }

                // Subject: row
                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_shrink(0.0)
                        .min_height_px(42.0)
                        .padding_insets(EdgeInsets::symmetric(2.0, 16.0))
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0),
                ) {
                    Text(
                        "Subject:",
                        class: "shrink-0 text-sm font-normal text-muted-foreground",
                    )
                    Input(
                        test_id: "ks-docked-compose-subject",
                        value: subject,
                        placeholder: "Subject",
                        accessibility_label: "Subject",
                        slots: compose_row_input_slots(),
                        on_change: move |v: String| subject.set(v),
                    )
                }

                Separator()

                // Full-height expanding message body editor (zero dead void)
                Node(
                    style: TypedStyle::new()
                        .flex_col()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_height_px(0.0)
                        .width_pct(100.0),
                ) {
                    Input(
                        test_id: "ks-docked-compose-body",
                        value: body,
                        multiline: true,
                        placeholder: "Write your message...",
                        accessibility_label: "Message body",
                        slots: compose_body_input_slots(),
                        on_change: move |v: String| body.set(v),
                    )
                }
            }
        }
    }
}
