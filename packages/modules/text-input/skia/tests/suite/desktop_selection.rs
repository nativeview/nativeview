//! Drag/double-click/shift selection, clipboard roundtrip, secure-input copy refusal, and
//! hidden / `display: none` input rejection tests (split from `input_tests.rs` to stay `<= 650`
//! lines per file).

use std::path::Path;

use nativeview_abi::{ColorRgba, EventSet, FrameId, InteractionEvent, NodeId, SurfaceId, ValidatedEvents};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{register_core_tables, Display, Interaction, Layout};
use nativeview_text_input::{InputKind, TextInput, TextSelection};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::common::new_text_session;
use nativeview_backend_skia::word_bounds_at;
use nativeview_backend_skia_desktop::{DesktopApp, DesktopHostError, DesktopSession};
use nativeview_text_input_skia::TextInputSkiaSystem;

#[test]
fn drag_double_click_shift_selection_and_clipboard_copy_cut_paste_roundtrip() {
    assert_eq!(word_bounds_at("hello world_42!", 1), (0, 5));
    assert_eq!(word_bounds_at("hello world_42!", 8), (6, 14));
    assert_eq!(word_bounds_at("hello world_42!", 15), (14, 15));

    let (mut session, ti) = new_text_session(false);
    let r10 = session.layout_of(NodeId::new(10, 0)).unwrap();
    let mid_y = r10.y + r10.height * 0.5;
    let none = ModifiersState::empty();
    let shift = ModifiersState::SHIFT;
    let cmd = ModifiersState::SUPER;

    // Focus input 10 and type "hello world".
    session.handle_click_logical(r10.x + 12.0, mid_y).unwrap();
    session.handle_pointer_up_logical();
    session
        .handle_keyboard_input(&Key::Character("hello world".into()), Some("hello world"), none)
        .unwrap();
    assert_eq!(session.app().title_value, "hello world");

    // Shift+Left x5 selects "world"; Cmd+C copies it without altering text.
    for _ in 0..5 {
        assert!(session
            .handle_keyboard_input(&Key::Named(NamedKey::ArrowLeft), None, shift)
            .unwrap());
    }
    assert_eq!(session.selected_text().as_deref(), Some("world"));
    assert!(session
        .handle_keyboard_input(&Key::Character("c".into()), None, cmd)
        .unwrap());
    assert_eq!(
        session.text_exchange_mut().get_text().as_deref(),
        Some("world")
    );
    assert_eq!(session.app().title_value, "hello world");

    // Move Home, Shift+Right x5 selects "hello", Cmd+X cuts it -> " world".
    session
        .handle_keyboard_input(&Key::Named(NamedKey::Home), None, none)
        .unwrap();
    assert_eq!(ti.focus_state().selection_range(), None);
    for _ in 0..5 {
        session
            .handle_keyboard_input(&Key::Named(NamedKey::ArrowRight), None, shift)
            .unwrap();
    }
    assert_eq!(session.selected_text().as_deref(), Some("hello"));
    assert!(session
        .handle_keyboard_input(&Key::Character("x".into()), None, cmd)
        .unwrap());
    assert_eq!(session.app().title_value, " world");
    assert_eq!(
        session.text_exchange_mut().get_text().as_deref(),
        Some("hello")
    );

    // Move End, space, Cmd+V pastes "hello" -> " world hello".
    session
        .handle_keyboard_input(&Key::Named(NamedKey::End), None, none)
        .unwrap();
    session
        .handle_keyboard_input(&Key::Named(NamedKey::Space), Some(" "), none)
        .unwrap();
    assert!(session
        .handle_keyboard_input(&Key::Character("v".into()), None, cmd)
        .unwrap());
    assert_eq!(session.app().title_value, " world hello");

    // Shift+Home selects everything to start; ArrowRight collapses to right edge.
    session
        .handle_keyboard_input(&Key::Named(NamedKey::Home), None, shift)
        .unwrap();
    assert_eq!(
        ti.focus_state().selection_range(),
        Some((0, " world hello".len()))
    );
    session
        .handle_keyboard_input(&Key::Named(NamedKey::ArrowRight), None, none)
        .unwrap();
    assert_eq!(ti.focus_state().selection_range(), None);
    assert_eq!(
        ti.focus_state().caret_byte_index.raw(),
        " world hello".len()
    );

    // Mouse press near start + drag to far right forms a non-empty range selection.
    session
        .handle_pointer_down_logical(r10.x + 10.0, mid_y, 0, none)
        .unwrap();
    assert_eq!(ti.focus_state().caret_byte_index.raw(), 0);
    assert!(session.handle_pointer_move_logical(r10.x + 220.0, mid_y).unwrap());
    let drag_range = ti
        .focus_state()
        .selection_range()
        .expect("drag should create non-empty range selection");
    assert_eq!(drag_range.0, 0);
    assert_eq!(drag_range.1, " world hello".len());
    session.handle_pointer_up_logical();

    // Subsequent pointer move after mouse up does NOT change selection.
    assert!(!session.handle_pointer_move_logical(r10.x + 12.0, mid_y).unwrap());
    assert_eq!(
        ti.focus_state().selection_range(),
        Some(drag_range)
    );

    // Double-click over "world" selects the whole word "world".
    let word_x = r10.x + 28.0;
    session.handle_click_logical(word_x, mid_y).unwrap();
    session.handle_pointer_up_logical();
    session.handle_click_logical(word_x, mid_y).unwrap();
    session.handle_pointer_up_logical();
    assert_eq!(session.selected_text().as_deref(), Some("world"));

    // Secure input (node 11) must refuse Cmd+C so password plaintext never leaks to clipboard.
    let r11 = session.layout_of(NodeId::new(11, 0)).unwrap();
    session
        .handle_click_logical(r11.x + 15.0, r11.y + 15.0)
        .unwrap();
    session.handle_pointer_up_logical();
    session
        .handle_keyboard_input(&Key::Character("a".into()), None, cmd)
        .unwrap();
    assert!(!session
        .handle_keyboard_input(&Key::Character("c".into()), None, cmd)
        .unwrap());
    assert_eq!(
        session.text_exchange_mut().get_text().as_deref(),
        Some("hello"),
        "clipboard must remain unchanged when copying from secureTextEntry"
    );
}

