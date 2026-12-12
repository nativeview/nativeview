//! Built-in copy-in multi-component starter blocks (`auth-card`, `sidebar-shell`, `settings-panel`,
//! `dashboard-shell`, `ai-chat-thread`).

pub(crate) const AUTH_CARD_BLOCK: &str = r#"//! Starter block: Sign-in authentication card (`auth-card`).
//! Composes copy-in `card`, `input`, and `button` components.

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_view::{component, AnyView, Node, Text, View};

use super::super::button::Button;
use super::super::card::{Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle};
use super::super::input::Input;

#[component]
pub fn AuthCard(
    #[prop(optional, strip_option, into)] on_submit: Option<Callback<(String, String)>>,
) -> impl View {
    let email = LocalSignal::new(String::new());
    let password = LocalSignal::new(String::new());

    Card::builder()
        .class(tw!("w-full max-w-sm"))
        .children(AnyView::new(
            Node::new()
                .class(tw!("flex-col"))
                .child(
                    CardHeader::builder()
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-col gap-1"))
                                .child(CardTitle::builder().children(AnyView::new(Text("Sign in"))).build())
                                .child(
                                    CardDescription::builder()
                                        .children(AnyView::new(Text("Enter your credentials to continue.")))
                                        .build(),
                                ),
                        ))
                        .build(),
                )
                .child(
                    CardContent::builder()
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-col gap-3"))
                                .child(
                                    Input::builder()
                                        .placeholder("you@example.com")
                                        .on_change(Callback::new(move |v| email.set(v)))
                                        .build(),
                                )
                                .child(
                                    Input::builder()
                                        .placeholder("Password")
                                        .on_change(Callback::new(move |v| password.set(v)))
                                        .build(),
                                ),
                        ))
                        .build(),
                )
                .child(
                    CardFooter::builder()
                        .children(AnyView::new({
                            let mut btn = Button::builder()
                                .class(tw!("w-full"))
                                .children(AnyView::new(Text("Sign in")));
                            if let Some(cb) = on_submit {
                                btn = btn.on_press(Callback::new(move |()| {
                                    let _ = cb.try_call((email.get(), password.get()));
                                }));
                            }
                            btn.build()
                        }))
                        .build(),
                ),
        ))
        .build()
}
"#;

pub(crate) const SIDEBAR_SHELL_BLOCK: &str = r#"//! Starter block: Responsive application sidebar shell (`sidebar-shell`).
//! Composes copy-in `button` and `separator` components.

use nativeview_style::tw;
use nativeview_view::{component, AnyView, Node, View};

use super::super::separator::Separator;

#[component]
pub fn SidebarShell(sidebar: AnyView, content: AnyView) -> impl View {
    Node::new()
        .data_slot("sidebar-shell")
        .class(tw!("flex-row w-full h-full bg-background text-foreground"))
        .child(
            Node::new()
                .data_slot("sidebar-rail")
                .class(tw!("flex-col w-60 shrink-0 gap-2 p-4 bg-surface"))
                .child(sidebar),
        )
        .child(Separator::builder().vertical(true).build())
        .child(
            Node::new()
                .data_slot("sidebar-main")
                .class(tw!("flex-col flex-1 min-w-0 p-6"))
                .child(content),
        )
}
"#;

pub(crate) const SETTINGS_PANEL_BLOCK: &str = r#"//! Starter block: Preferences settings panel (`settings-panel`).
//! Composes copy-in `card`, `switch`, and `button` components.

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_view::{component, AnyView, Node, Text, View};

use super::super::button::Button;
use super::super::card::{Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle};
use super::super::switch::Switch;

#[component]
pub fn SettingsPanel(
    #[prop(optional, strip_option, into)] on_save: Option<Callback<bool>>,
) -> impl View {
    let notifications = LocalSignal::new(true);

    Card::builder()
        .class(tw!("w-full max-w-lg"))
        .children(AnyView::new(
            Node::new()
                .class(tw!("flex-col"))
                .child(
                    CardHeader::builder()
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-col gap-1"))
                                .child(CardTitle::builder().children(AnyView::new(Text("Preferences"))).build())
                                .child(
                                    CardDescription::builder()
                                        .children(AnyView::new(Text("Manage workspace notifications.")))
                                        .build(),
                                ),
                        ))
                        .build(),
                )
                .child(
                    CardContent::builder()
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-row items-center justify-between gap-4"))
                                .child(Text("Push notifications").class(tw!("text-sm font-medium")))
                                .child(
                                    Switch::builder()
                                        .default_checked(true)
                                        .accessibility_label("Push notifications")
                                        .on_checked_change(Callback::new(move |next| notifications.set(next)))
                                        .build(),
                                ),
                        ))
                        .build(),
                )
                .child(
                    CardFooter::builder()
                        .children(AnyView::new({
                            let mut btn = Button::builder().children(AnyView::new(Text("Save")));
                            if let Some(cb) = on_save {
                                btn = btn.on_press(Callback::new(move |()| {
                                    let _ = cb.try_call(notifications.get());
                                }));
                            }
                            btn.build()
                        }))
                        .build(),
                ),
        ))
        .build()
}
"#;

pub(crate) const DASHBOARD_SHELL_BLOCK: &str = r#"//! Starter block: KPI dashboard workspace (`dashboard-shell`).
//! Composes copy-in `sidebar-shell`, `card`, and `badge`.

use nativeview_style::tw;
use nativeview_view::{component, AnyView, For, Node, Prop, Text, View};

