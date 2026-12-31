//! Starter block: AI-agent / assistant chat thread (`ai-chat-thread`).
//! Composes `nativeview_ui::{Card, Badge, Input, Button}`.

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_ui::parts::InteractionProps;
use nativeview_ui::{Badge, Button, Card, CardContent, CardFooter, CardHeader, CardTitle, Input};
use nativeview_view::{component, AnyView, For, Node, Prop, Text, View};

/// One message turn rendered in [`AiChatThread`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    /// Speaker label (`"user"`, `"assistant"`, etc.).
    pub role: String,
    /// Message text body.
    pub text: String,
}

/// Assistant chat thread block with transcript, status badge, and message composer.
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
                    .child(Badge::builder().label(move || msg_sig.get().1.role).build())
                    .child(
                        Text(move || msg_sig.get().1.text).class(tw!("text-sm text-foreground")),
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
        .test_id("ai-chat-send")
        .with(|| InteractionProps::new().keep_focus_on_press(true))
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
                                .child(
                                    CardTitle::builder()
                                        .children(AnyView::new(Text(title)))
                                        .build(),
                                )
                                .child(
                                    Badge::builder()
                                        .label(move || {
                                            if streaming.get() {
                                                "Streaming"
                                            } else {
                                                "Ready"
                                            }
                                        })
                                        .build(),
                                ),
                        ))
                        .build(),
                )
                .child(
                    CardContent::builder()
                        .children(AnyView::new(transcript))
                        .build(),
                )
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
