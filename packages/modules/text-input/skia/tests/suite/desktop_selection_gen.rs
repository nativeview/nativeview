//! Controlled `selection_gen` lifecycle on the Skia desktop host: per-node applied baselines
//! across blur/refocus, `n -> 0 -> n` re-arming (focused and unfocused), IME deferral (commit
//! consumes, every cancel path replays), composing navigation guards, and no-op selection dedup.

use nativeview_abi::NodeId;
use nativeview_backend_skia_desktop::DesktopSession;
use nativeview_abi::a11y_action::{A11yAction, ResolvedA11yAction};
use nativeview_text_input::TextSelection;
use nativeview_text_input_skia::TextInputSkiaSystem;
use winit::event::Ime;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::common::{new_text_session, MockTextInputApp};

const N10: NodeId = NodeId::new(10, 0);
const N11: NodeId = NodeId::new(11, 0);

type Session = DesktopSession<MockTextInputApp>;

fn focused_with(text: &str) -> (Session, TextInputSkiaSystem) {
    let (mut session, ti) = new_text_session(false);
    assert!(session.focus_node(Some(N10)).expect("desktop session"));
    session
        .handle_keyboard_input(&Key::Character(text.into()), Some(text), ModifiersState::empty())
        .expect("desktop session");
    assert_eq!(session.app().title_value, text);
    session.app_mut().selection_changes.clear();
    (session, ti)
}

fn request(session: &mut Session, sel: TextSelection, selection_gen: u32) {
    session.app_mut().title_selection = sel;
    session.app_mut().title_selection_gen = selection_gen;
    session.render_and_rasterize().expect("controlled selection commit");
}

fn sel_of(ti: &TextInputSkiaSystem) -> (usize, usize) {
    let f = ti.focus_state();
    (f.selection_anchor, f.caret_byte_index.raw())
}

fn key(session: &mut Session, k: NamedKey, mods: ModifiersState) {
    session.handle_keyboard_input(&Key::Named(k), None, mods).expect("desktop session");
}

fn preedit(session: &mut Session, text: &str) {
    let cursor = (!text.is_empty()).then_some((0, text.len()));
    session.handle_ime(&Ime::Preedit(text.into(), cursor)).expect("desktop session");
}

#[test]
fn applied_selection_gen_is_not_replayed_on_refocus_and_zero_rearms() {
    let (mut session, ti) = focused_with("hello world");
    request(&mut session, TextSelection::new(0, 5), 1);
    assert_eq!(sel_of(&ti), (0, 5));

    // The user moves the caret; blur + refocus must not clobber it with the stale gen-1 request.
    key(&mut session, NamedKey::End, ModifiersState::empty());
    assert_eq!(sel_of(&ti), (11, 11));
    assert!(session.focus_node(Some(N11)).expect("desktop session"));
    assert!(session.focus_node(Some(N10)).expect("desktop session"));
    assert_eq!(sel_of(&ti), (11, 11), "refocus must not re-apply selection_gen 1");
    session.render_and_rasterize().expect("desktop session");
    assert_eq!(sel_of(&ti), (11, 11));

    // Focused `1 -> 0 -> 1`: withdrawing the request re-arms the same gen.
    request(&mut session, TextSelection::default(), 0);
    assert_eq!(sel_of(&ti), (11, 11), "gen 0 never moves the caret");
    request(&mut session, TextSelection::new(6, 11), 1);
    assert_eq!(sel_of(&ti), (6, 11));
    assert_eq!(session.selected_text().as_deref(), Some("world"));

    // Unfocused `1 -> 0 -> 1`: the reset is observed while blurred and applies on refocus.
    assert!(session.focus_node(Some(N11)).expect("desktop session"));
    request(&mut session, TextSelection::default(), 0);
    request(&mut session, TextSelection::new(5, 0), 1);
    assert!(session.focus_node(Some(N10)).expect("desktop session"));
    assert_eq!(sel_of(&ti), (5, 0), "re-armed gen applies (directional) on focus");

    // A gen first requested while blurred applies on focus exactly once.
    assert!(session.focus_node(Some(N11)).expect("desktop session"));
    request(&mut session, TextSelection::collapsed(3), 2);
    assert!(session.focus_node(Some(N10)).expect("desktop session"));
    assert_eq!(sel_of(&ti), (3, 3));
    assert!(session.focus_node(Some(N11)).expect("desktop session"));
    assert!(session.focus_node(Some(N10)).expect("desktop session"));
    assert_eq!(sel_of(&ti), (11, 11));
}

