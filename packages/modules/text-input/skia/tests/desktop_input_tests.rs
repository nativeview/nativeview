mod common;

use nve_abi::{ColorRgba, NodeId};
use winit::event::Ime;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use common::{format_keydown_shorthand, new_text_session};

const FOCUS_RING_COLOR: ColorRgba = ColorRgba::rgb(56, 189, 248);

#[test]
fn format_keydown_shorthand_produces_compact_strings() {
    assert_eq!(format_keydown_shorthand("k", true, false, false, false), "Cmd+k");
    assert_eq!(
        format_keydown_shorthand("Enter", false, true, true, false),
        "Ctrl+Shift+Enter"
    );
    assert_eq!(
        format_keydown_shorthand("ArrowDown", false, false, false, false),
        "ArrowDown"
    );
    assert_eq!(
        format_keydown_shorthand("Escape", false, false, false, false),
        "Escape"
    );
    assert_eq!(
        format_keydown_shorthand("x", true, true, true, true),
        "Cmd+Ctrl+Shift+Alt+x"
    );
}

#[test]
fn click_focus_and_blur_transitions_emit_events_and_update_focus_ring_pixels() {
    let (mut session, _ti) = new_text_session(false);
    let r10 = session.layout_of(NodeId::new(10, 0)).unwrap();
    let r11 = session.layout_of(NodeId::new(11, 0)).unwrap();

    // Click node 10 -> Focus(10) and sky-blue focus ring painted.
    assert!(session
        .handle_click_logical(r10.x + 20.0, r10.y + 18.0)
        .unwrap());
    assert_eq!(session.focused_node(), Some(NodeId::new(10, 0)));
    assert_eq!(session.app().focus_log, vec![(NodeId::new(10, 0), "focus")]);
    assert_eq!(
        session
            .pixel_buffer()
            .get_rgb((r10.x + r10.width * 0.5) as u32, r10.y as u32),
        Some((FOCUS_RING_COLOR.r, FOCUS_RING_COLOR.g, FOCUS_RING_COLOR.b))
    );

    // Click node 11 -> Blur(10) + Focus(11), focus ring moves from 10 to 11.
    assert!(session
        .handle_click_logical(r11.x + 20.0, r11.y + 18.0)
        .unwrap());
    assert_eq!(session.focused_node(), Some(NodeId::new(11, 0)));
    assert_eq!(
        session.app().focus_log,
        vec![(NodeId::new(10, 0), "focus"), (NodeId::new(10, 0), "blur"), (NodeId::new(11, 0), "focus")]
    );
    assert_ne!(
        session
            .pixel_buffer()
            .get_rgb((r10.x + r10.width * 0.5) as u32, r10.y as u32),
        Some((FOCUS_RING_COLOR.r, FOCUS_RING_COLOR.g, FOCUS_RING_COLOR.b))
    );
    assert_eq!(
        session
            .pixel_buffer()
            .get_rgb((r11.x + r11.width * 0.5) as u32, r11.y as u32),
        Some((FOCUS_RING_COLOR.r, FOCUS_RING_COLOR.g, FOCUS_RING_COLOR.b))
    );

    // Click outside all inputs -> Blur(11), focus ring disappears.
    assert!(session.handle_click_logical(310.0, 210.0).unwrap());
    assert_eq!(session.focused_node(), None);
    assert_eq!(
        session.app().focus_log,
        vec![
            (NodeId::new(10, 0), "focus"),
            (NodeId::new(10, 0), "blur"),
            (NodeId::new(11, 0), "focus"),
            (NodeId::new(11, 0), "blur")
        ]
    );
    assert_ne!(
        session
            .pixel_buffer()
            .get_rgb((r11.x + r11.width * 0.5) as u32, r11.y as u32),
        Some((FOCUS_RING_COLOR.r, FOCUS_RING_COLOR.g, FOCUS_RING_COLOR.b))
    );
}

