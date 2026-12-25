//! Starter block: Preferences settings panel (`settings-panel`).
//! Composes `nativeview_ui::{Card, CardHeader, CardTitle, CardDescription, CardContent, CardFooter, Switch, Button}`.

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_ui::{
    Button, Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle, Switch,
};
use nativeview_view::{component, AnyView, Node, Text, View};

/// Preferences card toggling push notification settings and invoking `on_save`.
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
                                .child(
                                    CardTitle::builder()
                                        .children(AnyView::new(Text("Preferences")))
                                        .build(),
                                )
                                .child(
                                    CardDescription::builder()
                                        .children(AnyView::new(Text(
                                            "Manage workspace notifications.",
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
                                .class(tw!("flex-row items-center justify-between gap-4"))
                                .child(Text("Push notifications").class(tw!("text-sm font-medium")))
                                .child(
                                    Switch::builder()
                                        .checked(move || notifications.get())
                                        .accessibility_label("Push notifications")
                                        .on_change(Callback::new(move |next| {
                                            notifications.set(next);
                                        }))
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
