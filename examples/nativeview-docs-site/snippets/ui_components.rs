//! Compiled source for the code blocks on `docs/content/guides/ui-components.mdx`.

use nativeview_reactive::Signal;
use nativeview_ui::prelude::*;
use nativeview_view::{View, component, view};

// region: mount_surface
#[component]
pub fn ActionBarApp() -> impl View {
    view! {
        UiProvider {
            Row(gap: 8.0) {
                Button(label: "Save", variant: ButtonVariant::Primary)
                Button(label: "Cancel", variant: ButtonVariant::Secondary)
            }
        }
    }
}
// endregion: mount_surface

// region: provider
#[component]
pub fn App() -> impl View {
    view! {
        UiProvider {
            ToastProvider {
                SettingsScreen()
            }
        }
    }
}
// endregion: provider

// region: buttons
#[component]
pub fn ProjectActions() -> impl View {
    view! {
        Row(gap: 8.0) {
            Button(label: "Save", variant: ButtonVariant::Primary, on_press: move |()| save())
            Button(label: "Cancel", variant: ButtonVariant::Secondary, on_press: move |()| cancel())
            Button(label: "Delete project", variant: ButtonVariant::Destructive, on_press: move |()| delete())
        }
    }
}
// endregion: buttons

// region: form
#[component]
pub fn SettingsScreen() -> impl View {
    let name = Signal::new(String::from("Ada"));
    let notifications = Signal::new(true);

    view! {
        Card {
            Col(gap: 12.0) {
                Input(label: "Display name", value: name, on_change: move |text| name.set(text))
                Switch(
                    label: "Email notifications",
                    checked: notifications,
                    on_change: move |on| notifications.set(on),
                )
            }
        }
    }
}
// endregion: form

// region: dialog
#[component]
pub fn DeleteProjectButton() -> impl View {
    let open = Signal::new(false);

    view! {
        Button(label: "Delete project", variant: ButtonVariant::Destructive, on_press: move |()| open.set(true))
        Dialog(
            open: open,
            title: "Delete this project?",
            description: "This removes all files and cannot be undone.",
            on_open_change: move |next| open.set(next),
        ) {
            Row(gap: 8.0) {
                Button(label: "Cancel", variant: ButtonVariant::Secondary, on_press: move |()| open.set(false))
                Button(label: "Delete", variant: ButtonVariant::Destructive, on_press: move |()| {
                    delete();
                    open.set(false);
                })
            }
        }
    }
}
// endregion: dialog

// region: toast
#[component]
pub fn SaveButton() -> impl View {
    let toast = use_toast();

    view! {
        Button(label: "Save", on_press: move |()| {
            save();
            toast.success("Changes saved");
        })
    }
}
// endregion: toast

fn save() {}
fn cancel() {}
fn delete() {}