#[test]
fn keyboard_editing_supports_utf8_navigation_backspace_delete_select_all_and_submit() {
    let (mut session, ti) = new_text_session(false);
    let r10 = session.layout_of(NodeId::new(10, 0)).unwrap();
    session
        .handle_click_logical(r10.x + 15.0, r10.y + 15.0)
        .unwrap();

    let none = ModifiersState::empty();
    let cmd = ModifiersState::SUPER;

    // Type "café" + space + "🚀".
    for ch in ["c", "a", "f", "é"] {
        assert!(session
            .handle_keyboard_input(&Key::Character(ch.into()), Some(ch), none)
            .unwrap());
    }
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::Space), Some(" "), none)
        .unwrap());
    assert!(session
        .handle_keyboard_input(&Key::Character("🚀".into()), Some("🚀"), none)
        .unwrap());
    assert_eq!(session.app().title_value, "café 🚀");

    // ArrowLeft moves cleanly over the 4-byte emoji scalar and space; Backspace deletes 'é'.
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::ArrowLeft), None, none)
        .unwrap());
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::ArrowLeft), None, none)
        .unwrap());
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::Backspace), None, none)
        .unwrap());
    assert_eq!(session.app().title_value, "caf 🚀");

    // Insert 'e' at caret -> "cafe 🚀".
    assert!(session
        .handle_keyboard_input(&Key::Character("e".into()), Some("e"), none)
        .unwrap());
    assert_eq!(session.app().title_value, "cafe 🚀");

    // Home -> Delete removes leading 'c' -> "afe 🚀".
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::Home), None, none)
        .unwrap());
    assert_eq!(ti.focus_state().caret_byte_index, 0);
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::Delete), None, none)
        .unwrap());
    assert_eq!(session.app().title_value, "afe 🚀");

    // ArrowRight -> End -> type '!' -> "afe 🚀!".
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::ArrowRight), None, none)
        .unwrap());
    assert_eq!(ti.focus_state().caret_byte_index, 1);
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::End), None, none)
        .unwrap());
    assert!(session
        .handle_keyboard_input(&Key::Character("!".into()), Some("!"), none)
        .unwrap());
    assert_eq!(session.app().title_value, "afe 🚀!");

    // Cmd+A selects all; typing replaces entire text -> "done".
    assert!(session
        .handle_keyboard_input(&Key::Character("a".into()), None, cmd)
        .unwrap());
    assert_eq!(ti.focus_state().selection_range(), Some((0, "afe 🚀!".len())));
    assert!(session
        .handle_keyboard_input(&Key::Character("done".into()), Some("done"), none)
        .unwrap());
    assert_eq!(ti.focus_state().selection_range(), None);
    assert_eq!(session.app().title_value, "done");

    // Enter emits typed Submit on the focused TextInput node.
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::Enter), None, none)
        .unwrap());
    assert_eq!(session.app().submits, vec![(NodeId::new(10, 0), "done".to_string())]);
}

#[test]
fn cjk_ime_preedit_commit_and_escape_behavior() {
    let (mut session, ti) = new_text_session(true);
    let r10 = session.layout_of(NodeId::new(10, 0)).unwrap();
    session
        .handle_click_logical(r10.x + 15.0, r10.y + 15.0)
        .unwrap();

    let none = ModifiersState::empty();
    // Type ASCII prefix "NVE " first.
    assert!(session
        .handle_keyboard_input(&Key::Character("NVE ".into()), Some("NVE "), none)
        .unwrap());
    let changes_before = session.app().text_changes.len();

    // IME Preedit renders composition preview without firing premature TextChange.
    assert!(session
        .handle_ime(&Ime::Preedit("にほん".to_string(), Some((0, "にほん".len()))))
        .unwrap());
    assert_eq!(ti.focus_state().ime_preedit.as_deref(), Some("にほん"));
    assert_eq!(session.app().text_changes.len(), changes_before);

    // Pressing Escape while IME preedit is active cancels preedit without blurring.
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::Escape), None, none)
        .unwrap());
    assert_eq!(ti.focus_state().ime_preedit.as_deref(), None);
    assert_eq!(session.focused_node(), Some(NodeId::new(10, 0)));

    // Re-enter IME composition and Commit CJK text -> emits TextChange and clears preedit.
    assert!(session
        .handle_ime(&Ime::Preedit("かんじ".to_string(), Some((0, "かんじ".len()))))
        .unwrap());
    assert!(session
        .handle_ime(&Ime::Commit("漢字".to_string()))
        .unwrap());
    assert_eq!(ti.focus_state().ime_preedit.as_deref(), None);
    assert_eq!(session.app().title_value, "NVE 漢字");
    assert_eq!(ti.focus_state().caret_byte_index, "NVE 漢字".len());

    // Cmd+K while focused forwards binary keydown shortcut instead of typing 'k'.
    assert!(session
        .handle_keyboard_input(&Key::Character("k".into()), None, ModifiersState::SUPER)
        .unwrap());
    assert_eq!(session.app().title_value, "NVE 漢字");
    assert_eq!(session.app().keydowns.last().map(|(_, s)| s.as_str()), Some("Cmd+k"));

    // Escape when no IME preedit is active forwards Escape keydown without forcibly blurring
    // the TextInput (matching Web browser semantics so overlays/popovers decide focus return).
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::Escape), None, none)
        .unwrap());
    assert_eq!(session.focused_node(), Some(NodeId::new(10, 0)));
    assert_eq!(
        session.app().keydowns.last().map(|(_, s)| s.as_str()),
        Some("Escape")
    );
}