#[test]
fn request_during_preedit_is_deferred_and_every_cancel_path_replays_it() {
    let (mut session, ti) = focused_with("hello");

    // Preedit("") cancel.
    preedit(&mut session, "に");
    request(&mut session, TextSelection::new(0, 2), 1);
    assert_eq!(sel_of(&ti), (5, 5), "no caret mutation under an active preedit");
    assert_eq!(ti.focus_state().ime_preedit.as_deref(), Some("に"));
    preedit(&mut session, "");
    assert_eq!(ti.focus_state().ime_preedit, None);
    assert_eq!(sel_of(&ti), (0, 2));
    // Replayed once: the user's later caret move survives further commits of gen 1.
    key(&mut session, NamedKey::ArrowRight, ModifiersState::empty());
    assert_eq!(sel_of(&ti), (2, 2));
    session.render_and_rasterize().expect("desktop session");
    assert_eq!(sel_of(&ti), (2, 2));

    // Ime::Disabled cancel.
    preedit(&mut session, "x");
    request(&mut session, TextSelection::collapsed(0), 2);
    assert_eq!(sel_of(&ti), (2, 2));
    session.handle_ime(&Ime::Disabled).expect("desktop session");
    assert_eq!(sel_of(&ti), (0, 0));

    // Escape cancel.
    preedit(&mut session, "y");
    request(&mut session, TextSelection::new(1, 4), 3);
    key(&mut session, NamedKey::Escape, ModifiersState::empty());
    assert_eq!(ti.focus_state().ime_preedit, None);
    assert_eq!(sel_of(&ti), (1, 4));

    // Backspace cancel (drops the preedit only, never the replayed selection's text).
    preedit(&mut session, "z");
    request(&mut session, TextSelection::new(4, 1), 4);
    key(&mut session, NamedKey::Backspace, ModifiersState::empty());
    assert_eq!(session.app().title_value, "hello");
    assert_eq!(sel_of(&ti), (4, 1));

    // Empty Ime::Commit cancel.
    preedit(&mut session, "w");
    request(&mut session, TextSelection::collapsed(5), 5);
    session.handle_ime(&Ime::Commit(String::new())).expect("desktop session");
    assert_eq!(sel_of(&ti), (5, 5));
    assert_eq!(session.app().title_value, "hello");
}

#[test]
fn committed_preedit_consumes_deferred_request_and_value_gen_overrides() {
    let (mut session, ti) = focused_with("hello");
    preedit(&mut session, "日");
    request(&mut session, TextSelection::new(1, 1), 1);
    assert_eq!(sel_of(&ti), (5, 5));
    session.handle_ime(&Ime::Commit("日".into())).expect("desktop session");
    assert_eq!(session.app().title_value, "hello日");
    let end = "hello日".len();
    assert_eq!(sel_of(&ti), (end, end), "the committed text keeps the user's caret");
    session.render_and_rasterize().expect("desktop session");
    assert_eq!(sel_of(&ti), (end, end), "the consumed gen never replays later");
    assert!(session.focus_node(Some(N11)).expect("desktop session"));
    assert!(session.focus_node(Some(N10)).expect("desktop session"));
    assert_eq!(sel_of(&ti), (end, end));

    // A controlled value rewrite (value_gen) drops the preedit, so its selection applies now.
    preedit(&mut session, "z");
    session.app_mut().title_value = "abc".into();
    session.app_mut().title_value_gen = 1;
    request(&mut session, TextSelection::new(1, 2), 2);
    assert_eq!(ti.focus_state().ime_preedit, None);
    assert_eq!(sel_of(&ti), (1, 2));

    // Repeated value_gen reset back to a prior intermediate edit also drops any active preedit
    // and resets the caret cleanly.
    preedit(&mut session, "w");
    session.app_mut().title_value = "ab".into();
    session.app_mut().title_value_gen = 2;
    request(&mut session, TextSelection::default(), 0);
    assert_eq!(ti.focus_state().ime_preedit, None);
    assert_eq!(sel_of(&ti), (2, 2));
}

