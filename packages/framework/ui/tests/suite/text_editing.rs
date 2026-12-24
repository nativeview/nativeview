//! Editing helpers every text editor shares: mention queries, insertion detection, undo runs, key
//! chords. The editor state on a native input is covered by the `MarkdownInput` suites.

use nativeview_abi::EventFlags;
use nativeview_text_input::TextSelection;
use nativeview_ui::text_editing::{
    TextEditKind, TextKeyCommand, TextSnapshot, active_mention_query, apply_mention_completion,
    caret_after_change, editor_shortcut_modifier, locate_insertion, shortcut_letter,
};
use nativeview_ui::{UndoRedoKeyAction, UndoRedoStack};

fn caret(at: u32) -> TextSelection {
    TextSelection::collapsed(at)
}

fn sel(anchor: u32, focus: u32) -> TextSelection {
    TextSelection::new(anchor, focus)
}

fn history(text: &str, steps: usize) -> UndoRedoStack<TextSnapshot> {
    UndoRedoStack::new(TextSnapshot::caret(text.to_owned(), text.len())).with_max_depth(steps)
}

#[test]
fn mention_query_completion_insertion_detection_and_history_coalescing() {
    assert_eq!(active_mention_query("Hi @ali", 7), Some((3, "ali")));
    assert_eq!(active_mention_query("email@domain.com", 16), None);
    assert_eq!(active_mention_query("@", 1), Some((0, "")));
    let done = apply_mention_completion("Hi @ali there", 3, 7, "alice");
    assert_eq!(
        (done.text.as_str(), done.selection),
        ("Hi @alice  there", caret(10))
    );

    // `Enter` after "- a": the caret hint disambiguates the repeated "\n".
    assert_eq!(
        locate_insertion("- a\n- b", "- a\n\n- b", "\n", [4, 0]),
        Some((3, 3))
    );
    assert_eq!(locate_insertion("ab", "a\tb", "\t", [99, 99]), Some((1, 1)));
    assert_eq!(
        locate_insertion("a big b", "a \n b", "\n", [3, 0]),
        Some((2, 5))
    );
    assert_eq!(locate_insertion("ab", "axb", "\n", [2, 2]), None);
    assert_eq!(locate_insertion("ab", "a\n\nb", "\n", [2, 2]), None);

    let mut h = history("", 7);
    for (t, c) in [("h", 1), ("he", 2), ("hel", 3), ("hel ", 4), ("hel w", 5)] {
        h.push_edit(
            TextSnapshot::new(t.to_owned(), caret(c)),
            TextEditKind::Typing,
        );
    }
    assert_eq!(h.undo().map(|e| e.text.as_str()), Some("hel "));
    assert_eq!(h.undo().map(|e| e.text.as_str()), Some(""));
    assert!(h.undo().is_none());
    assert_eq!(
        h.redo().map(|e| (e.text.as_str(), e.selection)),
        Some(("hel ", caret(4)))
    );
    h.push_edit(
        TextSnapshot::new("**hel **".to_owned(), sel(2, 6)),
        TextEditKind::Command,
    );
    assert!(!h.can_redo());
    h.push_edit(
        TextSnapshot::new("**hel **x".to_owned(), caret(9)),
        TextEditKind::Typing,
    );
    assert_eq!(
        h.undo().map(|e| e.selection),
        Some(sel(2, 6)),
        "commands are separate steps"
    );

    let mut bounded = history("v0", 2);
    for v in ["v1", "v2", "v3"] {
        bounded.push_edit(
            TextSnapshot::new(v.to_owned(), caret(2)),
            TextEditKind::Command,
        );
    }
    assert_eq!(bounded.undo().map(|e| e.text.as_str()), Some("v2"));
    assert_eq!(bounded.undo().map(|e| e.text.as_str()), Some("v1"));
    assert!(bounded.undo().is_none());
}

#[test]
fn key_chords_need_the_platform_modifier_and_never_alt_or_a_composition() {
    let primary = editor_shortcut_modifier();
    let shift = EventFlags::MOD_SHIFT;
    let undo = Some(TextKeyCommand::History(UndoRedoKeyAction::Undo));
    let redo = Some(TextKeyCommand::History(UndoRedoKeyAction::Redo));
    for (key, flags, expected) in [
        ("z", primary, undo),
        ("Z", primary.union(shift), redo),
        ("y", primary, redo),
        ("Y", primary.union(shift), None),
        ("b", primary, None),
        ("Enter", primary, Some(TextKeyCommand::Submit)),
        ("Enter", EventFlags::EMPTY, None),
        ("Tab", EventFlags::EMPTY, Some(TextKeyCommand::Indent)),
        ("Tab", shift, Some(TextKeyCommand::Outdent)),
        ("Tab", EventFlags::MOD_CTRL, None),
        ("Tab", EventFlags::MOD_META, None),
        ("z", EventFlags::EMPTY, None),
    ] {
        assert_eq!(
            TextKeyCommand::from_key(key, flags),
            expected,
            "{key} {flags:?}"
        );
        for never in [EventFlags::MOD_ALT, EventFlags::COMPOSING] {
            assert_eq!(
                TextKeyCommand::from_key(key, flags.union(never)),
                None,
                "{key} {flags:?}"
            );
        }
    }
    assert_eq!(
        shortcut_letter("B", primary.union(shift)),
        Some(('b', true))
    );
    assert_eq!(shortcut_letter("F1", primary), None);
    assert_eq!(shortcut_letter("", primary), None);
}

#[test]
fn a_caret_is_estimated_after_the_changed_region_on_a_character_boundary() {
    assert_eq!(caret_after_change("ab", "axb"), 2);
    assert_eq!(caret_after_change("axb", "ab"), 1);
    assert_eq!(caret_after_change("", "🚀"), 4);
    // Both emoji share their first three bytes.
    assert_eq!(caret_after_change("🚀", "🚁"), 4);
    assert_eq!(caret_after_change("aa", "aaa"), 3);
    assert_eq!(caret_after_change("same", "same"), 4);
}
