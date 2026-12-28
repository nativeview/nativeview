//! W3C `keydown` order on the Skia desktop host: the app's `KeyDown` runs first, then the engine
//! default (text edit, `Tab` focus traversal) unless a listener called `prevent_default()`;
//! `Enter` inserts a line break in a multiline input and submits a single-line one.

use nativeview_abi::NodeId;
use nativeview_backend_skia::RetainedEditHost;
use nativeview_backend_skia_desktop::DesktopSession;
use nativeview_text_input::TextSelection;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::common::{new_text_session, MockTextInputApp};

const TITLE: NodeId = NodeId::new(10, 0);
const PASSWORD: NodeId = NodeId::new(11, 0);
const NOTES: NodeId = NodeId::new(12, 0);

fn focus(session: &mut DesktopSession<MockTextInputApp>, node: NodeId) {
    let r = session.layout_of(node).expect("laid out");
    session.handle_click_logical(r.x + 15.0, r.y + 15.0).expect("click");
    session.handle_pointer_up_logical();
    assert_eq!(session.focused_node(), Some(node));
}

fn press(session: &mut DesktopSession<MockTextInputApp>, key: Key, text: Option<&str>, mods: ModifiersState) -> bool {
    session.handle_keyboard_input(&key, text, mods).expect("key down")
}

fn type_text(session: &mut DesktopSession<MockTextInputApp>, text: &str) {
    for ch in text.split_inclusive(|_| true) {
        assert!(press(session, Key::Character(ch.into()), Some(ch), ModifiersState::empty()));
    }
}

fn value(session: &DesktopSession<MockTextInputApp>, node: NodeId) -> String {
    session.backend().editable_node_value(session.store(), node).unwrap_or_default()
}

fn enter() -> Key {
    Key::Named(NamedKey::Enter)
}

fn tab() -> Key {
    Key::Named(NamedKey::Tab)
}

#[test]
fn multiline_enter_inserts_line_break_over_the_selection_with_post_edit_selection() {
    let (mut session, ti) = new_text_session(false);
    focus(&mut session, NOTES);
    type_text(&mut session, "hello");
    let shift = ModifiersState::SHIFT;
    assert!(press(&mut session, Key::Named(NamedKey::ArrowLeft), None, shift));
    assert!(press(&mut session, Key::Named(NamedKey::ArrowLeft), None, shift));
    assert_eq!(session.selected_text().as_deref(), Some("lo"));

    session.app_mut().text_changes.clear();
    session.app_mut().selection_changes.clear();
    assert!(press(&mut session, enter(), None, ModifiersState::empty()));

    assert_eq!(value(&session, NOTES), "hel\n");
    assert_eq!(ti.focus_state().caret_byte_index.raw(), 4);
    let app = session.app();
    assert_eq!(app.text_changes, vec![(NOTES, "hel\n".to_owned())]);
    // The Change carries the post-edit selection atomically (no separate SelectionChange).
    assert_eq!(app.selection_changes, vec![(NOTES, TextSelection::new(4, 4))]);
    assert!(app.submits.is_empty(), "Enter in a multiline input never submits");
    // The app saw the key down first (W3C order).
    assert_eq!(app.keydowns.last(), Some(&(NOTES, "Enter".to_owned())));

    // Shift+Enter is a line break too; the caret follows it.
    assert!(press(&mut session, enter(), None, shift));
    assert_eq!(value(&session, NOTES), "hel\n\n");
    assert_eq!(ti.focus_state().caret_byte_index.raw(), 5);
}

#[test]
fn primary_enter_in_multiline_forwards_key_down_without_a_line_break() {
    let (mut session, _ti) = new_text_session(false);
    focus(&mut session, NOTES);
    type_text(&mut session, "note");
    for (mods, shorthand) in [(ModifiersState::SUPER, "Cmd+Enter"), (ModifiersState::CONTROL, "Ctrl+Enter")] {
        session.app_mut().text_changes.clear();
        assert!(press(&mut session, enter(), None, mods), "{shorthand}");
        assert_eq!(value(&session, NOTES), "note", "{shorthand}");
        let app = session.app();
        assert!(app.text_changes.is_empty(), "{shorthand}");
        assert!(app.submits.is_empty(), "{shorthand}");
        let sent = app.keydowns.iter().filter(|(n, k)| *n == NOTES && k == shorthand).count();
        assert_eq!(sent, 1, "{shorthand} reaches the app's KeyDown exactly once");
    }
}

