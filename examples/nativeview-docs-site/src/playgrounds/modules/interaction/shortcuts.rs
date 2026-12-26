//! `module-shortcuts`: an inbox that works without the mouse.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, AriaTriState, Interaction};
use nativeview_ui::{
    Button, ButtonSize, ButtonVariant, ModFlags, PhysicalKeyCode, ShortcutHint, ShortcutScope, ShortcutSpec, use_shortcut,
    use_theme,
};
use nativeview_view::{AnyView, AriaProps, Match, View, component, table_fn, view};

const MAILS: [(&str, &str); 4] = [
    ("Ada", "Notes from the design review"),
    ("Train tickets", "Your trip to Hamburg on Friday"),
    ("Jun", "Lunch tomorrow?"),
    ("Library", "Two books are due next week"),
];

const DOWN: ShortcutSpec = ShortcutSpec::physical(ModFlags::EMPTY, PhysicalKeyCode::ArrowDown).allow_repeat(true);
const UP: ShortcutSpec = ShortcutSpec::physical(ModFlags::EMPTY, PhysicalKeyCode::ArrowUp).allow_repeat(true);
const ARCHIVE: ShortcutSpec = ShortcutSpec::physical(ModFlags::EMPTY, PhysicalKeyCode::KeyE);
/// ⌘Z on Apple devices, Ctrl+Z elsewhere.
const UNDO: ShortcutSpec = ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyZ);

#[derive(Clone, PartialEq)]
struct Mails {
    inbox: Vec<usize>,
    selected: usize,
    /// Archived mails and where they were, the latest one last.
    archived: Vec<(usize, usize)>,
}

impl Mails {
    fn new() -> Self {
        Self { inbox: (0..MAILS.len()).collect(), selected: 0, archived: Vec::new() }
    }

    fn select(&mut self, row: usize) {
        self.selected = row.min(self.inbox.len().saturating_sub(1));
    }

    fn archive(&mut self) {
        if self.selected < self.inbox.len() {
            self.archived.push((self.selected, self.inbox.remove(self.selected)));
            self.select(self.selected);
        }
    }

    fn undo(&mut self) {
        if let Some((row, mail)) = self.archived.pop() {
            self.inbox.insert(row, mail);
            self.selected = row;
        }
    }
}

#[component]
pub fn Inbox() -> impl View {
    let focused = LocalSignal::new(false);

    view! {
        // The keys belong to the inbox only while it has the focus: elsewhere on the page, the
        // arrows keep scrolling.
        ShortcutScope(active: focused) {
            MailList(focused: focused)
        }
    }
}

#[component]
fn MailList(focused: LocalSignal<bool>) -> impl View {
    let mails = LocalSignal::new(Mails::new());
    let change = move |f: fn(&mut Mails)| {
        let mut next = mails.peek();
        f(&mut next);
        mails.set(next);
    };
    use_shortcut(DOWN, move || change(|mails| mails.select(mails.selected + 1)));
    use_shortcut(UP, move || change(|mails| mails.select(mails.selected.saturating_sub(1))));
    use_shortcut(ARCHIVE, move || change(Mails::archive));
    use_shortcut(UNDO, move || change(Mails::undo));

    let rows = Match::new(
        move || mails.get().inbox,
        move |inbox: &Vec<usize>| {
            if inbox.is_empty() {
                return AnyView::new(view! {
                    Text(
                        "No mail left.",
                        style: move || TypedStyle::new().padding(12.0).font_size(14.0).color(use_theme().text.secondary),
                    )
                });
            }
            let rows: Vec<AnyView> = inbox
                .iter()
                .enumerate()
                .map(|(row, &mail)| AnyView::new(MailRow::new(mail, row, mails)))
                .collect();
            AnyView::new(rows)
        },
    );

    view! {
        Node(style: TypedStyle::col().width_px(320.0).gap(10.0)) {
            Node(
                test_id: "mails",
                on_focus: move |_| focused.set(true),
                on_blur: move |_| focused.set(false),
                with: table_fn(|tx, node| {
                    tx.edit::<Interaction>(node).focusable(true).tab_index(Some(0));
                }),
                aria: AriaProps::new()
                    .role(AriaRole::ListBox)
                    .label("Inbox")
                    .active_descendant(move || mails.with(|m| m.inbox.get(m.selected).map(|mail| format!("mail-{mail}")))),
                style: move || TypedStyle::col()
                    .height_px(224.0)
                    .padding(4.0)
                    .gap(2.0)
                    .radius(12.0)
                    .border(1.0, use_theme().border.default)
                    .on_focus_with(|style| style.border(1.0, use_theme().status.accent.solid)),
            ) {
                {rows}
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(8.0)) {
                Button(
                    label: "Archive",
                    test_id: "mail-archive",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    disabled: move || mails.with(|m| m.inbox.is_empty()),
                    on_press: move |()| change(Mails::archive),
                )
                ShortcutHint(spec: ARCHIVE)
                Button(
                    label: "Undo",
                    test_id: "mail-undo",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    disabled: move || mails.with(|m| m.archived.is_empty()),
                    on_press: move |()| change(Mails::undo),
                )
                ShortcutHint(spec: UNDO, test_id: "mail-undo-keys")
            }
        }
    }
}

#[component]
fn MailRow(mail: usize, row: usize, mails: LocalSignal<Mails>) -> impl View {
    let (from, subject) = MAILS[mail];
    let selected = move || mails.with(|m| m.selected == row);

    view! {
        Node(
            debug_id: format!("mail-{mail}"),
            test_id: format!("mail-{mail}"),
            aria: AriaProps::new()
                .role(AriaRole::Option)
                .selected(move || Some(AriaTriState::from(selected()))),
            on_press: move |_| {
                let mut next = mails.peek();
                next.select(row);
                mails.set(next);
            },
            style: move || TypedStyle::col()
                .gap(2.0)
                .padding_xy(12.0, 7.0)
                .radius(8.0)
                .bg(if selected() { use_theme().status.accent.subtle } else { ColorRgba::TRANSPARENT }),
        ) {
            Text(
                from,
                style: move || TypedStyle::new().font_size(14.0).font_weight(600).color(use_theme().text.primary),
            )
            Text(
                subject,
                style: move || TypedStyle::new().font_size(13.0).color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("shortcuts.rs"), "demo")
}

#[component]
pub fn ModuleShortcutsDemo() -> impl View {
    DemoPanel::new("pg-mod-shortcuts-root").demo(Inbox::new()).build()
}

#[cfg(test)]
mod tests {
    use super::Mails;

    #[test]
    fn the_selection_stays_on_a_mail() {
        let mut mails = Mails::new();
        mails.select(9);
        assert_eq!(mails.selected, 3);
        mails.archive();
        assert_eq!((mails.inbox.clone(), mails.selected), (vec![0, 1, 2], 2), "the last mail is gone");
        mails.select(0);
        mails.archive();
        assert_eq!((mails.inbox.clone(), mails.selected), (vec![1, 2], 0), "the next mail moves up");
    }

    #[test]
    fn undo_brings_every_mail_back_to_its_place() {
        let mut mails = Mails::new();
        mails.select(1);
        for _ in 0..6 {
            mails.archive();
        }
        assert!(mails.inbox.is_empty());
        assert_eq!(mails.archived.len(), 4, "an empty inbox has nothing to archive");
        for _ in 0..6 {
            mails.undo();
        }
        assert_eq!((mails.inbox.clone(), mails.selected), (vec![0, 1, 2, 3], 1));
    }
}