use super::sidebar_shell::SidebarShell;
use super::super::badge::Badge;
use super::super::card::{Card, CardContent, CardDescription, CardHeader, CardTitle};

/// One summary metric card rendered in the dashboard KPI row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DashboardMetric {
    pub label: String,
    pub value: String,
    pub delta: String,
}

#[component]
pub fn DashboardShell(
    title: String,
    metrics: Prop<Vec<DashboardMetric>>,
    sidebar: AnyView,
    body: AnyView,
) -> impl View {
    let metrics = metrics.into_copy();
    let kpi_row = Node::new()
        .data_slot("dashboard-kpis")
        .class(tw!("flex-row flex-wrap gap-4 w-full"))
        .child(For::new(
            move || metrics.get(),
            |m| m.label.clone(),
            move |metric_sig| {
                Card::builder()
                    .class(tw!("flex-1 min-w-0"))
                    .children(AnyView::new(
                        Node::new()
                            .class(tw!("flex-col gap-2"))
                            .child(
                                CardHeader::builder()
                                    .children(AnyView::new(
                                        Node::new()
                                            .class(tw!("flex-row items-center justify-between gap-2"))
                                            .child(
                                                CardDescription::builder()
                                                    .children(AnyView::new(Text(move || {
                                                        metric_sig.get().label
                                                    })))
                                                    .build(),
                                            )
                                            .child(
                                                Badge::builder()
                                                    .children(AnyView::new(Text(move || {
                                                        metric_sig.get().delta
                                                    })))
                                                    .build(),
                                            ),
                                    ))
                                    .build(),
                            )
                            .child(
                                CardContent::builder()
                                    .children(AnyView::new(
                                        CardTitle::builder()
                                            .children(AnyView::new(Text(move || {
                                                metric_sig.get().value
                                            })))
                                            .build(),
                                    ))
                                    .build(),
                            ),
                    ))
                    .build()
            },
        ));

    let main_content = AnyView::new(
        Node::new()
            .data_slot("dashboard-main")
            .class(tw!("flex-col gap-6 w-full"))
            .child(Text(title).class(tw!("text-2xl font-bold text-foreground")))
            .child(kpi_row)
            .child(body),
    );

    SidebarShell::builder()
        .sidebar(sidebar)
        .content(main_content)
        .build()
}
"#;

pub(crate) const AI_CHAT_THREAD_BLOCK: &str = r#"//! Starter block: AI-agent / assistant chat thread (`ai-chat-thread`).
//! Composes copy-in `card`, `badge`, `input`, and `button`.

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_view::{component, AnyView, For, Node, Prop, Text, View};

use super::super::badge::Badge;
use super::super::button::Button;
use super::super::card::{Card, CardContent, CardFooter, CardHeader, CardTitle};
use super::super::input::Input;

/// One message turn rendered in [`AiChatThread`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: String,
    pub text: String,
}

#[component]
pub fn AiChatThread(
    #[prop(default = "Assistant".to_owned())] title: String,
    #[prop(default = false)] streaming: Prop<bool>,
    messages: Prop<Vec<ChatMessage>>,
    #[prop(optional, strip_option, into)] on_send: Option<Callback<String>>,
) -> impl View {
    let streaming = streaming.into_copy();
    let messages = messages.into_copy();
    let draft = LocalSignal::new(String::new());

    let transcript = Node::new()
        .data_slot("ai-chat-transcript")
        .class(tw!("flex-col gap-3 w-full"))
        .child(For::new(
            move || messages.get().into_iter().enumerate().collect::<Vec<_>>(),
            |(idx, _)| *idx,
            move |msg_sig| {
                Node::new()
                    .data_slot("ai-chat-message")
                    .class(tw!("flex-col gap-1 rounded-lg border border-border bg-surface p-3"))
                    .child(
                        Badge::builder()
                            .children(AnyView::new(Text(move || msg_sig.get().1.role)))
                            .build(),
                    )
                    .child(
                        Text(move || msg_sig.get().1.text)
                            .class(tw!("text-sm text-foreground")),
                    )
            },
        ));

    let send_btn = Button::builder()
        .on_press(Callback::new(move |()| {
            let text = draft.get();
            if !text.trim().is_empty() {
                if let Some(cb) = on_send {
                    let _ = cb.try_call(text);
                }
                draft.set(String::new());
            }
        }))
        .children(AnyView::new(Text("Send")))
        .build();

    Card::builder()
        .class(tw!("w-full max-w-2xl"))
        .children(AnyView::new(
            Node::new()
                .class(tw!("flex-col gap-4"))
                .child(
                    CardHeader::builder()
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-row items-center justify-between gap-2"))
                                .child(CardTitle::builder().children(AnyView::new(Text(title))).build())
                                .child(
                                    Badge::builder()
                                        .children(AnyView::new(Text(move || {
                                            if streaming.get() { "Streaming" } else { "Ready" }
                                        })))
                                        .build(),
                                ),
                        ))
                        .build(),
                )
                .child(CardContent::builder().children(AnyView::new(transcript)).build())
                .child(
                    CardFooter::builder()
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-row items-center gap-2 w-full"))
                                .child(
                                    Input::builder()
                                        .value(move || draft.get())
                                        .placeholder("Ask anything...")
                                        .on_change(Callback::new(move |v| draft.set(v)))
                                        .build(),
                                )
                                .child(send_btn),
                        ))
                        .build(),
                ),
        ))
        .build()
}
"#;
