//! Messaging channel views (`# engineering` & `# design-sync`) built on shared `nativeview-ui`
//! components (`Card`, `Button`, `Input`, `Separator`) with reaction buttons, real `TextInput`
//! composer, and quick-reply chips.
//!
//! [`ChannelView`] subscribes to the `channels` domain and [`ChannelComposer`] to
//! `channel_drafts`, so typing updates ONLY the composer; each [`MessageCard`] receives a
//! `ReadSignal<ChatMessage>` so a reaction updates one card without remounting siblings.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::use_direct_host;
use nativeview_haptics::ImpactStyle;
use nativeview_reactive::ReadSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{
    Button, ButtonSize, ButtonVariant, Card, CardVariant, Image, ImageFit, Input, Separator,
};
use nativeview_view::{For, View, component, view};

use crate::assets::avatar_for_author;
use crate::direct_host;
use crate::state::{ChannelKind, ChatMessage};
use crate::theme::{author_tone, badge_min_w};
use crate::ui::store::use_studio;
use crate::ui::style::{
    StudioStyleExt, fixed_dims, flex_dims, row_between, row_center, scroll_mod, text_style,
    use_studio_style,
};

#[component]
pub(crate) fn ChannelView(ch: ChannelKind) -> impl View {
    let store = use_studio();

    view! {
        Node(
            with: scroll_mod(),
            style: move || {
                let s = use_studio_style();
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_1()
                    .flex_col()
                    .gap(s.m.list_gap as f32)
                    .outline(s.row())
            },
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

    let chip_style = move || {
        let s = use_studio_style();
        s.compact_control(flex_dims(26.0), 2, s.m.button_radius, None)
            .bg(s.t.surface.raised)
            .outline(s.control(false))
    };

    let quick_replies = [
        ("reply-ship", "Ship It", "Ship It - all checks green!"),
        ("reply-bench", "Run Benches", "Run Benches - checking p99."),
        ("reply-lgtm", "LGTM", "LGTM - clean single-ABI PR."),
    ]
    .into_iter()
    .map(|(tid, chip_label, reply_body)| {
        let host_qr = host.clone();
        view! {
            Button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                test_id: tid,
                nv_style: chip_style,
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
            padding: 8.0,
            gap: 6.0,
            nv_style: move || {
                let s = use_studio_style();
                s.card_surface(8, 6, s.t.surface.base, s.m.button_radius)
            },
        ) {
            Node(style: row_center(6.0).width_pct(100.0).flex_shrink(0.0)) {
                Node(style: TypedStyle::new().flex_1()) {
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
                    nv_style: move || {
                        let s = use_studio_style();
                        s.compact_control(fixed_dims(54.0, 34.0), 2, s.m.button_radius, None)
                    },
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
            Text(
                "QUICK REPLY",
                style: move || text_style(use_studio_style().t.text.tertiary, 10.0),
            )
            Node(style: TypedStyle::new().width_pct(100.0).flex_shrink(0.0).flex_row().gap(6.0)) {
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
            nv_style: move || {
                let s = use_studio_style();
                s.card_surface(s.m.card_pad, s.m.card_gap, s.t.surface.raised, s.m.card_radius)
            },
        ) {
            Node(style: move || row_between().outline(use_studio_style().row())) {
                Node(style: row_center(6.0)) {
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
                        style: move || {
                            let s = use_studio_style();
                            let (min_w, author) = msg.with(|m| {
                                (badge_min_w(&m.author) as f32, author_tone(&s.t, &m.author))
                            });
                            TypedStyle::new()
                                .min_width_px(min_w)
                                .height_px(20.0)
                                .flex_shrink(0.0)
                                .justify_content(FlexJustify::Center)
                                .align_items(FlexAlign::Center)
                                .padding_x(6.0)
                                .bg(author.subtle)
                                .radius(s.m.pill_radius as f32)
                                .border(1.0, author.border)
                        },
                    ) {
                        Text(
                            move || msg.with(|m| m.author.clone()),
                            style: move || {
                                let s = use_studio_style();
                                let author = msg.with(|m| author_tone(&s.t, &m.author));
                                text_style(author.text, 10.0).font_weight(600)
                            },
                        )
                    }
                    Text(
                        move || msg.with(|m| m.timestamp.clone()),
                        style: move || text_style(use_studio_style().t.text.tertiary, 10.0),
                    )
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: format!("msg-react-{mid}"),
                    nv_style: move || {
                        let s = use_studio_style();
                        s.compact_control(fixed_dims(60.0, 24.0), 2, s.m.pill_radius, None)
                            .bg(s.t.status.accent.subtle)
                            .outline(s.control(true))
                    },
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
                style: move || text_style(use_studio_style().t.text.primary, 11.0),
            )
        }
    }
}
