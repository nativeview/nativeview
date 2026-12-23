//! Interactive `"docked-sheet"` demo: a Mail-style inbox and compose flow built with
//! `use_sheet_dock`, `SheetDock`, and `Sheet`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Button, ButtonSize, ButtonSlots, ButtonVariant, Card, Col, Input, Row, Separator, Sheet,
    SheetDetent, SheetDock, SheetEdge, ToastProvider, ToastSlots, ToastViewport, use_sheet_dock,
    use_theme, use_toast,
};
use nativeview_view::{Node, Show, Text, View, component, view};

pub const DOCKED_SHEET_SOURCE: &str = r#"use nativeview_reactive::Signal;
use nativeview_ui::prelude::*;
use nativeview_view::{View, component, view};

#[component]
pub fn ComposeDraft() -> impl View {
    let open = Signal::new(false);
    let has_draft = Signal::new(false);
    let subject = Signal::new(String::new());
    let compose_dock = use_sheet_dock("mail-compose-draft");
    let title = move || {
        let s = subject.get();
        if s.trim().is_empty() {
            String::from("New message")
        } else {
            s
        }
    };

    view! {
        Button(
            label: "New message",
            variant: ButtonVariant::Primary,
            on_press: move |()| {
                has_draft.set(true);
                open.set(true);
            },
        )
        if has_draft.get() {
            SheetDock(
                dock: compose_dock,
                floating: true,
                on_press: move |()| open.set(true),
            ) {
                Text(title)
            }
        }
        Sheet(
            open: open,
            edge: SheetEdge::Bottom,
            dock: compose_dock,
            title: title,
            close_label: "Discard",
            on_open_change: move |next| open.set(next),
            on_dock: move |()| {
                has_draft.set(true);
                open.set(false);
            },
            on_close: move |()| {
                compose_dock.set_docked(false);
                open.set(false);
                has_draft.set(false);
                subject.set(String::new());
            },
        ) {
            Col(gap: 12.0) {
                Input(
                    label: "Subject",
                    placeholder: "Quarterly update",
                    value: subject,
                    on_change: move |text| subject.set(text),
                )
                Row(gap: 8.0) {
                    Button(
                        label: "Dock",
                        variant: ButtonVariant::Secondary,
                        on_press: move |()| compose_dock.minimize(),
                    )
                    Button(
                        label: "Send",
                        variant: ButtonVariant::Primary,
                        on_press: move |()| {
                            compose_dock.set_docked(false);
                            open.set(false);
                            has_draft.set(false);
                            subject.set(String::new());
                        },
                    )
                }
            }
        }
    }
}"#;

#[component]
pub fn DockedSheetDemo() -> impl View {
    ToastProvider::new()
        .max_visible(2)
        .render_viewport(false)
        .children((
            DockedInboxCard::new(),
            ToastViewport::new()
                .test_id("pg-docked-sheet-toast-viewport")
                .slots(ToastSlots {
                    item: tw!("border border-border rounded-lg shadow-none"),
                    ..Default::default()
                }),
        ))
}

#[component]
fn InboxRow(sender: &'static str, subject: &'static str, time: &'static str) -> impl View {
    Node::new()
        .style(
            TypedStyle::row()
                .width_pct(100.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(12.0)
                .padding_y(8.0),
        )
        .child(
            Col::new().gap(2.0).children((
                Text(sender).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .font_weight(500)
                        .color(theme.text.primary)
                }),
                Text(subject).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .color(theme.text.secondary)
                }),
            )),
        )
        .child(Text(time).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .color(theme.text.tertiary)
        }))
}

