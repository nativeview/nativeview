//! `nativeview_ui::primitives::context_menu` in a chat: long-press or right-click a message to
//! react, reply, forward (contacts load on demand), mute, or delete it.

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::{tw, StyleSpec};
use nativeview_ui::primitives::context_menu::{
    self, AccessoryAlignment, AccessoryEdge, AccessoryLocation, AccessoryTransition,
    ContextMenuDeferred, ContextMenuItem, ContextMenuSpec, DeferredResolution, DeferredState,
    MenuAction, MenuActionAttributes, MenuElementSize, MenuItemState, MenuSubmenu, PreviewConfig,
};
use nativeview_ui::{
    use_toast, Button, ButtonSize, ButtonVariant, ListOption, PresentationPolicy, Pressable,
    SegmentedControl, ToastOptions, ToastVariant,
};
use nativeview_view::{component, view, AnyView, ChildrenFn, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;
use crate::shell::AppHandle;

const REPLY: u32 = 1;
const COPY: u32 = 2;
const PIN: u32 = 3;
const FORWARD: u32 = 10;
const COPY_LINK: u32 = 11;
const MUTE: u32 = 4;
const DELETE: u32 = 99;
const CONTACTS: u32 = 1;
const FIRST_CONTACT: u32 = 20;

const FORWARD_CONTACTS: [&str; 3] = ["Maya Lindqvist", "Jonas Weber", "Design team"];
const REACTIONS: [(&str, &str, &str); 5] = [
    ("like", "👍", "Like"),
    ("heart", "❤️", "Love"),
    ("laugh", "😂", "Laugh"),
    ("wow", "😮", "Surprised"),
    ("celebrate", "🎉", "Celebrate"),
];
const MODES: [(&str, &str, PresentationPolicy); 3] = [
    ("adaptive", "Adaptive", PresentationPolicy::ADAPTIVE),
    ("native", "Native", PresentationPolicy::NATIVE),
    ("custom", "Custom", PresentationPolicy::CUSTOM),
];

fn menu_class() -> StyleSpec {
    tw!("min-w-[220px] flex-col p-1 rounded-xl bg-popover border border-border shadow-lg focus-visible:outline-none")
}

fn item_class() -> StyleSpec {
    tw!("flex-row items-center justify-between gap-6 px-2 min-h-8 pointer-coarse:min-h-11 rounded-lg cursor-default focus-visible:outline-none hover:bg-accent focus:bg-accent active:bg-accent")
}

fn item_text() -> StyleSpec {
    tw!("text-sm text-foreground")
}

fn separator_class() -> StyleSpec {
    tw!("h-px mx-2 my-1 bg-border")
}

/// What the message menu changes.
#[derive(Clone, Copy)]
struct Message {
    pinned: LocalSignal<bool>,
    muted: LocalSignal<bool>,
    deleted: LocalSignal<bool>,
    reaction: LocalSignal<Option<&'static str>>,
}

const fn check(on: bool) -> MenuItemState {
    if on { MenuItemState::On } else { MenuItemState::Off }
}

fn message_menu(message: Message) -> ContextMenuSpec {
    let (pinned, muted) = (message.pinned.get(), message.muted.get());
    ContextMenuSpec::new(vec![
        MenuSubmenu::new(
            100,
            "",
            vec![
                MenuAction::new(REPLY, "Reply").icon("arrowshape.turn.up.left").into(),
                MenuAction::new(COPY, "Copy").icon("doc.on.doc").into(),
                MenuAction::new(PIN, if pinned { "Unpin" } else { "Pin" })
                    .icon(if pinned { "pin.fill" } else { "pin" })
                    .state(check(pinned))
                    .attributes(MenuActionAttributes::KEEPS_MENU_PRESENTED)
                    .into(),
            ],
        )
        .display_inline()
        .preferred_element_size(MenuElementSize::Small)
        .into(),
        MenuSubmenu::new(FORWARD, "Forward", vec![ContextMenuItem::Deferred { deferred_id: CONTACTS }])
            .icon("arrowshape.turn.up.right")
            .into(),
        MenuAction::new(COPY_LINK, "Copy link").icon("link").into(),
        MenuAction::new(MUTE, if muted { "Unmute thread" } else { "Mute thread" })
            .icon(if muted { "bell" } else { "bell.slash" })
            .into(),
        ContextMenuItem::Separator,
        MenuAction::new(DELETE, "Delete").icon("trash").destructive().into(),
    ])
}

fn contacts() -> Vec<ContextMenuItem> {
    (FIRST_CONTACT..)
        .zip(FORWARD_CONTACTS)
        .map(|(id, name)| {
            MenuAction::new(id, name)
                .icon(if name.ends_with("team") { "person.2" } else { "person" })
                .into()
        })
        .collect()
}

/// A chat message with a context menu, in every presentation mode.
#[component]
pub(super) fn ContextMenuShowcaseStage(handle: AppHandle) -> impl View {
    let toast = use_toast();
    let pseudo = move || handle.read_state().pseudo_locale;

    let mode = LocalSignal::new(MODES[0].0);
    let open = LocalSignal::new(false);
    let message = Message {
        pinned: LocalSignal::new(false),
        muted: LocalSignal::new(false),
        deleted: LocalSignal::new(false),
        reaction: LocalSignal::new(None),
    };
    let contacts_state = LocalSignal::new(DeferredState::Idle);
    let loaded_contacts = LocalSignal::new(Option::<Vec<ContextMenuItem>>::None);
    let load_contacts = move || {
        contacts_state.set(DeferredState::Ready);
        loaded_contacts.set(Some(contacts()));
    };

    let run = Callback::new(move |action: u32| {
        let note = match action {
            PIN => {
                message.pinned.set(!message.pinned.peek());
                return;
            }
            MUTE => {
                message.muted.set(!message.muted.peek());
                return;
            }
            DELETE => {
                message.deleted.set(true);
                return;
            }
            REPLY => "Reply started".to_owned(),
            COPY => "Message copied".to_owned(),
            COPY_LINK => "Link copied".to_owned(),
            contact => match FORWARD_CONTACTS.get(contact.wrapping_sub(FIRST_CONTACT) as usize) {
                Some(name) => format!("Forwarded to {name}"),
                None => return,
            },
        };
        toast.push(ToastOptions::new(note).with_variant(ToastVariant::Info));
    });

    view! {
        DemoStage(
            test_id: "ks-context-menu-card",
            title: move || Some(copy("Context menu", pseudo())),
            description: move || Some(copy(
                "Right-click the message, or touch and hold it. While holding, slide to a reaction or an action and let go.",
                pseudo(),
            )),
        ) {
            Node(class: "w-full max-w-[280px]") {
                SegmentedControl(
                    test_id: "ks-cm-mode",
                    accessibility_label: "Menu presentation",
                    options: MODES
                        .iter()
                        .map(|(id, label, _)| ListOption::new(*id, *label))
                        .collect::<Vec<_>>(),
                    value: move || Some(mode.get().to_owned()),
                    on_change: Callback::new(move |next: String| {
                        if let Some((id, ..)) = MODES.iter().find(|(id, ..)| *id == next) {
                            open.set(false);
                            mode.set(id);
                        }
                    }),
                )
            }

            context_menu::Root(
                id: "ks-context-menu",
                open: open,
                presentation: move || {
                    MODES.iter().find(|(id, ..)| *id == mode.get()).map(|(.., policy)| *policy)
                },
                spec: move || Some(message_menu(message)),
                deferred: move || {
                    loaded_contacts
                        .get()
                        .map(|items| ContextMenuDeferred::new(1, vec![DeferredResolution::new(CONTACTS, items)]))
                },
                preview: Some(PreviewConfig::default().border_radius(16.0)),
                accessibility_label: "Message actions",
                on_open_change: Callback::new(move |next: bool| open.set(next)),
                on_action: run,
                on_deferred_request: Callback::new(move |_: u32| load_contacts()),
            ) {
                Node(class: "w-full flex-col items-start gap-1.5 py-6") {
                    Text("Maya Lindqvist", class: "px-1 text-xs text-muted-foreground")
                    if message.deleted.get() {
                        Node(class: "flex-row items-center gap-3 px-1") {
                            Text("Message deleted", test_id: "ks-cm-deleted", class: "text-sm text-muted-foreground")
                            Button(
                                test_id: "ks-cm-undo",
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                on_press: move |()| message.deleted.set(false),
                            ) {
                                Text("Undo")
                            }
                        }
                    } else {
                        context_menu::Trigger(
                            test_id: "ks-cm-trigger",
                            class: "max-w-[320px] px-4 py-3 rounded-2xl bg-background border border-border",
                        ) {
                            MessageText()
                        }
                        MessageStatus(message: message)
                    }
                }

                context_menu::Accessory(
                    location: AccessoryLocation::Preview,
                    edge: AccessoryEdge::Top,
                    alignment: AccessoryAlignment::Start,
                    offset_y: -8.0,
                    interactive: true,
                    transition: AccessoryTransition::FadeScale,
                    class: "w-[220px] p-1 rounded-full bg-popover border border-border shadow-lg",
                    children: ChildrenFn::new(move || {
                        let dismiss = context_menu::use_context_menu_dismiss();
                        AnyView::new(view! {
                            Node(test_id: "ks-cm-accessory", class: "w-full flex-row items-center") {
                                for (id, emoji, label) in REACTIONS {
                                    ReactionButton(
                                        id: id,
                                        emoji: emoji,
                                        label: label,
                                        reaction: message.reaction,
                                        on_done: dismiss,
                                    )
                                }
                            }
                        })
                    }),
                )

                CustomMenu(message: message, run: run, contacts_state: contacts_state, contacts: loaded_contacts)
            }
        }
    }
}

#[component]
fn MessageText() -> impl View {
    view! {
        Text(
            "The new onboarding is ready to ship. Can you take a last look before Thursday?",
            class: "text-sm leading-relaxed text-foreground",
        )
    }
}

/// Reaction, pin, and mute state under the message.
#[component]
fn MessageStatus(message: Message) -> impl View {
    let status = move || {
        let parts = [
            message.reaction.get(),
            message.pinned.get().then_some("Pinned"),
            message.muted.get().then_some("Muted"),
        ];
        parts.into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
    };
    view! {
        Text(status, test_id: "ks-cm-status", class: "px-1 min-h-5 text-xs text-muted-foreground")
    }
}

#[component]
fn ReactionButton(
    id: &'static str,
    emoji: &'static str,
    label: &'static str,
    reaction: LocalSignal<Option<&'static str>>,
    on_done: Callback<()>,
) -> impl View {
    view! {
        Pressable(
            test_id: format!("ks-cm-react-{id}"),
            accessibility_label: label,
            class: "flex-1 h-11 items-center justify-center transition-transform duration-150 hover:scale-125 active:scale-125 motion-reduce:transition-none",
            on_press: move |()| {
                reaction.set((reaction.peek() != Some(emoji)).then_some(emoji));
                on_done.call(());
            },
        ) {
            Text(emoji, class: "text-2xl leading-none")
        }
    }
}

#[component]
fn MenuRow(
    test_id: String,
    label: &'static str,
    #[prop(default = false)] destructive: bool,
    on_select: Callback<()>,
) -> impl View {
    view! {
        context_menu::Item(
            test_id: test_id,
            attributes: if destructive { MenuActionAttributes::DESTRUCTIVE } else { MenuActionAttributes::NONE },
            class: item_class(),
            on_select: on_select,
        ) {
            Text(label, class: if destructive { tw!("text-sm text-destructive-text") } else { item_text() })
        }
    }
}

/// The same menu built from primitives, for `PresentationPolicy::CUSTOM`.
#[component]
fn CustomMenu(
    message: Message,
    run: Callback<u32>,
    contacts_state: LocalSignal<DeferredState>,
    contacts: LocalSignal<Option<Vec<ContextMenuItem>>>,
) -> impl View {
    let select = move |action: u32| Callback::new(move |()| run.call(action));
    view! {
        context_menu::Preview(
            class: "max-w-[320px] px-4 py-3 rounded-2xl bg-background border border-border",
            children: ChildrenFn::new(|| AnyView::new(view! { Node(test_id: "ks-cm-preview") { MessageText() } })),
        )
        context_menu::Content(
            test_id: "ks-cm-content",
            class: menu_class(),
            children: ChildrenFn::new(move || {
                AnyView::new(view! {
                    MenuRow(test_id: "ks-cm-item-reply".to_owned(), label: "Reply", on_select: select(REPLY))
                    MenuRow(test_id: "ks-cm-item-copy".to_owned(), label: "Copy", on_select: select(COPY))
                    context_menu::CheckboxItem(
                        test_id: "ks-cm-item-pin",
                        state: move || check(message.pinned.get()),
                        attributes: MenuActionAttributes::KEEPS_MENU_PRESENTED,
                        class: item_class(),
                        on_select: select(PIN),
                    ) {
                        Text("Pinned", class: item_text())
                        Text(move || if message.pinned.get() { "✓" } else { "" }, class: item_text())
                    }
                    context_menu::Separator(class: separator_class())
                    context_menu::Sub(id: "ks-cm-sub-forward") {
                        context_menu::SubTrigger(test_id: "ks-cm-sub-trigger", class: item_class()) {
                            Text("Forward", class: item_text())
                            Text("›", class: "text-sm text-muted-foreground")
                        }
                        context_menu::SubContent(
                            test_id: "ks-cm-sub-content",
                            class: menu_class(),
                            children: ChildrenFn::new(move || AnyView::new(view! {
                                context_menu::Deferred(
                                    deferred_id: CONTACTS,
                                    state: contacts_state,
                                    resolved_items: contacts,
                                    on_request: Callback::new(move |()| {
                                        contacts_state.set(DeferredState::Ready);
                                        contacts.set(Some(self::contacts()));
                                    }),
                                    loading: ChildrenFn::new(|| AnyView::new(view! {
                                        Text("Loading…", class: "px-2 py-1.5 text-sm text-muted-foreground")
                                    })),
                                    children: ChildrenFn::new(move || AnyView::new(view! {
                                        for (id, name) in (FIRST_CONTACT..).zip(FORWARD_CONTACTS) {
                                            MenuRow(
                                                test_id: format!("ks-cm-contact-{id}"),
                                                label: name,
                                                on_select: select(id),
                                            )
                                        }
                                    })),
                                )
                            })),
                        )
                    }
                    MenuRow(test_id: "ks-cm-item-copy-link".to_owned(), label: "Copy link", on_select: select(COPY_LINK))
                    context_menu::Separator(class: separator_class())
                    MenuRow(
                        test_id: "ks-cm-item-delete".to_owned(),
                        label: "Delete",
                        destructive: true,
                        on_select: select(DELETE),
                    )
                })
            }),
        )
    }
}