#[test]
fn uncontrolled_text_input_updates_value_and_caret_locally() {
    let (mut session, ti) = new_text_session(false);
    let r12 = session.layout_of(NodeId::new(12, 0)).unwrap();
    session
        .handle_click_logical(r12.x + 15.0, r12.y + 15.0)
        .unwrap();
    assert_eq!(session.focused_node(), Some(NodeId::new(12, 0)));

    let none = ModifiersState::empty();
    assert!(session
        .handle_keyboard_input(&Key::Character("hi".into()), Some("hi"), none)
        .unwrap());
    assert_eq!(session.backend().editable_node_value(session.store(), NodeId::new(12, 0)).as_deref(), Some("hi"));
    assert_eq!(ti.focus_state().caret_byte_index, 2);

    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::Backspace), None, none)
        .unwrap());
    assert_eq!(session.backend().editable_node_value(session.store(), NodeId::new(12, 0)).as_deref(), Some("h"));
    assert_eq!(ti.focus_state().caret_byte_index, 1);
}

#[test]
fn dvorak_and_azerty_shortcuts_inside_text_input_and_bare_modifier_modality() {
    use nve_backend_skia::FocusModality;
    use winit::keyboard::{KeyCode, PhysicalKey};

    let (mut session, ti) = new_text_session(false);
    let r10 = session.layout_of(NodeId::new(10, 0)).unwrap();
    session.handle_click_logical(r10.x + 10.0, r10.y + 10.0).unwrap();
    assert_eq!(session.focused_node(), Some(NodeId::new(10, 0)));
    assert!(session.text_exchange_mut().set_text("CLIPBOARD"));

    // Pointer click established Pointer modality; pressing bare Shift/Super must NOT flip it.
    assert_eq!(
        session.backend().interaction_tracker().last_input_modality(),
        FocusModality::Pointer
    );
    let _ = session
        .handle_keyboard_input_ex(
            &Key::Named(NamedKey::Shift),
            PhysicalKey::Code(KeyCode::ShiftLeft),
            None,
            ModifiersState::SHIFT,
            false,
        )
        .unwrap();
    assert_eq!(
        session.backend().interaction_tracker().last_input_modality(),
        FocusModality::Pointer,
        "bare modifier press must not switch modality from Pointer to Keyboard"
    );

    // Seed input text before verifying non-QWERTY Latin shortcuts and Cyrillic clipboard parity.
    assert!(session
        .handle_keyboard_input(&Key::Character("Hello".into()), Some("Hello"), ModifiersState::empty())
        .unwrap());
    assert_eq!(session.app().title_value, "Hello");

    // Dvorak Cmd+K emits logical 'k' on physical KeyV: MUST forward KeyDown (NOT Paste).
    assert!(session
        .handle_keyboard_input_ex(
            &Key::Character("k".into()),
            PhysicalKey::Code(KeyCode::KeyV),
            None,
            ModifiersState::SUPER,
            false,
        )
        .unwrap());
    assert_eq!(
        session.app().title_value,
        "Hello",
        "Dvorak Cmd+K (physical KeyV) must not hijack into Paste"
    );
    assert_eq!(
        session.app().keydowns.last().map(|(_, s)| s.as_str()),
        Some("Cmd+k")
    );

    // French AZERTY Cmd+Q emits logical 'q' on physical KeyA: MUST forward KeyDown (NOT SelectAll).
    assert!(session
        .handle_keyboard_input_ex(
            &Key::Character("q".into()),
            PhysicalKey::Code(KeyCode::KeyA),
            None,
            ModifiersState::SUPER,
            false,
        )
        .unwrap());
    assert_eq!(
        ti.focus_state().selection_range(),
        None,
        "AZERTY Cmd+Q (physical KeyA) must not hijack into SelectAll"
    );
    assert_eq!(
        session.app().keydowns.last().map(|(_, s)| s.as_str()),
        Some("Cmd+q")
    );

    // Non-Latin Russian Cyrillic Cmd+с on physical KeyC still triggers SelectAll + Copy!
    assert!(session
        .handle_keyboard_input_ex(
            &Key::Character("ф".into()),
            PhysicalKey::Code(KeyCode::KeyA),
            None,
            ModifiersState::SUPER,
            false,
        )
        .unwrap());
    assert_eq!(session.selected_text().as_deref(), Some("Hello"));
    assert!(session
        .handle_keyboard_input_ex(
            &Key::Character("с".into()),
            PhysicalKey::Code(KeyCode::KeyC),
            None,
            ModifiersState::SUPER,
            false,
        )
        .unwrap());
    assert_eq!(session.text_exchange_mut().get_text().as_deref(), Some("Hello"));
}