#[test]
fn hidden_input_and_display_none_nodes_have_zero_layout_paint_hit_and_reject_focus() {
    struct HiddenInputApp {
        store: NodeStore,
        encoder: WireEncoder,
        changes: ChangeSet,
        initialized: bool,
        frame_buf: Vec<u8>,
    }

    impl HiddenInputApp {
        fn new() -> Self {
            register_core_tables();
            Self {
                store: NodeStore::new(),
                encoder: WireEncoder::default(),
                changes: ChangeSet::default(),
                initialized: false,
                frame_buf: Vec::new(),
            }
        }
    }

    impl DesktopApp for HiddenInputApp {
        fn generation(&self) -> u64 {
            1
        }

        fn render(&mut self, _frame_id: FrameId) -> &[u8] {
            if !self.initialized {
                let mut tx = self.store.tx();
                for id in [10u32, 11, 12, 13] {
                    let _ = tx.create_at(NodeId::new(id, 0));
                }
                // Node 10: hidden TextInput (`InputKind::Hidden` + `Display::None`, as emitted by `nativeview_ui::TextInput`)
                tx.edit::<TextInput>(NodeId::new(10, 0))
                    .input_kind(InputKind::Hidden)
                    .value("secret");
                tx.edit::<Layout>(NodeId::new(10, 0)).display(Display::None);
                tx.edit::<Interaction>(NodeId::new(10, 0)).listeners(
                    EventSet::one(InteractionEvent::Press)
                        .with(InteractionEvent::Focus)
                        .with(InteractionEvent::Blur),
                );
                // Node 11: Display::None TextInput
                tx.edit::<TextInput>(NodeId::new(11, 0)).value("display-none");
                tx.edit::<Layout>(NodeId::new(11, 0))
                    .display(Display::None)
                    .width(Length::points(180.0))
                    .height(Length::points(36.0));
                tx.edit::<Interaction>(NodeId::new(11, 0)).listeners(
                    EventSet::one(InteractionEvent::Focus).with(InteractionEvent::Blur),
                );
                // Node 12: Display::None parent containing visible-looking TextInput child 13
                tx.edit::<Layout>(NodeId::new(12, 0)).display(Display::None);
                tx.edit::<TextInput>(NodeId::new(13, 0)).value("under-none");
                tx.set_children(NodeId::new(12, 0), &[NodeId::new(13, 0)]);
                tx.set_children(
                    NodeId::ROOT,
                    &[NodeId::new(10, 0), NodeId::new(11, 0), NodeId::new(12, 0)],
                );
                tx.commit_into(&mut self.changes);
                self.initialized = true;
            }
            self.frame_buf.clear();
            self.encoder
                .encode(&self.store, &self.changes, &mut self.frame_buf);
            &self.frame_buf
        }

        fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
            false
        }

        fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
            false
        }

        fn reload(
            &mut self,
            _new_dylib_path: &Path,
            _surface_id: SurfaceId,
            _generation: u64,
            _base_generation: u64,
            _place_remap: &[u8],
        ) -> Result<u64, DesktopHostError> {
            Ok(1)
        }
    }

    let mut session = DesktopSession::new(
        HiddenInputApp::new(),
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 200.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session
        .backend_mut()
        .register_table_system(TextInputSkiaSystem::new());
    session.render_and_rasterize().unwrap();

    assert_eq!(
        session.backend().scene().live_op_count(),
        0,
        "hidden/display:none inputs must produce 0 paint ops"
    );
    for id in [NodeId::new(10, 0), NodeId::new(11, 0), NodeId::new(13, 0)] {
        let r = session.layout_of(id).expect("layout entry");
        assert_eq!((r.width, r.height), (0.0, 0.0), "node {id} must be 0x0");
        assert!(
            !nativeview_engine::is_focusable_node(
                session.store(),
                &session.backend().layout_tree().scene().style_cascade(),
                id,
            ),
            "node {id} must not be focusable"
        );
        assert!(
            !session.focus_node(Some(id)).unwrap(),
            "focus_node({id}) must be rejected"
        );
        assert_eq!(session.backend().focused_node(), None);
    }
    assert!(!session.handle_click_logical(5.0, 5.0).unwrap());
    assert_eq!(session.backend().focused_node(), None);
}

