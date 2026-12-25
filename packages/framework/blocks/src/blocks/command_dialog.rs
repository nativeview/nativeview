//! Starter block: Keyboard command dialog (`command-dialog`).
//! Composes `nativeview_ui::{Dialog, Input, Badge, Button}` with a `Cmd+K` / `Ctrl+K` shortcut.

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_ui::{
    use_shortcut, Badge, Button, ButtonVariant, Dialog, Input, ModFlags, PhysicalKeyCode,
    ShortcutSpec,
};
use nativeview_view::{component, AnyView, ChildrenFn, For, Node, Prop, Text, View};

/// One command entry rendered inside [`CommandDialog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEntry {
    /// Stable command identifier passed to `on_run`.
    pub id: String,
    /// Human-readable command label.
    pub label: String,
    /// Keyboard shortcut hint shown in the trailing badge.
    pub shortcut: String,
}

fn filter_entries(entries: Vec<CommandEntry>, query: &str) -> Vec<CommandEntry> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return entries;
    }
    entries
        .into_iter()
        .filter(|e| {
            e.label.to_ascii_lowercase().contains(&q)
                || e.id.to_ascii_lowercase().contains(&q)
                || e.shortcut.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

/// Modal command palette dialog opened via trigger button or `Cmd+K` / `Ctrl+K`.
#[component]
pub fn CommandDialog(
    entries: Prop<Vec<CommandEntry>>,
    #[prop(optional, strip_option, into)] on_run: Option<Callback<String>>,
) -> impl View {
    let entries = entries.into_copy();
    let open = LocalSignal::new(false);
    let query = LocalSignal::new(String::new());

    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
        move || {
            let next = !open.get();
            open.set(next);
            if !next {
                query.set(String::new());
            }
        },
    );

    Node::new()
        .class(tw!("flex-col gap-2"))
        .child(
            Button::builder()
                .variant(ButtonVariant::Outline)
                .on_press(Callback::new(move |()| open.set(true)))
                .children(AnyView::new(Text("Open Command Menu (Cmd+K)")))
                .build(),
        )
        .child(
            Dialog::builder()
                .open(move || open.get())
                .title("Command Palette")
                .on_open_change(Callback::new(move |next: bool| {
                    open.set(next);
                    if !next {
                        query.set(String::new());
                    }
                }))
                .children(ChildrenFn::new(move || {
                    let list = Node::new()
                        .data_slot("command-list")
                        .class(tw!("flex-col gap-1 w-full"))
                        .child(For::new(
                            move || filter_entries(entries.get(), &query.get()),
                            |entry| entry.id.clone(),
                            move |entry_sig| {
                                Node::new()
                                    .data_slot("command-item")
                                    .class(tw!("flex-row items-center justify-between gap-3 rounded-md px-3 py-2 cursor-pointer hover:bg-muted"))
                                    .on_press(move |_| {
                                        let id = entry_sig.get().id;
                                        open.set(false);
                                        query.set(String::new());
                                        if let Some(cb) = on_run {
                                            let _ = cb.try_call(id);
                                        }
                                    })
                                    .child(
                                        Text(move || entry_sig.get().label)
                                            .class(tw!("text-sm text-foreground")),
                                    )
                                    .child(
                                        Badge::builder()
                                            .label(move || entry_sig.get().shortcut)
                                            .build(),
                                    )
                            },
                        ));

                    AnyView::new(
                        Node::new()
                            .class(tw!("flex-col gap-3"))
                            .child(
                                Input::builder()
                                    .value(move || query.get())
                                    .placeholder("Type a command...")
                                    .on_change(Callback::new(move |v| query.set(v)))
                                    .build(),
                            )
                            .child(
                                Text(move || {
                                    let q = query.get();
                                    let n = filter_entries(entries.get(), &q).len();
                                    if q.trim().is_empty() {
                                        format!("Quick actions ({n})")
                                    } else {
                                        format!("{n} command(s) matching \"{q}\"")
                                    }
                                })
                                .class(tw!("text-xs text-muted-foreground")),
                            )
                            .child(list),
                    )
                }))
                .build(),
        )
}