#[test]
fn single_line_enter_still_submits() {
    let (mut session, _ti) = new_text_session(false);
    focus(&mut session, TITLE);
    type_text(&mut session, "title");
    assert!(press(&mut session, enter(), None, ModifiersState::empty()));
    let app = session.app();
    assert_eq!(app.submits, vec![(TITLE, "title".to_owned())]);
    assert_eq!(app.title_value, "title", "Enter never inserts a line break into a single-line input");
}

#[test]
fn app_prevent_default_suppresses_line_break_typing_and_tab_traversal() {
    let (mut session, _ti) = new_text_session(false);
    focus(&mut session, NOTES);
    type_text(&mut session, "ab");
    session.app_mut().prevent_default_keys = vec!["Enter", "Tab", "Shift+Tab", "x"];
    session.app_mut().text_changes.clear();

    let none = ModifiersState::empty();
    assert!(press(&mut session, enter(), None, none));
    assert!(press(&mut session, Key::Character("x".into()), Some("x"), none));
    assert_eq!(value(&session, NOTES), "ab", "prevented Enter / x never edit");
    assert!(session.app().text_changes.is_empty());
    assert!(session.app().submits.is_empty());

    // Tab / Shift+Tab: the app's `KeyDown` gets them, focus stays in the input.
    assert!(press(&mut session, tab(), None, none));
    assert_eq!(session.focused_node(), Some(NOTES));
    assert!(press(&mut session, tab(), None, ModifiersState::SHIFT));
    assert_eq!(session.focused_node(), Some(NOTES));
    let tail: Vec<&str> = session.app().keydowns.iter().rev().take(4).map(|(_, k)| k.as_str()).collect();
    assert_eq!(tail, ["Shift+Tab", "Tab", "x", "Enter"]);

    // Unprevented keys keep their defaults: typing edits, Shift+Tab moves focus back.
    session.app_mut().prevent_default_keys.clear();
    type_text(&mut session, "c");
    assert_eq!(value(&session, NOTES), "abc");
    assert!(press(&mut session, tab(), None, ModifiersState::SHIFT));
    assert_eq!(session.focused_node(), Some(PASSWORD));
}

#[test]
fn tab_traversal_runs_after_an_unpreventing_key_down_listener() {
    let (mut session, _ti) = new_text_session(false);
    focus(&mut session, TITLE);
    let none = ModifiersState::empty();

    session.app_mut().prevent_default_keys = vec!["Tab"];
    assert!(press(&mut session, tab(), None, none));
    assert_eq!(session.focused_node(), Some(TITLE), "prevented Tab keeps focus");
    assert_eq!(session.app().keydowns.last(), Some(&(TITLE, "Tab".to_owned())));

    session.app_mut().prevent_default_keys.clear();
    assert!(press(&mut session, tab(), None, none));
    assert_eq!(session.focused_node(), Some(PASSWORD), "a consuming listener keeps the default");
    assert!(press(&mut session, tab(), None, ModifiersState::SHIFT));
    assert_eq!(session.focused_node(), Some(TITLE));
}

