//! Starter block: Sign-in authentication card (`auth-card`).
//! Composes `nativeview_ui::{Card, CardHeader, CardTitle, CardDescription, CardContent, CardFooter, Input, Button}`.

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_ui::{
    Button, Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle, Input,
};
use nativeview_view::{component, AnyView, Node, Text, View};

/// Sign-in authentication card collecting email and password and invoking `on_submit`.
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
                                .child(
                                    CardTitle::builder()
                                        .children(AnyView::new(Text("Sign in")))
                                        .build(),
                                )
                                .child(
                                    CardDescription::builder()
                                        .children(AnyView::new(Text(
                                            "Enter your credentials to continue.",
                                        )))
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
                                        .value(move || email.get())
                                        .placeholder("you@example.com")
                                        .on_change(Callback::new(move |v| email.set(v)))
                                        .build(),
                                )
                                .child(
                                    Input::builder()
                                        .value(move || password.get())
                                        .placeholder("Password")
                                        .secure(true)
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
