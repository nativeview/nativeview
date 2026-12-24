//! Interactive `"docked-sheet"` demo: a Mail-style inbox and compose flow built with
//! `use_sheet_dock`, `SheetDock`, and `Sheet`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::Signal;
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Button, ButtonSize, ButtonSlots, ButtonVariant, Card, Col, Input, Row, Separator, Sheet,
    SheetDetent, SheetDock, SheetEdge, ToastProvider, ToastSlots, ToastViewport, use_sheet_dock,
    use_theme, use_toast,
};
use nativeview_view::{Node, Show, Text, View, component, view};

const DEFAULT_RECIPIENT: &str = "maya@acme.com";
const UI_COMPONENTS_SNIPPETS_RS: &str = include_str!("../../snippets/ui_components.rs");

/// Single-sources the `"docked-sheet"` `Code` tab directly from the compiled `docked_sheet`
/// region in `snippets/ui_components.rs`.
pub fn docked_sheet_source() -> String {
    let start_marker = "// region: docked_sheet\n";
    let end_marker = "\n// endregion: docked_sheet";
    let body = UI_COMPONENTS_SNIPPETS_RS
        .split_once(start_marker)
        .and_then(|(_, rest)| rest.split_once(end_marker))
        .map_or("", |(region, _)| region.trim());
    format!(
        "use nativeview_reactive::Signal;\nuse nativeview_ui::prelude::*;\nuse nativeview_view::{{View, component, view}};\n\n{body}"
    )
}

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

fn format_draft_title(subject: Signal<String>) -> String {
    let s = subject.get();
    if s.trim().is_empty() {
        String::from("New message")
    } else {
        s
    }
}

#[component]
fn DraftBarContent(subject: Signal<String>) -> impl View {
    view! {
        Text(
            move || format_draft_title(subject),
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
    let open = Signal::new(false);
    let has_draft = Signal::new(false);
    let recipient = Signal::new(String::from(DEFAULT_RECIPIENT));
    let subject = Signal::new(String::new());
    let body = Signal::new(String::new());
    let compose_dock = use_sheet_dock("docs-mail-compose-draft");
    let toast = use_toast();

    let reset_draft = move || {
        has_draft.set(false);
        recipient.set(String::from(DEFAULT_RECIPIENT));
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
                            Text("Inbox").style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.body.size)
                                    .font_weight(600)
                                    .color(theme.text.primary)
                            }),
                            Button::new()
                                .test_id("pg-docked-sheet-compose")
                                .label(move || {
                                    if has_draft.get() && !open.get() {
                                        "Resume draft"
                                    } else {
                                        "New message"
                                    }
                                })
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
                                    accessibility_label: move || format!("Resume draft {}", format_draft_title(subject)),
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
                                    DraftBarContent(subject: subject)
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
                detents: vec![SheetDetent::Px(480.0)],
                title: move || format_draft_title(subject),
                close_label: "Discard",
                close_on_escape: false,
                close_on_backdrop: false,
                test_id: "pg-docked-sheet-dialog",
                close_test_id: "pg-docked-sheet-close",
                previous_focus: move || {
                    Some(if compose_dock.is_docked() {
                        "pg-docked-sheet-dock"
                    } else {
                        "pg-docked-sheet-compose"
                    })
                },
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
                            DraftBarContent(subject: subject)
                        }
                    }
                },
                on_open_change: move |next: bool| open.set(next),
                on_dock: move |()| has_draft.set(true),
                on_close: move |()| reset_draft(),
            ) {
                Node(
                    style: TypedStyle::col()
                        .width_pct(100.0)
                        .align_items(FlexAlign::Center)
                        .padding_xy(20.0, 16.0),
                ) {
                    Col(
                        gap: 12.0,
                        nv_style: TypedStyle::col()
                            .width_pct(100.0)
                            .max_width_px(560.0)
                            .gap(12.0),
                    ) {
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
                                    compose_dock.set_docked(false);
                                    open.set(false);
                                    reset_draft();
                                    toast.success("Message sent");
                                },
                            )
                        }
                    }
                }
            }
        })
}
