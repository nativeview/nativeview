//! Built-in copy-in multi-component starter blocks (`auth-card`, `sidebar-shell`, `settings-panel`).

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