#[component]
fn DockedInboxCard() -> impl View {
    let open = LocalSignal::new(false);
    let has_draft = LocalSignal::new(false);
    let recipient = LocalSignal::new(String::from("maya@acme.com"));
    let subject = LocalSignal::new(String::new());
    let body = LocalSignal::new(String::new());
    let compose_dock = use_sheet_dock("docs-mail-compose-draft");
    let toast = use_toast();

    let draft_title = move || {
        let s = subject.get();
        if s.trim().is_empty() {
            String::from("New message")
        } else {
            s
        }
    };

    let clear_draft = move || {
        compose_dock.set_docked(false);
        open.set(false);
        has_draft.set(false);
        subject.set(String::new());
        body.set(String::new());
    };

    Node::new()
        .test_id("pg-docked-sheet-root")
        .style(
            TypedStyle::col()
                .width_pct(100.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .padding_y(16.0),
        )
        .child(
            Card::new()
                .nv_style(
                    TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(440.0)
                        .padding(20.0)
                        .gap(12.0),
                )
                .children((
                    Row::new()
                        .nv_style(
                            TypedStyle::row()
                                .width_pct(100.0)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(8.0),
                        )
                        .children((
                            Col::new().gap(2.0).children((
                                Text("Inbox").style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.body.size)
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                }),
                                Text("Open a draft, dock it to keep reading, then tap the bar to resume.")
                                    .style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(theme.typography.ui.size)
                                            .color(theme.text.secondary)
                                    }),
                            )),
                            Button::new()
                                .test_id("pg-docked-sheet-compose")
                                .label("New message")
                                .variant(ButtonVariant::Primary)
                                .size(ButtonSize::Sm)
                                .slots(ButtonSlots {
                                    root: tw!("h-9 min-h-9 py-0 px-3.5"),
                                    label: tw!("text-sm font-medium"),
                                    ..Default::default()
                                })
                                .on_press(move |()| {
                                    has_draft.set(true);
                                    open.set(true);
                                }),
                        )),
                    Separator::new(),
                    Col::new().gap(0.0).children((
                        InboxRow::new("Maya Lin", "Design review notes", "9:41 AM"),
                        Separator::new(),
                        InboxRow::new("Daniel Park", "Q4 roadmap feedback", "Yesterday"),
                        Separator::new(),
                        InboxRow::new("Claire Novak", "Updated release checklist", "Mon"),
                    )),
                    Show::new(
                        move || has_draft.get(),
                        move || {
                            view! {
                                SheetDock(
                                    dock: compose_dock,
                                    floating: false,
                                    corner_radius: 10.0,
                                    test_id: "pg-docked-sheet-dock",
                                    accessibility_label: move || format!("Resume draft {}", draft_title()),
                                    nv_style: move || {
                                        let theme = use_theme();
                                        let hover_bg = theme.state.hover;
                                        Some(
                                            TypedStyle::row()
                                                .width_pct(100.0)
                                                .align_items(FlexAlign::Center)
                                                .justify_content(FlexJustify::SpaceBetween)
                                                .padding_xy(14.0, 11.0)
                                                .bg(theme.surface.subtle)
                                                .border(1.0, theme.border.default)
                                                .on_hover_with(|s| s.bg(hover_bg)),
                                        )
                                    },
                                    on_press: move |()| open.set(true),
                                ) {
                                    Text(
                                        draft_title,
                                        style: move || {
                                            let theme = use_theme();
                                            TypedStyle::new()
                                                .font_size(theme.typography.ui.size)
                                                .font_weight(500)
                                                .color(theme.text.primary)
                                        },
                                    )
                                    Text(
                                        "Draft",
                                        style: move || {
                                            let theme = use_theme();
                                            TypedStyle::new()
                                                .font_size(theme.typography.caption.size)
                                                .color(theme.text.secondary)
                                        },
                                    )
                                }
                            }
                        },
                    ),
                )),
        )
        .child(view! {
            Sheet(
                open: open,
                edge: SheetEdge::Bottom,
                dock: compose_dock,
                detents: vec![SheetDetent::Px(420.0)],
                title: draft_title,
                close_label: "Discard",
                test_id: "pg-docked-sheet-dialog",
                close_test_id: "pg-docked-sheet-close",
                previous_focus: "pg-docked-sheet-compose",
                dock_preview: move || {
                    view! {
                        Node(
                            style: TypedStyle::row()
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .padding_xy(14.0, 11.0),
                        ) {
                            Text(
                                draft_title,
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .font_weight(500)
                                        .color(theme.text.primary)
                                },
                            )
                            Text(
                                "Draft",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.caption.size)
                                        .color(theme.text.secondary)
                                },
                            )
                        }
                    }
                },
                on_open_change: move |next: bool| open.set(next),
                on_dock: move |()| {
                    has_draft.set(true);
                    open.set(false);
                },
                on_close: move |()| clear_draft(),
            ) {
                Col(gap: 12.0, nv_style: TypedStyle::col().width_pct(100.0).padding(16.0).gap(12.0)) {
                    Input(
                        test_id: "pg-docked-sheet-to",
                        label: "To",
                        value: recipient,
                        placeholder: "name@example.com",
                        on_change: move |v: String| recipient.set(v),
                    )
                    Input(
                        test_id: "pg-docked-sheet-subject",
                        label: "Subject",
                        value: subject,
                        placeholder: "Quarterly update",
                        on_change: move |v: String| subject.set(v),
                    )
                    Input(
                        test_id: "pg-docked-sheet-body",
                        label: "Message",
                        multiline: true,
                        value: body,
                        placeholder: "Write a message...",
                        on_change: move |v: String| body.set(v),
                    )
                    Row(
                        gap: 8.0,
                        nv_style: TypedStyle::row()
                            .width_pct(100.0)
                            .justify_content(FlexJustify::FlexEnd)
                            .align_items(FlexAlign::Center)
                            .gap(8.0),
                    ) {
                        Button(
                            test_id: "pg-docked-sheet-minimize",
                            label: "Dock",
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| compose_dock.minimize(),
                        )
                        Button(
                            test_id: "pg-docked-sheet-send",
                            label: "Send",
                            variant: ButtonVariant::Primary,
                            on_press: move |()| {
                                clear_draft();
                                toast.success("Message sent");
                            },
                        )
                    }
                }
            }
        })
}
