use nativeview_abi::{ColorRgba, NodeId};
use nativeview_backend_skia::RetainedEditHost;
use winit::event::Ime;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::common::{format_keydown_shorthand, new_text_session};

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
    assert_eq!(ti.focus_state().caret_byte_index.raw(), 0);
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::Delete), None, none)
        .unwrap());
    assert_eq!(session.app().title_value, "afe 🚀");

    // ArrowRight -> End -> type '!' -> "afe 🚀!".
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::ArrowRight), None, none)
        .unwrap());
    assert_eq!(ti.focus_state().caret_byte_index.raw(), 1);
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
    // Type ASCII prefix "NV " first.
    assert!(session
        .handle_keyboard_input(&Key::Character("NV ".into()), Some("NV "), none)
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
    assert_eq!(session.app().title_value, "NV 漢字");
    assert_eq!(ti.focus_state().caret_byte_index.raw(), "NV 漢字".len());

    // Cmd+K while focused forwards binary keydown shortcut instead of typing 'k'.
    assert!(session
        .handle_keyboard_input(&Key::Character("k".into()), None, ModifiersState::SUPER)
        .unwrap());
    assert_eq!(session.app().title_value, "NV 漢字");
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
    assert_eq!(ti.focus_state().caret_byte_index.raw(), 2);

    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::Backspace), None, none)
        .unwrap());
    assert_eq!(session.backend().editable_node_value(session.store(), NodeId::new(12, 0)).as_deref(), Some("h"));
    assert_eq!(ti.focus_state().caret_byte_index.raw(), 1);
}