#[test]
fn skia_emits_selection_events_and_applies_controlled_selection_gen() {
    let (mut session, ti) = new_text_session(false);
    let n10 = NodeId::new(10, 0);
    let r10 = session.layout_of(n10).unwrap();
    let mid_y = r10.y + r10.height * 0.5;
    let none = ModifiersState::empty();
    let shift = ModifiersState::SHIFT;
    let cmd = ModifiersState::SUPER;

    // Focus and type "hello 🚀 world".
    session.handle_click_logical(r10.x + 12.0, mid_y).unwrap();
    session.handle_pointer_up_logical();
    session.app_mut().selection_changes.clear();

    session
        .handle_keyboard_input(&Key::Character("hello 🚀 world".into()), Some("hello 🚀 world"), none)
        .unwrap();
    assert_eq!(session.app().title_value, "hello 🚀 world");
    assert_eq!(
        session.app().selection_changes.last().copied(),
        Some((n10, TextSelection::collapsed("hello 🚀 world".len() as u32))),
        "Change event must carry post-edit caret atomically"
    );

    // Shift+Left 5 times emits directional SelectionChange (anchor=16, focus=11).
    for _ in 0..5 {
        session
            .handle_keyboard_input(&Key::Named(NamedKey::ArrowLeft), None, shift)
            .unwrap();
    }
    assert_eq!(
        session.app().selection_changes.last().copied(),
        Some((n10, TextSelection::new(16, 11)))
    );

    // Cmd+A emits full selection (0, 16).
    session
        .handle_keyboard_input(&Key::Character("a".into()), None, cmd)
        .unwrap();
    assert_eq!(
        session.app().selection_changes.last().copied(),
        Some((n10, TextSelection::new(0, 16)))
    );

    // Programmatic controlled value_gen + selection_gen update sets exact selection (clamping mid-emoji).
    session.app_mut().title_value = "a🚀b".to_owned();
    session.app_mut().title_value_gen = 1;
    session.app_mut().title_selection = TextSelection::new(2, 6); // 2 is inside 🚀 -> clamps to 1
    session.app_mut().title_selection_gen = 1;
    session.render_and_rasterize().expect("controlled sync");

    let focus = ti.focus_state();
    assert_eq!(focus.selection_anchor, 1);
    assert_eq!(focus.caret_byte_index.raw(), 6);
    assert_eq!(session.selected_text().as_deref(), Some("🚀b"));

    // Pointer click inside input moves caret and emits SelectionChange.
    session.app_mut().selection_changes.clear();
    session.handle_click_logical(r10.x + 11.0, mid_y).unwrap();
    session.handle_pointer_up_logical();
    assert!(
        !session.app().selection_changes.is_empty(),
        "pointer click changing caret must emit SelectionChange"
    );
}

