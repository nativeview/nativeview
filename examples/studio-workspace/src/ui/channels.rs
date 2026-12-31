//! Messaging channel views (`# engineering` & `# design-sync`) built on shared `nativeview-ui`
//! components (`Card`, `Button`, `Input`, `Separator`) with reaction buttons, real `TextInput`
//! composer, and quick-reply chips.
//!
//! [`ChannelView`] subscribes to the `channels` domain and [`ChannelComposer`] to
//! `channel_drafts`, so typing updates ONLY the composer; each [`MessageCard`] receives a
//! `ReadSignal<ChatMessage>` so a reaction updates one card without remounting siblings.

use nativeview_app::use_direct_host;
use nativeview_haptics::ImpactStyle;
use nativeview_reactive::ReadSignal;
use nativeview_style::{cn, tw, TypedStyle};
use nativeview_ui::parts::InteractionProps;
use nativeview_ui::{
    Button, ButtonSize, ButtonVariant, Card, CardVariant, Image, ImageFit, Input, Separator,
};
use nativeview_view::{For, View, component, view};

use crate::assets::avatar_for_author;
use crate::direct_host;
use crate::state::{ChannelKind, ChatMessage};
use crate::theme::{author_tone, badge_min_w};
use crate::ui::store::use_studio;
use crate::ui::style::{scroll_mod, studio_control_class, use_studio_style};

#[component]
pub(crate) fn ChannelView(ch: ChannelKind) -> impl View {
    let store = use_studio();

    view! {
        Node(
            with: scroll_mod(),
            class: "w-full flex-1 flex-col gap-2",
            style: move || use_studio_style().xray_row(),
        ) {
            {For::new(
                move || {
                    store.channels.with(|channels| match ch {
                        ChannelKind::Engineering => channels.eng_messages.iter().cloned().collect(),
                        ChannelKind::Design => channels.design_messages.iter().cloned().collect(),
                    })
                },
                |msg: &ChatMessage| msg.id,
                move |msg_sig| view! { MessageCard(ch: ch, msg: msg_sig) },
            )}
        }
        ChannelComposer(ch: ch)
    }
}

/// Message composer and quick replies: the only channel part subscribed to `channel_drafts`.
#[component]
fn ChannelComposer(ch: ChannelKind) -> impl View {
    let store = use_studio();
    let host = use_direct_host();

    let chip_class = cn((
        tw!("flex-1 h-[26px] min-h-[26px] px-0.5 bg-card border border-border rounded-md"),
        studio_control_class(false, false),
    ));

    let quick_replies = [
        ("reply-ship", "Ship It", "Ship It - all checks green!"),
        ("reply-bench", "Run Benches", "Run Benches - checking p99."),
        ("reply-lgtm", "LGTM", "LGTM - clean single-ABI PR."),
    ]
    .into_iter()
    .map(|(tid, chip_label, reply_body)| {
        let host_qr = host.clone();
        let cls = chip_class.clone();
        view! {
            Button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                test_id: tid,
                with: || InteractionProps::new().keep_focus_on_press(true),
                class: cls,
                nv_style: move || use_studio_style().xray_control(),
                on_press: move |()| {
                    store.update(|st| st.send_quick_reply(ch, reply_body));
                    let services = store.services();
                    direct_host::haptic_impact(
                        Some(&host_qr),
                        Some(services.slots()),
                        ImpactStyle::Light,
                    );
                },
            ) {
                Text(chip_label)
            }
        }
    })
    .collect::<Vec<_>>();

    let host_sub = host.clone();
    let host_send = host;

    view! {
        Card(
            variant: CardVariant::Outlined,
            class: "w-full shrink-0 p-2 gap-1.5 bg-surface rounded-md border border-border",
            nv_style: move || use_studio_style().xray_card(),
        ) {
            Node(class: "w-full shrink-0 flex-row items-center gap-1.5") {
                Node(class: "flex-1") {
                    Input(
                        test_id: "chat-composer-input",
                        placeholder: format!("Message {}...", ch.tag()),
                        value: move || {
                            store.channel_drafts.with(|drafts| match ch {
                                ChannelKind::Engineering => drafts.eng_draft.clone(),
                                ChannelKind::Design => drafts.design_draft.clone(),
                            })
                        },
                        accessibility_label: "Channel message input",
                        on_change: move |txt: String| {
                            store.update(|st| st.set_channel_draft(ch, txt));
                        },
                        on_submit: move |_: String| {
                            if store.update(|st| st.submit_channel_draft(ch)) {
                                let services = store.services();
                                direct_host::haptic_impact(
                                    Some(&host_sub),
                                    Some(services.slots()),
                                    ImpactStyle::Light,
                                );
                            }
                        },
                    )
                }
                Button(
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    test_id: "chat-composer-send",
                    with: || InteractionProps::new().keep_focus_on_press(true),
                    class: "w-[54px] h-[34px] min-h-[34px] shrink-0 px-0.5 rounded-md",
                    on_press: move |()| {
                        if store.update(|st| st.submit_channel_draft(ch)) {
                            let services = store.services();
                            direct_host::haptic_impact(
                                Some(&host_send),
                                Some(services.slots()),
                                ImpactStyle::Light,
                            );
                        }
                    },
                ) {
                    Text("Send")
                }
            }
            Separator()
            Text("QUICK REPLY", class: "text-[10px] text-muted-foreground uppercase")
            Node(class: "w-full shrink-0 flex-row gap-1.5") {
                {quick_replies}
            }
        }
    }
}