#[test]
fn dvorak_and_azerty_shortcuts_inside_text_input_and_bare_modifier_modality() {
    use nativeview_backend_skia::FocusModality;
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

struct CustomInputsApp {
    store: nativeview_store::NodeStore,
    encoder: nativeview_store::wire::WireEncoder,
    changes: nativeview_store::ChangeSet,
    frame_buf: Vec<u8>,
    initialized: bool,
    consume_events: bool,
    text_changes: Vec<(NodeId, String)>,
    setup: fn(&mut nativeview_store::Transaction<'_>),
}

impl CustomInputsApp {
    fn new(consume_events: bool, setup: fn(&mut nativeview_store::Transaction<'_>)) -> Self {
        nativeview_tables::tables::register_core_tables();
        Self {
            store: nativeview_store::NodeStore::new(),
            encoder: nativeview_store::wire::WireEncoder::default(),
            changes: nativeview_store::ChangeSet::default(),
            frame_buf: Vec::new(),
            initialized: false,
            consume_events,
            text_changes: Vec::new(),
            setup,
        }
    }
}

impl nativeview_backend_skia_desktop::DesktopApp for CustomInputsApp {
    fn generation(&self) -> u64 {
        1
    }
    fn render(&mut self, _frame_id: nativeview_abi::FrameId) -> &[u8] {
        let mut tx = self.store.tx();
        if !self.initialized {
            (self.setup)(&mut tx);
            self.initialized = true;
        }
        tx.commit_into(&mut self.changes);
        self.frame_buf.clear();
        self.encoder.encode(&self.store, &self.changes, &mut self.frame_buf);
        &self.frame_buf
    }
    fn dispatch_events(&mut self, events: nativeview_abi::ValidatedEvents<'_>) -> bool {
        for ev in events.iter() {
            if nativeview_text_input::text_input_event(&ev) == Some(nativeview_text_input::TextInputEvent::Change)
            {
                self.text_changes.push((ev.node(), ev.text().to_owned()));
            }
        }
        // No node listens for `KeyDown`: the app consumes only control events.
        self.consume_events
            && events.iter().any(|ev| ev.interaction() != Some(nativeview_abi::InteractionEvent::KeyDown))
    }
    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }
    fn reload(
        &mut self,
        _new_dylib_path: &std::path::Path,
        _surface_id: nativeview_abi::SurfaceId,
        _generation: u64,
        _base_generation: u64,
        _place_remap: &[u8],
    ) -> Result<u64, nativeview_backend_skia_desktop::DesktopHostError> {
        Ok(1)
    }
}

fn new_custom_session(
    consume_events: bool,
    setup: fn(&mut nativeview_store::Transaction<'_>),
) -> (
    nativeview_backend_skia_desktop::DesktopSession<CustomInputsApp>,
    nativeview_text_input_skia::TextInputSkiaSystem,
) {
    use nativeview_engine::InMemoryTextExchange;
    use nativeview_backend_skia_desktop::DesktopSession;
    let ti = nativeview_text_input_skia::TextInputSkiaSystem::new();
    let mut session = DesktopSession::new(
        CustomInputsApp::new(consume_events, setup),
        nativeview_abi::SurfaceId::ROOT,
        nativeview_engine::Viewport { width: 320.0, height: 180.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    )
    .with_text_exchange(Box::new(InMemoryTextExchange::new()));
    session.backend_mut().register_table_system(ti.clone());
    session.render_and_rasterize().expect("initial custom render");
    (session, ti)
}

#[test]
fn read_only_blocks_keyboard_and_ime_edits_while_allowing_navigation_selection_and_copy() {
    use nativeview_store::{Length, Rgba};
    use nativeview_tables::tables::{Interaction, Layout, Typography, Visual};
    use nativeview_text_input::TextInput;

    let (mut session, ti) = new_custom_session(true, |tx| {
        let n = NodeId::new(10, 0);
        let _ = tx.create_at(n);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Interaction>(n).focusable(true).captures_text_keys(true);
        tx.edit::<Layout>(n).width(Length::points(240.0)).height(Length::points(36.0));
        tx.edit::<Visual>(n).background(Rgba::rgb(30, 41, 59));
        tx.edit::<Typography>(n).font_size(14.0).color(Rgba::WHITE);
        tx.edit::<TextInput>(n).value("ReadOnly123").read_only(true);
    });
    let nid = NodeId::new(10, 0);
    let r = session.layout_of(nid).unwrap();
    session.handle_click_logical(r.x + 10.0, r.y + 10.0).unwrap();
    assert_eq!(session.focused_node(), Some(nid));

    let none = ModifiersState::empty();
    let cmd = ModifiersState::SUPER;
    assert!(session.text_exchange_mut().set_text("PASTED"));

    // Exercise Backspace at the end and Delete at the start, where each could remove text.
    let end = "ReadOnly123".len();
    ti.set_caret_and_selection(session.store(), end, end);
    assert!(!session.handle_keyboard_input(&Key::Character("z".into()), Some("z"), none).unwrap());
    assert!(!session.handle_keyboard_input(&Key::Named(NamedKey::Backspace), None, none).unwrap());
    assert_eq!(ti.focus_state().caret_byte_index.raw(), end);
    assert!(session.handle_keyboard_input(&Key::Named(NamedKey::Home), None, none).unwrap());
    assert_eq!(ti.focus_state().caret_byte_index.raw(), 0);
    assert!(!session.handle_keyboard_input(&Key::Named(NamedKey::Delete), None, none).unwrap());
    assert!(!session.handle_keyboard_input(&Key::Character("v".into()), None, cmd).unwrap());
    assert!(!session.handle_ime(&Ime::Preedit("にほん".into(), Some((0, 9)))).unwrap());
    assert_eq!(ti.focus_state().ime_preedit, None);
    assert!(!session.handle_ime(&Ime::Commit("漢字".into())).unwrap());

    // Navigation, SelectAll, and Copy still work, while Cut is ignored.
    assert!(session.handle_keyboard_input(&Key::Named(NamedKey::End), None, none).unwrap());
    assert_eq!(ti.focus_state().caret_byte_index.raw(), end);
    assert!(session.handle_keyboard_input(&Key::Named(NamedKey::ArrowLeft), None, ModifiersState::SHIFT).unwrap());
    assert_eq!(session.selected_text().as_deref(), Some("3"));
    assert!(session.handle_keyboard_input(&Key::Character("a".into()), None, cmd).unwrap());
    assert_eq!(session.selected_text().as_deref(), Some("ReadOnly123"));
    assert!(!session.handle_keyboard_input(&Key::Character("x".into()), None, cmd).unwrap());
    assert!(session.handle_keyboard_input(&Key::Character("c".into()), None, cmd).unwrap());
    assert_eq!(session.text_exchange_mut().get_text().as_deref(), Some("ReadOnly123"));

    // `Ime::Disabled` still clears any pre-existing preedit cleanly.
    ti.set_ime_preedit(Some("stale".into()), Some((0, 5)));
    assert!(session.handle_ime(&Ime::Disabled).unwrap());
    assert_eq!(ti.focus_state().ime_preedit, None);

    assert_eq!(
        session.backend().editable_node_value(session.store(), nid).as_deref(),
        Some("ReadOnly123")
    );
    assert!(session.app().text_changes.is_empty());
}

#[test]
fn password_with_multiline_sanitizes_pasted_newlines_and_tabs() {
    use nativeview_store::{Length, Rgba};
    use nativeview_tables::tables::{FlexDirection, Interaction, Layout, Typography};
    use nativeview_text_input::{InputKind, TextInput};

    let (mut session, _ti) = new_custom_session(true, |tx| {
        let a = NodeId::new(10, 0);
        let b = NodeId::new(11, 0);
        let _ = tx.create_at(a);
        let _ = tx.create_at(b);
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);
        tx.set_children(NodeId::ROOT, &[a, b]);
        for n in [a, b] {
            tx.edit::<Interaction>(n).focusable(true).captures_text_keys(true);
            tx.edit::<Layout>(n).width(Length::points(220.0)).height(Length::points(36.0));
            tx.edit::<Typography>(n).font_size(14.0).color(Rgba::WHITE);
        }
        tx.edit::<TextInput>(a).secure(true).multiline(true);
        tx.edit::<TextInput>(b).input_kind(InputKind::Password).multiline(true);
    });
    assert!(session.text_exchange_mut().set_text("a\nb\tc"));
    for nid in [NodeId::new(10, 0), NodeId::new(11, 0)] {
        let r = session.layout_of(nid).unwrap();
        session.handle_click_logical(r.x + 10.0, r.y + 10.0).unwrap();
        assert!(session
            .handle_keyboard_input(&Key::Character("v".into()), None, ModifiersState::SUPER)
            .unwrap());
        assert_eq!(
            session.backend().editable_node_value(session.store(), nid).as_deref(),
            Some("a b c")
        );
    }
}

#[test]
fn submit_canceling_ime_preedit_invalidates_paint_and_a11y_even_when_unhandled() {
    use nativeview_store::{Length, Rgba};
    use nativeview_tables::tables::{Interaction, Layout, Typography, Visual};
    use nativeview_text_input::TextInput;

    let (mut session, ti) = new_custom_session(false, |tx| {
        let n = NodeId::new(10, 0);
        let _ = tx.create_at(n);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Interaction>(n).focusable(true).captures_text_keys(true);
        tx.edit::<Layout>(n).width(Length::points(240.0)).height(Length::points(36.0));
        tx.edit::<Visual>(n).background(Rgba::rgb(30, 41, 59));
        tx.edit::<Typography>(n).font_size(14.0).color(Rgba::WHITE);
        tx.edit::<TextInput>(n).value("hi");
    });
    let nid = NodeId::new(10, 0);
    let r = session.layout_of(nid).unwrap();
    session.handle_click_logical(r.x + 10.0, r.y + 10.0).unwrap();
    assert!(session
        .handle_ime(&Ime::Preedit("にほん".into(), Some((0, "にほん".len()))))
        .unwrap());
    assert_eq!(ti.focus_state().ime_preedit.as_deref(), Some("にほん"));

    let before_px = session.pixel_buffer().pixels().to_vec();
    session.mark_a11y_full_synced();
    assert!(!session.has_pending_a11y_dirty());

    // App ignores both Submit and fallback KeyDown, yet paint + AccessKit MUST still update!
    assert!(session
        .handle_keyboard_input(&Key::Named(NamedKey::Enter), None, ModifiersState::empty())
        .unwrap());
    assert_eq!(ti.focus_state().ime_preedit, None);
    assert!(
        session.has_pending_a11y_dirty(),
        "Submit canceling IME preedit must mark AccessKit dirty even when unhandled"
    );
    assert_ne!(
        before_px.as_slice(),
        session.pixel_buffer().pixels(),
        "Submit canceling IME preedit must repaint pixels even when unhandled"
    );
}

#[test]
fn value_gen_bump_clears_uncontrolled_value_on_controlled_reset_to_empty() {
    use nativeview_backend_skia::EditHandler;
    use nativeview_store::{ChangeSet, NodeStore};
    use nativeview_text_input::TextInput;

    let ti = nativeview_text_input_skia::TextInputSkiaSystem::new();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let nid = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<TextInput>(n).value("").value_gen(0);
        tx.commit_into(&mut changes);
        n
    };

    let ctrl = ti.controller();
    ctrl.on_focus_changed(&store, None, Some(nid));
    // Simulate user typing "abc" into an uncontrolled/empty-backed input with an active selection.
    ti.set_uncontrolled_value(&store, Some("abc".into()), 3);
    ti.set_caret_and_selection(&store, 3, 1);
    assert_eq!(ti.value(&store, nid).as_deref(), Some("abc"));
    assert_eq!(ctrl.selection_bytes(nid), Some((1, 3)));

    // Commit without bumping `value_gen` keeps uncontrolled edits intact.
    ctrl.on_commit_sync(&store, nid);
    assert_eq!(ti.value(&store, nid).as_deref(), Some("abc"));

    // Controlled reset to `""` via `value_gen` bump MUST clear `uncontrolled_value` and reset caret/selection.
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(nid).value("").value_gen(1);
        tx.commit_into(&mut changes);
    }
    ctrl.on_commit_sync(&store, nid);
    assert_eq!(ti.focus_state().uncontrolled_value, None);
    assert_eq!(ti.value(&store, nid).as_deref(), Some(""));
    assert_eq!(ctrl.selection_bytes(nid), Some((0, 0)));

    // Controlled reset to a non-empty value via `value_gen` bump collapses selection cleanly to the end.
    ti.set_uncontrolled_value(&store, Some("stale".into()), 2);
    ti.set_caret_and_selection(&store, 2, 0);
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(nid).value("fresh").value_gen(2);
        tx.commit_into(&mut changes);
    }
    ctrl.on_commit_sync(&store, nid);
    assert_eq!(ti.focus_state().uncontrolled_value, None);
    assert_eq!(ti.value(&store, nid).as_deref(), Some("fresh"));
    assert_eq!(ctrl.selection_bytes(nid), Some((5, 5)));
}