/// A prevented `KeyDown` whose listener changes layout: the render after the app's dispatch
/// delivers a post-commit `LayoutEvent::Layout` to the app before the engine default would run.
/// That dispatch must not replace the key's `DefaultPrevented` outcome, so neither the line break
/// nor `Tab` traversal runs.
#[test]
fn prevented_key_stays_prevented_across_post_commit_layout_dispatch() {
    let (mut session, _ti) = new_text_session(false);
    focus(&mut session, NOTES);
    type_text(&mut session, "ab");
    session.app_mut().prevent_default_keys = vec!["Enter", "Tab", "Shift+Tab"];
    session.app_mut().grow_notes_on_key = true;
    session.app_mut().text_changes.clear();
    session.app_mut().layout_events.clear();

    let none = ModifiersState::empty();
    assert!(press(&mut session, enter(), None, none));
    assert_eq!(session.app().layout_events, vec![(NOTES, 56.0)], "the key's render dispatched a post-commit Layout");
    assert_eq!(value(&session, NOTES), "ab", "prevented Enter never inserts a line break");
    assert!(session.app().text_changes.is_empty());

    for mods in [none, ModifiersState::SHIFT] {
        assert!(press(&mut session, tab(), None, mods));
        assert_eq!(session.focused_node(), Some(NOTES), "prevented {mods:?}+Tab keeps focus");
    }
    assert_eq!(session.app().layout_events.len(), 3);

    // Unprevented, the same resizing key keeps its default.
    session.app_mut().prevent_default_keys.clear();
    assert!(press(&mut session, enter(), None, none));
    assert_eq!(value(&session, NOTES), "ab\n");
    assert_eq!(session.app().layout_events.len(), 4);
}

/// `Alt+Enter` is forwarded like `Cmd` / `Ctrl+Enter` (no line break, no submit).
#[test]
fn alt_enter_forwards_key_down_without_editing() {
    let (mut session, _ti) = new_text_session(false);
    for node in [NOTES, TITLE] {
        focus(&mut session, node);
        type_text(&mut session, "x");
        assert!(press(&mut session, enter(), None, ModifiersState::ALT));
        assert_eq!(value(&session, node), "x");
        assert_eq!(session.app().keydowns.last(), Some(&(node, "Alt+Enter".to_owned())));
    }
    assert!(session.app().submits.is_empty());
}

/// Typing, `Enter` and pasting stop at `max_length` grapheme clusters; replacing a selection
/// frees its room first.
#[test]
fn max_length_caps_typing_line_breaks_and_paste() {
    let (mut session, _ti) = new_text_session(false);
    session.app_mut().notes_max_length = Some(4);
    session.render_and_rasterize().expect("render");
    focus(&mut session, NOTES);
    let none = ModifiersState::empty();

    type_text(&mut session, "ab");
    assert!(press(&mut session, enter(), None, none));
    // One key press committing a ZWJ family emoji (one grapheme cluster).
    let family = "👨‍👩‍👧";
    assert!(press(&mut session, Key::Character(family.into()), Some(family), none));
    assert_eq!(value(&session, NOTES), "ab\n👨‍👩‍👧", "one ZWJ family emoji is one grapheme");
    session.app_mut().text_changes.clear();
    // Full: the app's `KeyDown` still sees both keys, but neither edits.
    press(&mut session, Key::Character("z".into()), Some("z"), none);
    press(&mut session, enter(), None, none);
    assert_eq!(value(&session, NOTES), "ab\n👨‍👩‍👧");
    assert!(session.app().text_changes.is_empty());

    // Select "👨‍👩‍👧" (one grapheme) and paste three: only one fits.
    assert!(press(&mut session, Key::Named(NamedKey::ArrowLeft), None, ModifiersState::SHIFT));
    session.text_exchange_mut().set_text("xyz");
    assert!(press(&mut session, Key::Character("v".into()), None, ModifiersState::SUPER));
    assert_eq!(value(&session, NOTES), "ab\nx");
}

#[test]
fn clamp_to_max_length_counts_graphemes_and_frees_the_selection() {
    use nativeview_text_input_skia::edit::clamp_to_max_length;
    let family = "👨‍👩‍👧";
    assert_eq!(clamp_to_max_length("abc", None, "xyz", None), "xyz");
    assert_eq!(clamp_to_max_length("abc", None, "xyz", Some(5)), "xy");
    assert_eq!(clamp_to_max_length("abc", None, "xyz", Some(3)), "");
    assert_eq!(clamp_to_max_length("abcdef", None, "x", Some(3)), "", "an over-long value never grows");
    assert_eq!(clamp_to_max_length("abc", Some((1, 3)), "xyz", Some(3)), "xy");
    let s = format!("a{family}");
    assert_eq!(clamp_to_max_length(&s, Some((1, s.len())), family, Some(2)), family);
    assert_eq!(clamp_to_max_length("a", None, &format!("{family}{family}"), Some(2)), family);
    assert_eq!(clamp_to_max_length("", None, "\n", Some(0)), "");
}