/// One chat message; the author chip wears the tone hashed from the author name (`author_tone`).
#[component]
fn MessageCard(ch: ChannelKind, msg: ReadSignal<ChatMessage>) -> impl View {
    let store = use_studio();
    let host = use_direct_host();
    let initial = msg.peek();
    let mid = initial.id;
    let avatar_src = avatar_for_author(&initial.author);

    view! {
        Card(
            variant: CardVariant::Elevated,
            padding: move || use_studio_style().m.card_pad as f32,
            gap: move || use_studio_style().m.card_gap as f32,
            class: "w-full shrink-0 bg-card rounded-lg border border-border",
            nv_style: move || use_studio_style().xray_card(),
        ) {
            Node(
                class: "w-full shrink-0 flex-row justify-between items-center",
                style: move || use_studio_style().xray_row(),
            ) {
                Node(class: "flex-row items-center gap-1.5") {
                    Image(
                        test_id: format!("msg-avatar-{mid}"),
                        src: avatar_src,
                        alt: move || Some(msg.with(|m| m.author.clone())),
                        fit: ImageFit::Cover,
                        accessibility_label: move || {
                            Some(msg.with(|m| format!("Author avatar {}", m.author)))
                        },
                        nv_style: move || {
                            let s = use_studio_style();
                            TypedStyle::new()
                                .width_px(18.0)
                                .height_px(18.0)
                                .flex_shrink(0.0)
                                .radius(9.0)
                                .border(1.0, s.t.border.default)
                        },
                    )
                    Node(
                        class: "h-5 shrink-0 justify-center items-center px-1.5 rounded-full",
                        style: move || {
                            let s = use_studio_style();
                            let (min_w, author) = msg.with(|m| {
                                (badge_min_w(&m.author) as f32, author_tone(&s.t, &m.author))
                            });
                            TypedStyle::new()
                                .min_width_px(min_w)
                                .bg(author.subtle)
                                .border(1.0, author.border)
                        },
                    ) {
                        Text(
                            move || msg.with(|m| m.author.clone()),
                            class: "text-[10px] font-semibold",
                            style: move || {
                                let s = use_studio_style();
                                let author = msg.with(|m| author_tone(&s.t, &m.author));
                                TypedStyle::new().color(author.text)
                            },
                        )
                    }
                    Text(
                        move || msg.with(|m| m.timestamp.clone()),
                        class: "text-[10px] text-muted-foreground",
                    )
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: format!("msg-react-{mid}"),
                    class: cn((
                        tw!("w-[60px] h-6 min-h-6 shrink-0 px-0.5"),
                        studio_control_class(true, true),
                    )),
                    nv_style: move || use_studio_style().xray_control(),
                    on_press: move |()| {
                        store.update(|st| st.react_message(ch, mid));
                        let services = store.services();
                        direct_host::haptic_selection(Some(&host), Some(services.slots()));
                    },
                ) {
                    Text(move || format!("+1  {}", msg.with(|m| m.reactions)))
                }
            }
            Text(
                move || msg.with(|m| m.body.clone()),
                class: "text-[11px] text-foreground",
            )
        }
    }
}
