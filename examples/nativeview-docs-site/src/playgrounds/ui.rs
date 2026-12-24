//! Interactive `"ui-components"` demo: a small realistic settings card built with
//! `nativeview-ui` (`Card`, `Input`, `Switch`, `Button`, `Dialog`, and `ToastProvider`).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::Signal;
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Button, ButtonSlots, ButtonVariant, Card, Col, Dialog, Input, Row, Separator, Switch,
    ToastProvider, ToastSlots, ToastViewport, use_theme, use_toast,
};
use nativeview_view::{Node, Text, View, component};

pub const UI_COMPONENTS_SOURCE: &str = r#"use nativeview_reactive::Signal;
use nativeview_ui::prelude::*;
use nativeview_view::{View, component, view};

#[component]
pub fn ProjectSettings() -> impl View {
    let name = Signal::new(String::from("Ada"));
    let notifications = Signal::new(true);
    let confirm_delete = Signal::new(false);
    let toast = use_toast();

    view! {
        Card {
            Col(gap: 16.0) {
                Input(
                    label: "Display name",
                    value: move || name.get(),
                    on_change: move |text| name.set(text),
                )
                Switch(
                    label: "Email notifications",
                    checked: move || notifications.get(),
                    on_change: move |on| notifications.set(on),
                )
                Row(gap: 8.0) {
                    Button(
                        label: "Delete project",
                        variant: ButtonVariant::Ghost,
                        on_press: move |()| confirm_delete.set(true),
                    )
                    Button(
                        label: "Save",
                        variant: ButtonVariant::Primary,
                        on_press: move |()| {
                            toast.success("Changes saved");
                        },
                    )
                }
            }
        }
        Dialog(
            open: move || confirm_delete.get(),
            title: "Delete this project?",
            description: "This removes all files and cannot be undone.",
            on_open_change: move |next| confirm_delete.set(next),
        ) {
            Row(gap: 8.0) {
                Button(
                    label: "Cancel",
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| confirm_delete.set(false),
                )
                Button(
                    label: "Delete",
                    variant: ButtonVariant::Destructive,
                    on_press: move |()| {
                        confirm_delete.set(false);
                        toast.warning("Project deleted");
                    },
                )
            }
        }
    }
}"#;

#[component]
pub fn UiComponentsDemo() -> impl View {
    ToastProvider::new()
        .max_visible(3)
        .render_viewport(false)
        .children((
            UiComponentsCard::new(),
            ToastViewport::new()
                .test_id("pg-ui-toast-viewport")
                .slots(ToastSlots {
                    item: tw!("border border-border rounded-lg shadow-none"),
                    ..Default::default()
                }),
        ))
}

#[component]
fn UiComponentsCard() -> impl View {
    let name = Signal::new(String::from("Ada"));
    let notifications = Signal::new(true);
    let confirm_delete = Signal::new(false);
    let toast = use_toast();

    Node::new()
        .test_id("pg-ui-root")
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
                        .max_width_px(420.0)
                        .padding(20.0)
                        .gap(16.0),
                )
                .children((
                    Col::new().gap(4.0).children((
                        Text("Project settings").style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.body.size)
                                .font_weight(600)
                                .color(theme.text.primary)
                        }),
                        Text("Update your profile details and notification preferences.").style(
                            move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .color(theme.text.secondary)
                            },
                        ),
                    )),
                    Input::new()
                        .test_id("pg-ui-input")
                        .label("Display name")
                        .placeholder("Enter a display name")
                        .value(move || name.get())
                        .on_change(move |v: String| {
                            let _ = name.set_str(&v);
                        }),
                    Switch::new()
                        .test_id("pg-ui-switch")
                        .label("Email notifications")
                        .checked(move || notifications.get())
                        .on_change(move |v: bool| notifications.set(v)),
                    Separator::new(),
                    Row::new()
                        .gap(8.0)
                        .nv_style(
                            TypedStyle::row()
                                .width_pct(100.0)
                                .justify_content(FlexJustify::FlexEnd)
                                .align_items(FlexAlign::Center)
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(8.0),
                        )
                        .children((
                            Button::new()
                                .test_id("pg-ui-delete")
                                .label("Delete project")
                                .variant(ButtonVariant::Ghost)
                                .slots(ButtonSlots {
                                    root: tw!("h-9 min-h-9 py-0 px-3 hover:bg-destructive-subtle"),
                                    label: tw!("text-sm font-medium text-destructive-text"),
                                    ..Default::default()
                                })
                                .on_press(move |()| confirm_delete.set(true)),
                            Button::new()
                                .test_id("pg-ui-save")
                                .label("Save")
                                .variant(ButtonVariant::Primary)
                                .slots(ButtonSlots {
                                    root: tw!("h-9 min-h-9 py-0 px-4"),
                                    label: tw!("text-sm font-medium"),
                                    ..Default::default()
                                })
                                .on_press(move |()| {
                                    toast.success("Changes saved");
                                }),
                        )),
                )),
        )
        .child(
            Dialog::new(move || confirm_delete.get())
                .test_id("pg-ui-confirm-dialog")
                .title("Delete this project?")
                .description("This removes all files and cannot be undone.")
                .previous_focus("pg-ui-delete")
                .on_open_change(move |next: bool| confirm_delete.set(next))
                .children(move || {
                    Row::new()
                        .gap(8.0)
                        .nv_style(
                            TypedStyle::row()
                                .width_pct(100.0)
                                .justify_content(FlexJustify::FlexEnd)
                                .gap(8.0),
                        )
                        .children((
                            Button::new()
                                .test_id("pg-ui-confirm-cancel")
                                .label("Cancel")
                                .variant(ButtonVariant::Secondary)
                                .slots(ButtonSlots {
                                    root: tw!("h-9 min-h-9 py-0 px-4"),
                                    label: tw!("text-sm font-medium"),
                                    ..Default::default()
                                })
                                .on_press(move |()| confirm_delete.set(false)),
                            Button::new()
                                .test_id("pg-ui-confirm-delete")
                                .label("Delete")
                                .variant(ButtonVariant::Destructive)
                                .slots(ButtonSlots {
                                    root: tw!("h-9 min-h-9 py-0 px-4"),
                                    label: tw!("text-sm font-medium"),
                                    ..Default::default()
                                })
                                .on_press(move |()| {
                                    confirm_delete.set(false);
                                    toast.warning("Project deleted");
                                }),
                        ))
                }),
        )
}
