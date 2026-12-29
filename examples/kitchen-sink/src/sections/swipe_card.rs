//! Swipe card (Overview section): rows that a finger pulls aside to show an action. A press opens them too, for people
//! without a touch screen.

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_interop::traits::{use_trait, Locale};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_ui::parts::InteractionProps;
use nativeview_ui::primitives::use_swipe_reveal;
use nativeview_ui::{use_theme, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, For, Node, Prop, Text, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

const MESSAGES: [&str; 4] =
    ["The offer for the second site", "Lunch on Thursday?", "Your invoice for December", "Photos of the new office"];
const ACTION: f32 = 88.0;

#[component]
fn Message(at: usize, pseudo: Prop<bool>, on_archive: Callback<usize>) -> impl View {
    let pseudo = pseudo.into_copy();
    let is_rtl = || use_trait::<Locale>().is_rtl();
    let swipe = use_swipe_reveal(ACTION);
    let front = Node::new()
        .test_id(format!("ks-swipe-row-{at}-front"))
        .style(|| {
            let theme = use_theme();
            TypedStyle::row()
                .align_items(FlexAlign::Center)
                .width_pct(100.0)
                .min_height_px(48.0)
                .padding_x(14.0)
                .bg(theme.surface.base)
                .color(theme.text.primary)
        })
        .with(swipe.movement(is_rtl))
        .with(swipe.gesture(is_rtl, || ()))
        .child(Text(move || copy(MESSAGES[at], pseudo.get())));
    let archive = Node::new()
        .test_id(format!("ks-swipe-archive-{at}"))
        .style(move || {
            let theme = use_theme();
            let style = TypedStyle::row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .position_absolute()
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                // It grows with a row that is pulled further.
                .width_px(swipe.pulled().max(ACTION))
                .bg(theme.status.accent.solid)
                .color(theme.status.accent.on_solid);
            if is_rtl() { style.inset_left_px(0.0) } else { style.inset_right_px(0.0) }
        })
        .on_press(move |cx| {
            cx.stop_propagation();
            on_archive.call(at);
        })
        .child(Text(move || copy("Archive", pseudo.get())));
    Node::new()
        .test_id(format!("ks-swipe-row-{at}"))
        .with(InteractionProps::new().focusable(true).tab_index(0_i16))
        .style(|| {
            let line = use_theme().border.subtle;
            TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .overflow_clip()
                .border_bottom_width(1.0)
                .border_bottom_color(line)
        })
        .on_press(move |_| {
            if !swipe.takes_press() {
                swipe.set_open(true);
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| match cx.event().key() {
            "Delete" | "Backspace" => on_archive.call(at),
            "Enter" => swipe.set_open(!swipe.is_open()),
            _ => {}
        })
        .child(archive)
        .child(front)
}

/// Overview card: messages that can be swiped aside and archived.
#[component]
pub fn SwipeCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let all = || (0..MESSAGES.len()).collect::<Vec<_>>();
    let left = LocalSignal::new(all());
    let archive = Callback::new(move |at: usize| left.with_mut(|left| left.retain(|other| *other != at)));
    let rows = For::new(
        move || left.get(),
        |&at| at,
        move |at| Message::builder().at(at.peek()).pseudo(move || pseudo.get()).on_archive(archive).build(),
    );
    view! {
        DemoStage(test_id: "ks-swipe-card", title: move || Some(copy("Swipe a row aside", pseudo.get()))) {
            Text(
                move || copy("Pull a message with a finger, or press it, and archive it.", pseudo.get()),
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.tertiary),
            )
            Node(style: TypedStyle::col().width_pct(100.0)) { {rows} }
            Button(
                test_id: "ks-swipe-back",
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                on_press: move |()| left.set(all()),
            ) {
                Text(move || copy("Bring all back", pseudo.get()))
            }
        }
    }
}
