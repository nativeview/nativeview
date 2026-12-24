//! Formatting / history / mode toolbar for [`super::MarkdownInput`], reflecting
//! [`super::ActiveMarkdownFormats`] via `aria-pressed` and the button variant.

use std::rc::Rc;

use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::StyleSpec;
use nativeview_tables::tables::{AriaRole, AriaTriState, Interaction};
use nativeview_ui::text_editing::{TextEditorState, TextSnapshot};
use nativeview_ui::undo_redo::{UndoRedoKeyAction, UndoRedoStack};
use nativeview_ui::{Button, ButtonSize, ButtonVariant};
use nativeview_view::{AnyView, AriaProps, ModifierList, Node, Text, View, table_fn};

use super::MarkdownInputMode;
use super::actions::MarkdownFormatAction;
use super::formats::ActiveMarkdownFormats;
use super::keys::format;

/// `(label, test-id slug, accessibility label, action)` for every formatting button.
const FORMAT_BUTTONS: [(&str, &str, &str, MarkdownFormatAction); 12] = [
    ("B", "bold", "Bold (Cmd/Ctrl+B)", MarkdownFormatAction::Bold),
    (
        "I",
        "italic",
        "Italic (Cmd/Ctrl+I)",
        MarkdownFormatAction::Italic,
    ),
    (
        "S",
        "strike",
        "Strikethrough (Cmd/Ctrl+Shift+X)",
        MarkdownFormatAction::Strikethrough,
    ),
    (
        "`",
        "code",
        "Inline code (Cmd/Ctrl+E)",
        MarkdownFormatAction::InlineCode,
    ),
    (
        "H",
        "heading",
        "Heading (cycles H1, H2, H3, paragraph)",
        MarkdownFormatAction::HeadingCycle,
    ),
    (">", "quote", "Blockquote", MarkdownFormatAction::Blockquote),
    ("•", "list", "Bullet list", MarkdownFormatAction::BulletList),
    (
        "1.",
        "ordered",
        "Numbered list",
        MarkdownFormatAction::OrderedList,
    ),
    ("☐", "task", "Task list", MarkdownFormatAction::TaskList),
    (
        "{}",
        "codeblock",
        "Code block (Cmd/Ctrl+Shift+C)",
        MarkdownFormatAction::CodeBlock,
    ),
    (
        "Link",
        "link",
        "Link (Cmd/Ctrl+K)",
        MarkdownFormatAction::Link,
    ),
    ("@", "mention", "Mention", MarkdownFormatAction::Mention),
];

const MODE_BUTTONS: [(&str, &str, MarkdownInputMode); 3] = [
    ("Write", "write", MarkdownInputMode::Write),
    ("Split", "split", MarkdownInputMode::Split),
    ("Preview", "preview", MarkdownInputMode::Preview),
];

/// Toolbar slot classes resolved by the component's recipe.
pub(crate) struct ToolbarClasses<T, G, M> {
    pub toolbar: T,
    pub group: G,
    pub mode_group: M,
}

fn pressed(on: bool) -> Option<AriaTriState> {
    Some(if on {
        AriaTriState::True
    } else {
        AriaTriState::False
    })
}

/// Keeps keyboard focus (and the native selection) in the editor while a toolbar button is
/// pressed.
fn keep_focus() -> ModifierList {
    ModifierList::new().with(table_fn(|tx, n| {
        tx.edit::<Interaction>(n).keep_focus_on_press(true);
    }))
}

/// Builds the toolbar.
pub(crate) fn toolbar<T, G, M>(
    state: TextEditorState,
    active: Memo<ActiveMarkdownFormats>,
    mode: LocalSignal<MarkdownInputMode>,
    prefix: Rc<str>,
    classes: ToolbarClasses<T, G, M>,
) -> impl View
where
    T: Fn() -> StyleSpec + 'static,
    G: Fn() -> StyleSpec + 'static,
    M: Fn() -> StyleSpec + 'static,
{
    let mut actions: Vec<AnyView> = FORMAT_BUTTONS
        .into_iter()
        .map(|(label, slug, a11y, action)| {
            let toggle = action != MarkdownFormatAction::Mention;
            let mut button = Button::new()
                .variant(move || {
                    if toggle && active.get().is_active(action) {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Ghost
                    }
                })
                .size(ButtonSize::Sm)
                .test_id(format!("{prefix}-fmt-{slug}"))
                .accessibility_label(a11y)
                .with(keep_focus)
                .on_press(move |()| format(state, action));
            if toggle {
                button = button.aria_pressed(move || pressed(active.get().is_active(action)));
            }
            AnyView::new(button.children(Text(label)))
        })
        .collect();

    for (step, label, slug, a11y) in [
        (UndoRedoKeyAction::Undo, "Undo", "undo", "Undo (Cmd/Ctrl+Z)"),
        (
            UndoRedoKeyAction::Redo,
            "Redo",
            "redo",
            "Redo (Cmd/Ctrl+Shift+Z)",
        ),
    ] {
        let can = move |h: &UndoRedoStack<TextSnapshot>| match step {
            UndoRedoKeyAction::Undo => h.can_undo(),
            UndoRedoKeyAction::Redo => h.can_redo(),
        };
        actions.push(AnyView::new(
            Button::new()
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .test_id(format!("{prefix}-{slug}"))
                .accessibility_label(a11y)
                .with(keep_focus)
                .disabled(move || !state.with_history(can))
                .on_press(move |()| state.step(step))
                .children(Text(label)),
        ));
    }

    let modes: Vec<AnyView> = MODE_BUTTONS
        .into_iter()
        .map(|(label, slug, m)| {
            AnyView::new(
                Button::new()
                    .variant(move || {
                        if mode.get() == m {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Ghost
                        }
                    })
                    .size(ButtonSize::Sm)
                    .test_id(format!("{prefix}-mode-{slug}"))
                    .aria_pressed(move || pressed(mode.get() == m))
                    .on_press(move |()| mode.set(m))
                    .children(Text(label)),
            )
        })
        .collect();

    let ToolbarClasses {
        toolbar,
        group,
        mode_group,
    } = classes;
    Node::new()
        .test_id(format!("{prefix}-toolbar"))
        .data_slot("md-input-toolbar")
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label("Markdown formatting"),
        )
        .class(toolbar)
        .child(
            Node::new()
                .data_slot("md-input-toolbar-group")
                .class(group)
                .children(actions),
        )
        .child(
            Node::new()
                .data_slot("md-input-mode-group")
                .class(mode_group)
                .children(modes),
        )
}
