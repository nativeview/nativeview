//! Compiled source for the code blocks on `docs/content/guides/ui-components.mdx`.

use nativeview_motion::content::{ContentTransition, TransitionText};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_ui::components::passage_links::{LinkSide, PassageLinks, use_passage_links};
use nativeview_ui::prelude::*;
use nativeview_ui::{AutoResizeTextarea, Avatar, AvatarGroup, Dial, DialMarker, DialPaint, ScrollAway};
use nativeview_view::{AnyView, Node, ScrollProps, Text, View, component, view};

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
    let dock = use_sheet_dock("mail-compose-draft");
    let title = move || {
        let s = subject.get();
        if s.trim().is_empty() { String::from("New message") } else { s }
    };

    view! {
        Button(
            test_id: "compose-btn",
            label: move || if has_draft.get() && !open.get() { "Resume draft" } else { "New message" },
            variant: ButtonVariant::Primary,
            on_press: move |()| { has_draft.set(true); open.set(true); },
        )
        if has_draft.get() {
            SheetDock(test_id: "compose-dock", dock: dock, floating: true, on_press: move |()| open.set(true)) {
                Text(title)
            }
        }
        Sheet(
            open: open, edge: SheetEdge::Bottom, dock: dock, title: title, close_label: "Discard",
            close_on_escape: false, close_on_backdrop: false,
            previous_focus: move || Some(if dock.is_docked() { "compose-dock" } else { "compose-btn" }),
            on_open_change: move |next| open.set(next),
            on_dock: move |()| has_draft.set(true),
            on_close: move |()| { has_draft.set(false); subject.set(String::new()); },
        ) {
            Col(gap: 12.0) {
                Input(label: "Subject", placeholder: "Quarterly update", value: subject, on_change: move |s| subject.set(s))
                Button(label: "Dock", variant: ButtonVariant::Secondary, on_press: move |()| dock.minimize())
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

// region: growing_field
#[component]
pub fn CommentField() -> impl View {
    let comment = LocalSignal::new(String::new());

    AutoResizeTextarea::builder()
        .accessibility_label("Comment")
        .placeholder("Write a comment")
        .value(move || comment.get())
        .on_change(move |text: String| comment.set(text))
        .build()
}
// endregion: growing_field

// region: pin_input
#[component]
pub fn VerifyEmailCode() -> impl View {
    let code = LocalSignal::new(String::new());
    let status = LocalSignal::new(PinInputStatus::Idle);

    view! {
        PinInput(
            label: "Verification code",
            length: 6,
            groups: PinInputGroupSpec::Uniform(3),
            variant: PinInputVariant::GroupedPills,
            value: move || Some(code.get()),
            status: status,
            on_value_change: move |next: String| code.set(next),
            on_complete: move |_submitted: String| status.set(PinInputStatus::Verifying),
        )
    }
}
// endregion: pin_input

// region: passage_links
/// One text, a paragraph per passage. The key says which paragraph of the other text belongs to it.
fn text_pane(links: PassageLinks, side: LinkSide, paragraphs: [&'static str; 2]) -> impl View {
    let rows: Vec<AnyView> = paragraphs
        .into_iter()
        .enumerate()
        .map(|(index, words)| {
            let key = format!("paragraph-{index}");
            let picked = key.clone();
            let row = Node::new().on_press(move |_| links.align(side, &picked)).child(Text(words));
            AnyView::new(links.passage(side, key, row))
        })
        .collect();
    let content = links.content(side, Node::new().style(TypedStyle::col()).child(rows));
    links.surface(side, Node::new().style(TypedStyle::col().flex_1().height_px(320.0)).child(content))
}

#[component]
pub fn Translation() -> impl View {
    let links = use_passage_links();

    Node::new()
        .style(TypedStyle::row().gap(24.0))
        .child(text_pane(links, LinkSide::Start, ["Good morning.", "How are you?"]))
        .child(text_pane(links, LinkSide::End, ["Guten Morgen.", "Wie geht es dir?"]))
}
// endregion: passage_links

// region: avatar
#[component]
pub fn Author() -> impl View {
    Node::new()
        .style(TypedStyle::row().gap(8.0))
        .child(Avatar::builder().name("Ada Lovelace").decorative(true).build())
        .child(Text("Ada Lovelace"))
}

#[component]
pub fn WhoIsHere() -> impl View {
    let here = LocalSignal::new(vec!["Ada Lovelace".into(), "Alan Turing".into()]);

    AvatarGroup::builder().names(move || here.get()).max(4).build()
}
// endregion: avatar

// region: scroll_away
#[component]
pub fn Article() -> impl View {
    let bars = ScrollAway::new().only(MediaQuery::max_width(700));

    Node::new()
        .style(TypedStyle::new().flex_col().height_pct(100.0).position_relative().overflow_clip())
        .child(bars.bar(0, Text("My article")))
        .child(
            Node::new()
                .with(ScrollProps::new())
                .style(move || bars.stop_below(TypedStyle::new().flex_grow(1.0).min_height_px(0.0)))
                .on_scroll(move |cx| bars.scrolled_to(cx.event().y()))
                .child(
                    Node::new()
                        .style(move || bars.room(TypedStyle::new(), 16.0))
                        .child(Text("A long text …")),
                ),
        )
}
// endregion: scroll_away

fn save() {}
fn cancel() {}
fn delete() {}

// region: dial
#[component]
pub fn BatteryDial(percent: Signal<f32>) -> impl View {
    view! {
        Dial(
            value: percent,
            max: 100.0,
            size_px: 96.0,
            label: "Battery",
            value_text: move || format!("{:.0} percent", percent.get()),
            caption: AnyView::new(Text("%")),
        ) {
            {TransitionText::new(move || format!("{:.0}", percent.get()), ContentTransition::numeric())}
        }
    }
}
// endregion: dial

// region: dial_origin
#[component]
pub fn PriceDial(price: Signal<f32>, close: f32) -> impl View {
    view! {
        Dial(
            value: price,
            min: close * 0.9,
            max: close * 1.1,
            origin: Some(close),
            fill: move || Some(DialPaint::Solid(use_theme().status.success.solid)),
            fill_below: move || Some(DialPaint::Solid(use_theme().status.danger.solid)),
            marker: DialMarker::Dot,
            label: "Share price",
        )
    }
}
// endregion: dial_origin