#[test]
fn navigation_keys_are_inert_while_composing() {
    let (mut session, ti) = focused_with("hello");
    for _ in 0..3 {
        key(&mut session, NamedKey::ArrowLeft, ModifiersState::empty());
    }
    assert_eq!(sel_of(&ti), (2, 2));
    preedit(&mut session, "に");
    session.app_mut().selection_changes.clear();

    let none = ModifiersState::empty();
    let shift = ModifiersState::SHIFT;
    for (k, mods) in [
        (NamedKey::Home, none),
        (NamedKey::End, none),
        (NamedKey::Home, shift),
        (NamedKey::End, shift),
    ] {
        key(&mut session, k, mods);
        assert_eq!(sel_of(&ti), (2, 2), "{k:?} {mods:?} must not move the caret under a preedit");
    }
    session
        .handle_keyboard_input(&Key::Character("a".into()), None, ModifiersState::SUPER)
        .expect("desktop session");
    assert_eq!(sel_of(&ti), (2, 2), "Cmd+A must not select under a preedit");
    assert_eq!(ti.focus_state().ime_preedit.as_deref(), Some("に"));
    assert!(session.app().selection_changes.is_empty());
    assert_eq!(session.app().title_value, "hello");
}

#[test]
fn select_all_pointer_and_a11y_selection_skip_no_op_selection_change() {
    let (mut session, ti) = focused_with("a🚀b");
    let cmd = ModifiersState::SUPER;
    let len = "a🚀b".len();

    session.handle_keyboard_input(&Key::Character("a".into()), None, cmd).expect("desktop session");
    assert_eq!(sel_of(&ti), (0, len));
    assert_eq!(
        session.app().selection_changes,
        vec![(N10, TextSelection::new(0, len as u32))]
    );
    session.app_mut().selection_changes.clear();
    session.handle_keyboard_input(&Key::Character("a".into()), None, cmd).expect("desktop session");
    assert!(session.app().selection_changes.is_empty(), "repeat Cmd+A is a no-op");

    // AccessKit SetTextSelection: char indices map to grapheme-clamped bytes and dispatch.
    let set = |anchor_char, focus_char| ResolvedA11yAction {
        target: N10,
        action: A11yAction::SetTextSelection {
            anchor_char,
            focus_char,
        },
    };
    assert!(session.dispatch_a11y_action(set(1, 2)).expect("desktop session"));
    assert_eq!(sel_of(&ti), (1, 5));
    assert_eq!(
        session.app().selection_changes,
        vec![(N10, TextSelection::new(1, 5))]
    );
    session.app_mut().selection_changes.clear();
    assert!(session.dispatch_a11y_action(set(1, 2)).expect("desktop session"), "still handled");
    assert!(session.app().selection_changes.is_empty(), "unchanged selection emits nothing");

    // Pointer: press then a move that lands on the same caret emits no extra SelectionChange.
    let r10 = session.layout_of(N10).expect("desktop session");
    let mid_y = r10.y + r10.height * 0.5;
    session
        .handle_pointer_down_logical(r10.x + 10.0, mid_y, 0, ModifiersState::empty())
        .expect("desktop session");
    let after_press = session.app().selection_changes.len();
    assert!(!session.handle_pointer_move_logical(r10.x + 10.5, mid_y).expect("desktop session"));
    assert_eq!(session.app().selection_changes.len(), after_press);
    session.handle_pointer_up_logical();
}
