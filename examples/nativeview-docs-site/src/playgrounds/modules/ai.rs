//! Interactive playground for `ai`: offline contextual smart replies.

use nativeview_ai::{AiLocality, HeuristicSmartReplyProvider, SmartReplyEntry, SmartReplyRequest};
use nativeview_reactive::{LocalSignal, untrack};
use nativeview_ui::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Input};
use nativeview_view::{AnyView, For, View, component, view};

use super::{
    card_style, demo_root, header_row_style, label_text_style, muted_text_style, row_wrap_style,
};

pub const MODULE_AI_SOURCE: &str = r#"use nativeview_ai::{
    AiLocality, HeuristicSmartReplyProvider, SmartReplyEntry, SmartReplyRequest,
};
use nativeview_reactive::LocalSignal;
use nativeview_ui::{Button, Input};
use nativeview_view::{component, view, For, View};

#[component]
pub fn SmartReplyDemo() -> impl View {
    let message = LocalSignal::new("Coffee or tea?".to_owned());
    let replies = move || {
        let req = SmartReplyRequest::new(vec![SmartReplyEntry::incoming("alex", message.get(), 0)])
            .with_max_suggestions(3)
            .with_locality(AiLocality::LocalOnly);
        HeuristicSmartReplyProvider::new()
            .suggest_sync(&req)
            .into_iter()
            .map(|s| s.text)
            .collect::<Vec<String>>()
    };

    view! {
        Input(
            label: "Incoming message",
            value: move || message.get(),
            on_change: move |v: String| message.set(v),
        )
        {For::new(replies, |text| text.clone(), |row| {
            view! { Button { Text(move || row.get()) } }
        })}
    }
}"#;

/// Sample incoming messages covering the heuristic categories (choice, scheduling, thanks, apology).
const PRESETS: [&str; 4] = [
    "Coffee or tea?",
    "Can we meet tomorrow at 10?",
    "Thanks for reviewing the PR!",
    "Sorry, I'm running late.",
];

fn suggest(message: &str) -> Vec<String> {
    let req = SmartReplyRequest::new(vec![
        SmartReplyEntry::incoming("alex", message, 0).with_sender_name("Alex"),
    ])
    .with_max_suggestions(3)
    .with_locality(AiLocality::LocalOnly);
    HeuristicSmartReplyProvider::new()
        .suggest_sync(&req)
        .into_iter()
        .map(|s| s.text)
        .collect()
}

#[component]
pub fn ModuleAiDemo() -> impl View {
    let message = LocalSignal::new(PRESETS[0].to_owned());
    let sent = LocalSignal::new(None::<String>);
    let replies = move || suggest(&message.get());

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Badge(
                test_id: "pg-mod-ai-locality",
                label: "LocalOnly · HeuristicSmartReplyProvider",
                variant: BadgeVariant::Accent,
            )
            Badge(
                test_id: "pg-mod-ai-count",
                label: move || format!("{} suggestions", replies().len()),
                variant: BadgeVariant::Neutral,
            )
        }
    });

    let presets: Vec<AnyView> = PRESETS
        .iter()
        .enumerate()
        .map(|(i, preset)| {
            let preset = *preset;
            AnyView::new(view! {
                Button(
                    test_id: format!("pg-mod-ai-preset-{i}"),
                    variant: move || if message.get() == preset { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        message.set(preset.to_owned());
                        sent.set(None);
                    },
                ) {
                    Text(preset)
                }
            })
        })
        .collect();

    let body = AnyView::new(view! {
        Node(style: card_style) {
            Node(style: row_wrap_style()) {
                {presets}
            }
            Input(
                test_id: "pg-mod-ai-message",
                label: "Incoming message from Alex",
                placeholder: "Type a message...",
                value: move || message.get(),
                on_change: move |v: String| {
                    message.set(v);
                    sent.set(None);
                },
            )
            Text("Suggested replies", style: muted_text_style)
            Node(test_id: "pg-mod-ai-replies", style: row_wrap_style()) {
                {For::new(
                    move || replies().into_iter().enumerate().collect::<Vec<_>>(),
                    // Key by slot and text: every row's `test_id` index stays exact.
                    |slot: &(usize, String)| slot.clone(),
                    move |row| {
                        let (index, text) = untrack(|| row.get());
                        let reply = text.clone();
                        view! {
                            Button(
                                test_id: format!("pg-mod-ai-reply-{index}"),
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                on_press: move |()| sent.set(Some(reply.clone())),
                            ) {
                                Text(text)
                            }
                        }
                    },
                )}
            }
            Text(
                move || match sent.get() {
                    Some(reply) => format!("You replied: {reply}"),
                    None if replies().is_empty() => "No suggestion for this message.".to_owned(),
                    None => "Tap a suggestion to reply.".to_owned(),
                },
                test_id: "pg-mod-ai-sent",
                style: label_text_style,
            )
        }
    });

    demo_root("pg-mod-ai-root", vec![header, body])
}
