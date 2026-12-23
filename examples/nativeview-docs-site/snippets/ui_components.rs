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

// region: fluid_slider
#[component]
pub fn AudioControls() -> impl View {
    let volume = Signal::new(65.0_f64);
    let balance = Signal::new(0.0_f64);
    let preset = Signal::new(50.0_f64);

    view! {
        Col(gap: 12.0) {
            Slider(
                value: volume,
                min: 0.0,
                max: 100.0,
                step: 0.0,
                style: SliderStyle::Fluid,
                label: "Volume",
                show_value: true,
                leading: AnyView::new(view! { Text("-") }),
                trailing: AnyView::new(view! { Text("+") }),
                on_change: move |v: f64| volume.set(v),
            )
            Slider(
                value: balance,
                min: -50.0,
                max: 50.0,
                step: 0.0,
                neutral_value: 0.0,
                style: SliderStyle::Fluid,
                label: "Balance",
                on_change: move |v: f64| balance.set(v),
            )
            Slider(
                value: preset,
                min: 0.0,
                max: 100.0,
                tick_count: 5u16,
                snap_to_ticks: true,
                style: SliderStyle::Fluid,
                label: "Level",
                on_change: move |v: f64| preset.set(v),
            )
        }
    }
}
// endregion: fluid_slider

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

// region: docked_sheet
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
}
// endregion: docked_sheet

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