#[test]
fn skia_selection_rect_query_and_multiline_range_union() {
    use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
    use nativeview_backend_skia::{RetainedEditHost, SkiaBackend};
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{FlexDirection, Interaction, Layout, Typography};
    use nativeview_tables::FocusModality;
    use nativeview_text_input::{
        text_input_selection_rect, TextInput, TextInputEvent, TextRectQuery,
    };
    use nativeview_text_input_skia::TextInputSkiaSystem;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let input = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(320.0))
            .height(Length::points(180.0));
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(240.0))
            .height(Length::points(80.0));
        tx.edit::<Typography>(n).font_size(16.0);
        tx.edit::<Interaction>(n).focusable(true);
        tx.edit::<TextInput>(n)
            .multiline(true)
            .value("Hello @bob\nWorld")
            .listen(TextInputEvent::SelectionRect);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = SkiaBackend::new();
    let ti = TextInputSkiaSystem::new();
    backend.register_table_system(ti.clone());
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 320.0, height: 180.0, scale_factor: 2.0 });
    backend.commit(&store, &changes).expect("commit");
    backend.set_focused_node_with_modality(&store, Some(input), FocusModality::Keyboard);
    ti.set_caret_and_selection(&store, 10, 10);

    let vrect = backend.layout_of(input).expect("input rect");
    let caret_at_6 = ti
        .controller()
        .selection_rect(&store, backend.text_engine(), input, vrect, TextRectQuery::Caret(6), 2.0)
        .expect("caret at @");
    let caret_at_10 = ti
        .controller()
        .selection_rect(&store, backend.text_engine(), input, vrect, TextRectQuery::LiveSelection, 2.0)
        .expect("live caret");
    assert!(!caret_at_6.is_range);
    assert!(caret_at_10.x > caret_at_6.x, "caret at byte 10 must be right of '@' at byte 6");

    let ranged = ti
        .controller()
        .selection_rect(
            &store,
            backend.text_engine(),
            input,
            vrect,
            TextRectQuery::Range { start: 6, end: 16 },
            2.0,
        )
        .expect("multiline selection rect");
    assert!(ranged.is_range);
    assert!(ranged.height > caret_at_6.height, "two-line selection must span both lines");

    // Explicit rect_query_gen via sync_edit_geometry_events echoes query_gen.
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(input)
            .rect_query_start(6)
            .rect_query_end(10)
            .rect_query_gen(4);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit query");
    let mut out = EventBatchBuf::new();
    assert!(backend.sync_edit_geometry_events(&store, SurfaceId::ROOT, TimestampUs(1), &mut out));
    let view = out.as_validated();
    let queried = text_input_selection_rect(&view.get(0).unwrap()).expect("queried selection rect");
    assert_eq!(queried.query_gen, 4);
    assert!(queried.is_range);
    assert!(queried.width > 0.0 && queried.height > 0.0);
}

#[test]
fn skia_desktop_focus_emits_initial_live_selection_rect_without_rerender() {
    use nativeview_tables::FocusModality;
    use nativeview_text_input::{text_input_selection_rect, TextInputEvent, TextSelectionRect};

    struct PassiveRectApp {
        input: NodeId,
        store: NodeStore,
        encoder: WireEncoder,
        changes: ChangeSet,
        frame_buf: Vec<u8>,
        initialized: bool,
        rects: Vec<TextSelectionRect>,
    }
    impl DesktopApp for PassiveRectApp {
        fn render(&mut self, _frame_id: FrameId) -> &[u8] {
            let mut tx = self.store.tx();
            if !self.initialized {
                let _ = tx.create_at(NodeId::ROOT);
                let _ = tx.create_at(self.input);
                tx.edit::<Layout>(self.input)
                    .width(Length::points(200.0))
                    .height(Length::points(40.0));
                tx.edit::<Interaction>(self.input).focusable(true);
                tx.edit::<TextInput>(self.input)
                    .value("hello")
                    .listeners(EventSet::one(TextInputEvent::SelectionRect));
                tx.set_children(NodeId::ROOT, &[self.input]);
                self.initialized = true;
            }
            tx.commit_into(&mut self.changes);
            self.frame_buf.clear();
            self.encoder.encode(&self.store, &self.changes, &mut self.frame_buf);
            &self.frame_buf
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            for ev in events.iter() {
                if let Some(r) = text_input_selection_rect(&ev) {
                    self.rects.push(r);
                }
            }
            false // no rerender
        }
        fn generation(&self) -> u64 {
            1
        }
        fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
            false
        }
        fn reload(
            &mut self,
            _new_dylib_path: &Path,
            _surface_id: SurfaceId,
            _generation: u64,
            _base_generation: u64,
            _place_remap: &[u8],
        ) -> Result<u64, DesktopHostError> {
            Ok(1)
        }
    }

    register_core_tables();
    let target = NodeId::new(10, 0);
    let app = PassiveRectApp {
        input: target,
        store: NodeStore::new(),
        encoder: WireEncoder::default(),
        changes: ChangeSet::default(),
        frame_buf: Vec::new(),
        initialized: false,
        rects: Vec::new(),
    };
    let ti = TextInputSkiaSystem::new();
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 180.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    session.backend_mut().register_table_system(ti);
    session.render_and_rasterize().expect("initial render");
    assert!(session.app().rects.is_empty());
    assert!(session.focus_node_with_modality(Some(target), FocusModality::Keyboard).expect("focus"));
    assert!(
        !session.app().rects.is_empty(),
        "focus without rerender must emit initial live SelectionRect"
    );
    assert_eq!(session.app().rects[0].query_gen, 0);
    assert!(session.app().rects[0].height > 0.0);
}
