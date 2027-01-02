//! End-to-end `DesktopSession` integration tests for:
//! - Focused-node `Cmd+V` / `Ctrl+V` keyboard paste dispatch (`InteractionEvent::Paste`) reading
//!   a single rich clipboard snapshot (text + sanitized HTML + binary image bytes) with
//!   `prevent_default()` suppression;
//! - Unfocused root fallback paste dispatch;
//! - Direct `DesktopSession::dispatch_paste` with rich HTML and binary image bytes;
//! - Scroll-driven `LayoutEvent::Visibility` enter/exit transitions on `DesktopSession`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{ColorRgba, EventBatchBuf, PasteFileInput, SurfaceId, TimestampUs, VisibilityOptions};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::{
    A11yEditOp, CosmicTextEngine, EditCtx, EditHandler, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome,
    CompositorTableSystem, FocusModality, PluginCanvas, SkiaTableSystem,
};
use nativeview_backend_skia_desktop::{DesktopSession, RuntimeAppDesktopBridge};
use nativeview_engine::{
    InMemoryTextExchange, LayoutRect, PasteClipboardFile, PasteClipboardSnapshot, TextExchange,
    Viewport,
};
use nativeview_layout::TextMeasurer;
use nativeview_reactive::Signal;
use nativeview_store::{Length, NodeId, NodeStore, NvTable, TableSlot};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    register_core_tables, FlexDirection, FocusRequestToken, Interaction, Overflow, Overlay,
    OverlayFlags, OverlayLayer, ScrollAxes,
};
use nativeview_test_support::{count_allocs, install_counting_allocator, trace_allocs};
use nativeview_view::{table_fn, use_node_ref, Node, NodeRef, ScrollProps};
use winit::keyboard::{Key, ModifiersState};

install_counting_allocator!();

fn primary_paste_mods() -> ModifiersState {
    if cfg!(target_os = "macos") {
        ModifiersState::SUPER
    } else {
        ModifiersState::CONTROL
    }
}

type PasteRecord = (Option<String>, Option<String>, usize, bool);

#[test]
fn desktop_session_focused_paste_single_snapshot_and_unfocused_fallback() {
    register_core_tables();
    let child_slot: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let pasted: Rc<RefCell<Vec<PasteRecord>>> = Rc::new(RefCell::new(Vec::new()));
    let prevent_next = Rc::new(Cell::new(true));

    let p_c = Rc::clone(&pasted);
    let prev_c = Rc::clone(&prevent_next);
    let c_slot = Rc::clone(&child_slot);
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let c_ref = use_node_ref();
        *c_slot.borrow_mut() = Some(c_ref);
        let p_root = Rc::clone(&p_c);
        let p_child = Rc::clone(&p_c);
        let prev = Rc::clone(&prev_c);
        Node::new()
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .bg(ColorRgba::WHITE)
            .on_paste(move |cx| {
                if let Some(payload) = cx.paste_payload() {
                    let img_bytes: usize = payload.images().map(|f| f.bytes.len()).sum();
                    p_root.borrow_mut().push((
                        payload.text().map(str::to_owned),
                        payload.html_sanitized().map(|s| s.into_owned()),
                        img_bytes,
                        false,
                    ));
                }
            })
            .children(
                Node::new()
                    .node_ref(c_ref)
                    .width(Length::points(200.0))
                    .height(Length::points(48.0))
                    .with(table_fn(|tx, id| {
                        tx.edit::<Interaction>(id).focusable(true);
                    }))
                    .on_paste(move |cx| {
                        if let Some(payload) = cx.paste_payload() {
                            let img_bytes: usize = payload.images().map(|f| f.bytes.len()).sum();
                            p_child.borrow_mut().push((
                                payload.text().map(str::to_owned),
                                payload.html_sanitized().map(|s| s.into_owned()),
                                img_bytes,
                                true,
                            ));
                        }
                        if prev.get() {
                            cx.prevent_default();
                        }
                        cx.stop_propagation();
                    }),
            )
    });

    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 },
        ColorRgba::WHITE,
        false,
    );
    let png = [0x89u8, b'P', b'N', b'G', 1, 2, 3];
    let mut clip = InMemoryTextExchange::new();
    clip.set_paste_snapshot(PasteClipboardSnapshot {
        text: Some("clipboard-hello".to_owned()),
        html: Some("<p><b>hi</b><script>xss()</script></p>".to_owned()),
        files: vec![PasteClipboardFile {
            name: "clip.png".to_owned(),
            mime: "image/png".to_owned(),
            bytes: png.to_vec(),
        }],
        truncated: false,
    });
    session.set_text_exchange(Box::new(clip));
    session.render_and_rasterize().expect("initial render");

    let child_id = session
        .app()
        .app()
        .surface()
        .run_in_runtime(|| child_slot.borrow().expect("child ref").get().expect("mounted"));

    // 1. Unfocused fallback targets root container.
    assert!(session.focused_node().is_none());
    let handled_root = session
        .handle_keyboard_input(&Key::Character("v".into()), None, primary_paste_mods())
        .expect("unfocused paste shortcut");
    assert!(handled_root, "unfocused Cmd/Ctrl+V must fall back to root on_paste");

    // 2. Explicitly focus child -> paste targets focused child with full rich + binary snapshot.
    session.focus_node(Some(child_id)).expect("focus child");
    assert_eq!(session.focused_node(), Some(child_id));
    let handled_child = session
        .handle_keyboard_input(&Key::Character("v".into()), None, primary_paste_mods())
        .expect("focused paste shortcut");
    assert!(handled_child, "focused Cmd/Ctrl+V must trigger focused child on_paste");

    // 3. Direct programmatic `dispatch_paste` delivers binary files to focused child.
    let files = [PasteFileInput { name: "img.png", mime: "image/png", bytes: &png }];
    assert!(
        session
            .dispatch_paste(Some("rich"), Some("<b>bold</b><script>x</script>"), &files)
            .expect("direct paste")
    );

    let rows = pasted.borrow();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[0],
        (Some("clipboard-hello".to_owned()), Some("<p><b>hi</b></p>".to_owned()), png.len(), false)
    );
    assert_eq!(
        rows[1],
        (Some("clipboard-hello".to_owned()), Some("<p><b>hi</b></p>".to_owned()), png.len(), true)
    );
    assert_eq!(
        rows[2],
        (Some("rich".to_owned()), Some("<b>bold</b>".to_owned()), png.len(), true)
    );
}

#[test]
fn desktop_session_scroll_drives_on_visible_enter_and_exit() {
    register_core_tables();
    let transitions: Rc<RefCell<Vec<bool>>> = Rc::new(RefCell::new(Vec::new()));
    let t_c = Rc::clone(&transitions);

    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let t = Rc::clone(&t_c);
        Node::new()
            .style(
                TypedStyle::col()
                    .width_px(300.0)
                    .height_px(200.0)
                    .overflow_y(Overflow::Scroll)
                    .flex_direction(FlexDirection::Column),
            )
            .with(ScrollProps::new().axes(ScrollAxes::Vertical))
            .children((
                Node::new().style(TypedStyle::row().width_px(300.0).height_px(260.0).flex_shrink(0.0)),
                Node::new()
                    .style(TypedStyle::row().width_px(300.0).height_px(100.0).flex_shrink(0.0))
                    .on_visible_with(VisibilityOptions::new().threshold(0.5), move |cx| {
                        if let Some(vis) = cx.is_visible() {
                            t.borrow_mut().push(vis);
                        }
                    }),
            ))
    });

    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 },
        ColorRgba::WHITE,
        false,
    );
    session.render_and_rasterize().expect("initial render");
    assert_eq!(*transitions.borrow(), vec![false], "initial off-screen report");

    // Scroll down 140px -> card spans y=[120, 220] -> 80% visible (>= 0.5) -> enters!
    session.handle_scroll_logical(150.0, 100.0, 0.0, 140.0).expect("scroll down");
    assert_eq!(*transitions.borrow(), vec![false, true]);

    // Scroll back up 140px -> card exits viewport!
    session.handle_scroll_logical(150.0, 100.0, 0.0, -140.0).expect("scroll up");
    assert_eq!(*transitions.borrow(), vec![false, true, false]);
}

#[test]
fn desktop_session_unfocused_paste_respects_disabled_multiple_roots_and_modal_ownership() {
    register_core_tables();
    let seen: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    let s1 = Rc::clone(&seen);
    let s2 = Rc::clone(&seen);
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let a = Rc::clone(&s1);
        let b = Rc::clone(&s2);
        (
            Node::new()
                .width(Length::points(100.0))
                .height(Length::points(50.0))
                .with(table_fn(|tx, id| {
                    tx.edit::<Interaction>(id).disabled(true);
                }))
                .on_paste(move |_| a.borrow_mut().push("disabled-root")),
            Node::new()
                .width(Length::points(100.0))
                .height(Length::points(50.0))
                .on_paste(move |_| b.borrow_mut().push("enabled-root")),
        )
    });
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 },
        ColorRgba::WHITE,
        false,
    );
    session.render_and_rasterize().expect("render");
    assert!(session.dispatch_paste(Some("hello"), None, &[]).expect("paste"));
    assert_eq!(*seen.borrow(), vec!["enabled-root"], "must skip disabled root and hit enabled sibling");

    // Open modal blocks unfocused paste from leaking to background root and routes to modal.
    let modal_seen: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    let ms_bg = Rc::clone(&modal_seen);
    let ms_modal = Rc::clone(&modal_seen);
    let app_modal = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let bg = Rc::clone(&ms_bg);
        let md = Rc::clone(&ms_modal);
        Node::new()
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .on_paste(move |_| bg.borrow_mut().push("bg"))
            .children(
                Node::new()
                    .width(Length::points(150.0))
                    .height(Length::points(100.0))
                    .with(table_fn(|tx, id| {
                        tx.edit::<Overlay>(id)
                            .layer(OverlayLayer::Modal)
                            .options(OverlayFlags::OPEN);
                    }))
                    .on_paste(move |_| md.borrow_mut().push("modal")),
            )
    });
    let mut sess_m = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app_modal),
        SurfaceId::ROOT,
        Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 },
        ColorRgba::WHITE,
        false,
    );
    sess_m.render_and_rasterize().expect("render modal");
    assert!(sess_m.dispatch_paste(Some("in-modal"), None, &[]).expect("modal paste"));
    assert_eq!(*modal_seen.borrow(), vec!["modal"], "open modal must own unfocused paste");

    // Open modal WITHOUT on_paste (with focused child inside modal) must NOT leak paste to bg.
    let leak_seen: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    let modal_child_slot: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let ls_bg = Rc::clone(&leak_seen);
    let mcs = Rc::clone(&modal_child_slot);
    let app_no_leak = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let bg = Rc::clone(&ls_bg);
        let child_ref = use_node_ref();
        *mcs.borrow_mut() = Some(child_ref);
        Node::new()
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .on_paste(move |_| bg.borrow_mut().push("bg-leaked"))
            .children(
                Node::new()
                    .width(Length::points(150.0))
                    .height(Length::points(100.0))
                    .with(table_fn(|tx, id| {
                        tx.edit::<Overlay>(id)
                            .layer(OverlayLayer::Modal)
                            .options(OverlayFlags::OPEN);
                    }))
                    .children(
                        Node::new()
                            .node_ref(child_ref)
                            .width(Length::points(100.0))
                            .height(Length::points(40.0))
                            .with(table_fn(|tx, id| {
                                tx.edit::<Interaction>(id).focusable(true);
                            })),
                    ),
            )
    });
    let mut sess_nl = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app_no_leak),
        SurfaceId::ROOT,
        Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 },
        ColorRgba::WHITE,
        false,
    );
    sess_nl.render_and_rasterize().expect("render modal no-leak");
    let mcid = sess_nl.app().app().surface().run_in_runtime(|| {
        modal_child_slot.borrow().expect("mc ref").get().expect("mc id")
    });
    sess_nl
        .focus_node_with_modality(Some(mcid), FocusModality::Pointer)
        .expect("focus modal child");
    assert!(!sess_nl.dispatch_paste(Some("blocked-by-modal"), None, &[]).expect("modal no-leak paste"));
    assert!(leak_seen.borrow().is_empty(), "modal boundary must block paste from leaking to background");

    // Disabled ancestor above a paste listener blocks paste: focus child while enabled first,
    // verify paste reaches child, then disable ancestor and verify paste never fires child or leaks.
    let blocked_seen: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    let dis_child_slot: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let dis_sig_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let bs_root = Rc::clone(&blocked_seen);
    let bs_child = Rc::clone(&blocked_seen);
    let dcs = Rc::clone(&dis_child_slot);
    let dss = Rc::clone(&dis_sig_slot);
    let app_dis = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let r = Rc::clone(&bs_root);
        let c = Rc::clone(&bs_child);
        let cref = use_node_ref();
        let dis_sig = Signal::new(false);
        *dcs.borrow_mut() = Some(cref);
        dss.set(Some(dis_sig));
        (
            Node::new()
                .width(Length::points(200.0))
                .height(Length::points(120.0))
                .on_paste(move |_| r.borrow_mut().push("root"))
                .children(
                    Node::new()
                        .width(Length::points(180.0))
                        .height(Length::points(80.0))
                        .when(move || dis_sig.get(), || {
                            table_fn(|tx, id| { tx.edit::<Interaction>(id).disabled(true); })
                        })
                        .children(
                            Node::new()
                                .node_ref(cref)
                                .width(Length::points(120.0))
                                .height(Length::points(40.0))
                                .with(table_fn(|tx, id| { tx.edit::<Interaction>(id).focusable(true); }))
                                .on_paste(move |cx| {
                                    c.borrow_mut().push("child");
                                    cx.stop_propagation();
                                }),
                        ),
                ),
            Node::new()
                .width(Length::points(80.0))
                .height(Length::points(40.0))
                .with(table_fn(|tx, id| { tx.edit::<Interaction>(id).focusable(true); })),
        )
    });
    let mut sess_d = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app_dis),
        SurfaceId::ROOT,
        Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 },
        ColorRgba::WHITE,
        false,
    );
    sess_d.render_and_rasterize().expect("render enabled");
    let dcid = sess_d.app().app().surface().run_in_runtime(|| {
        dis_child_slot.borrow().expect("dc ref").get().expect("dc id")
    });
    sess_d.focus_node_with_modality(Some(dcid), FocusModality::Pointer).expect("focus child");
    assert_eq!(sess_d.focused_node(), Some(dcid));
    assert!(sess_d.dispatch_paste(Some("ok"), None, &[]).expect("enabled paste"));
    assert_eq!(*blocked_seen.borrow(), vec!["child"]);

    // Disable ancestor -> focus is blocked/recovered away from disabled subtree; paste must not hit child or root.
    blocked_seen.borrow_mut().clear();
    sess_d.app().app().surface().run_in_runtime(|| dis_sig_slot.get().expect("dis sig").set(true));
    sess_d.render_and_rasterize().expect("render disabled ancestor");
    assert!(!sess_d.dispatch_paste(Some("blocked"), None, &[]).expect("disabled paste"));
    assert!(blocked_seen.borrow().is_empty(), "disabled ancestor must block paste without falling through to root");
}

struct EditableTestSystem {
    entries: Vec<(NodeId, std::sync::Arc<std::sync::Mutex<String>>)>,
}

impl EditableTestSystem {
    fn single(node: NodeId, buf: std::sync::Arc<std::sync::Mutex<String>>) -> Self {
        Self { entries: vec![(node, buf)] }
    }
    fn buf_of(&self, node: NodeId) -> Option<&std::sync::Arc<std::sync::Mutex<String>>> {
        self.entries.iter().find(|(id, _)| *id == node).map(|(_, b)| b)
    }
}

impl EditHandler for EditableTestSystem {
    fn handles_node(&self, _store: &NodeStore, node: NodeId) -> bool { self.buf_of(node).is_some() }
    fn on_focus_changed(&self, _: &NodeStore, _: Option<NodeId>, _: Option<NodeId>) {}
    fn on_commit_sync(&self, _: &NodeStore, _: NodeId) {}
    fn reset_edit_state(&self) {}
    fn node_value(&self, _: &NodeStore, _: NodeId) -> Option<String> { None }
    fn selection_bytes(&self, _: NodeId) -> Option<(usize, usize)> { None }
    fn selected_text(&self, _: &NodeStore, _: NodeId) -> Option<String> { None }
    fn is_composing(&self) -> bool { false }
    fn cancel_composition(&self, _: NodeId, _: SurfaceId, _: TimestampUs, _: &mut EventBatchBuf) -> bool { false }
    fn ime_cursor_rect(&self, _: &NodeStore, _: NodeId, _: LayoutRect, _: f32, _: &dyn TextMeasurer) -> Option<LayoutRect> { None }
    fn handle_ime(&self, _: &mut EditCtx<'_>, _: NodeId, _: EditImeEvent<'_>) -> EditOutcome { EditOutcome::default() }
    fn handle_key(
        &self, _: &mut EditCtx<'_>, node: NodeId, _: LayoutRect, input: EditKeyInput<'_>, exchange: &mut dyn TextExchange,
    ) -> EditKeyOutcome {
        let Some(buffer) = self.buf_of(node) else { return EditKeyOutcome::Ignored; };
        let is_paste = if cfg!(target_os = "macos") {
            input.flags.meta() && input.key.eq_ignore_ascii_case("v")
        } else {
            input.flags.ctrl() && input.key.eq_ignore_ascii_case("v")
        };
        if is_paste {
            let mut changed = false;
            exchange.with_text(&mut |opt| {
                if let Some(s) = opt && let Ok(mut buf) = buffer.lock() {
                    buf.push_str(s);
                    changed = true;
                }
            });
            return EditKeyOutcome::Consumed { visual_changed: changed };
        }
        if let Some(t) = input.text && !t.is_empty() && !input.flags.ctrl() && !input.flags.meta() {
            if let Ok(mut buf) = buffer.lock() {
                buf.push_str(t);
            }
            return EditKeyOutcome::Consumed { visual_changed: true };
        }
        EditKeyOutcome::Ignored
    }
    fn handle_pointer_down(&self, _: &mut EditCtx<'_>, _: NodeId, _: f32, _: f32, _: LayoutRect, _: u32) -> bool { false }
    fn handle_pointer_move(&self, _: &mut EditCtx<'_>, _: Option<NodeId>, _: f32, _: f32, _: Option<LayoutRect>) -> Option<NodeId> { None }
    fn clear_pointer_drag(&self) {}
    fn is_dragging_selection(&self) -> bool { false }
    fn handle_a11y_edit(&self, _: &mut EditCtx<'_>, _: NodeId, _: A11yEditOp<'_>) -> Option<EditOutcome> { None }
}

impl CompositorTableSystem for EditableTestSystem {
    fn slot(&self) -> TableSlot { Interaction::slot() }
    fn edit_handler(&self) -> Option<&dyn EditHandler> { Some(self) }
}

impl SkiaTableSystem for EditableTestSystem {
    fn paint(&self, _: &NodeStore, _: NodeId, _: &PluginCanvas<'_>) -> bool { false }
}

#[test]
fn desktop_session_typing_and_paste_zero_steady_state_alloc_and_single_snapshot_on_image_only() {
    register_core_tables();
    // Outside macOS the scan for further fonts runs in the background and empties the text caches at its end.
    CosmicTextEngine::shared().ensure_full_system_fonts_loaded();
    let (_probe, pos) = count_allocs(|| vec![0u8; 64]);
    assert!(pos > 0, "positive control must record allocations");

    let edit_slot: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let seen_paste = Rc::new(Cell::new(0usize));
    let es = Rc::clone(&edit_slot);
    let sp = Rc::clone(&seen_paste);
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let eref = use_node_ref();
        *es.borrow_mut() = Some(eref);
        let sp = Rc::clone(&sp);
        Node::new()
            .node_ref(eref)
            .width(Length::points(300.0))
            .height(Length::points(48.0))
            .with(table_fn(|tx, id| { tx.edit::<Interaction>(id).focusable(true); }))
            .on_paste(move |cx| {
                if let Some(p) = cx.paste_payload() {
                    sp.set(sp.get() + p.text().map_or(0, str::len));
                }
            })
    });
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 },
        ColorRgba::WHITE,
        false,
    );
    session.render_and_rasterize().expect("initial render");
    let edit_id = session.app().app().surface().run_in_runtime(|| {
        edit_slot.borrow().expect("edit ref").get().expect("edit id")
    });
    let text_buf = std::sync::Arc::new(std::sync::Mutex::new(String::with_capacity(256)));
    session.backend_mut().register_table_system(EditableTestSystem::single(
        edit_id,
        std::sync::Arc::clone(&text_buf),
    ));
    let mut clip = InMemoryTextExchange::new();
    clip.set_text("abcd");
    session.set_text_exchange(Box::new(clip));
    session
        .focus_node_with_modality(Some(edit_id), FocusModality::Pointer)
        .expect("focus editable");

    // Warm typing and paste scratch buffers once.
    let _ = session
        .handle_keyboard_input(&Key::Character("w".into()), Some("w"), ModifiersState::empty())
        .expect("warm type");
    let _ = session
        .handle_keyboard_input(&Key::Character("v".into()), Some("v"), primary_paste_mods())
        .expect("warm paste");
    assert_eq!(text_buf.lock().expect("buf").as_str(), "wabcd");

    let ((), key_allocs) = trace_allocs(|| {
        for _ in 0..8 {
            let _ = session.handle_keyboard_input(
                &Key::Character("x".into()), Some("x"), ModifiersState::empty(),
            );
        }
    });
    assert!(
        key_allocs.is_empty(),
        "typing into a focused editable node must not allocate: {} times, first\n{}",
        key_allocs.len(),
        key_allocs[0]
    );

    let ((), paste_allocs) = count_allocs(|| {
        for _ in 0..4 {
            let _ = session.handle_keyboard_input(
                &Key::Character("v".into()), Some("v"), primary_paste_mods(),
            );
        }
    });
    assert_eq!(paste_allocs, 0, "steady-state Cmd/Ctrl+V paste into editable node must not allocate");
    assert_eq!(
        text_buf.lock().expect("buf").as_str(),
        "wabcdxxxxxxxxabcdabcdabcdabcd",
        "typing and paste must both mutate the focused editable node buffer"
    );
    assert_eq!(seen_paste.get(), 20);

    // Image-only snapshot (`text: None`) must NOT re-read live `get_text()` during default edit.
    struct CountingImageOnlyExchange { get_text_calls: std::sync::Arc<std::sync::atomic::AtomicUsize> }
    impl TextExchange for CountingImageOnlyExchange {
        fn get_text(&mut self) -> Option<String> {
            self.get_text_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some("STALE_LIVE_TEXT".to_owned())
        }
        fn set_text(&mut self, _: &str) -> bool { true }
        fn get_paste_snapshot(&mut self) -> PasteClipboardSnapshot {
            PasteClipboardSnapshot {
                text: None,
                html: None,
                files: vec![PasteClipboardFile { name: "img.png".into(), mime: "image/png".into(), bytes: vec![1, 2, 3] }],
                truncated: false,
            }
        }
    }
    let live_reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    session.set_text_exchange(Box::new(CountingImageOnlyExchange { get_text_calls: std::sync::Arc::clone(&live_reads) }));
    let before = text_buf.lock().expect("buf").clone();
    let _ = session
        .handle_keyboard_input(&Key::Character("v".into()), Some("v"), primary_paste_mods())
        .expect("image-only paste");
    assert_eq!(live_reads.load(std::sync::atomic::Ordering::SeqCst), 0, "image-only snapshot must never fall back to live get_text()");
    assert_eq!(text_buf.lock().expect("buf").as_str(), before.as_str());

    // Focus move inside `on_paste` (field A -> field B) without `prevent_default()` must NOT
    // apply A's default paste insertion into field B!
    let a_slot: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let b_slot: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let as_c = Rc::clone(&a_slot);
    let bs_c = Rc::clone(&b_slot);
    let app_move = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let a_ref = use_node_ref();
        let b_ref = use_node_ref();
        let move_to_b = Signal::new(false);
        *as_c.borrow_mut() = Some(a_ref);
        *bs_c.borrow_mut() = Some(b_ref);
        (
            Node::new()
                .node_ref(a_ref)
                .width(Length::points(120.0))
                .height(Length::points(40.0))
                .with(table_fn(|tx, id| { tx.edit::<Interaction>(id).focusable(true); }))
                .on_paste(move |_| { move_to_b.set(true); }),
            Node::new()
                .node_ref(b_ref)
                .width(Length::points(120.0))
                .height(Length::points(40.0))
                .with(table_fn(|tx, id| { tx.edit::<Interaction>(id).focusable(true); }))
                .when(move || move_to_b.get(), || {
                    table_fn(|tx, id| { tx.edit::<Interaction>(id).focus_request(FocusRequestToken::A); })
                }),
        )
    });
    let mut sess_mv = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app_move),
        SurfaceId::ROOT,
        Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 },
        ColorRgba::WHITE,
        false,
    );
    sess_mv.render_and_rasterize().expect("render move");
    let (id_a, id_b) = sess_mv.app().app().surface().run_in_runtime(|| {
        (a_slot.borrow().expect("a").get().expect("a"), b_slot.borrow().expect("b").get().expect("b"))
    });
    let buf_a = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let buf_b = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    sess_mv.backend_mut().register_table_system(EditableTestSystem {
        entries: vec![(id_a, std::sync::Arc::clone(&buf_a)), (id_b, std::sync::Arc::clone(&buf_b))],
    });
    let mut clip_mv = InMemoryTextExchange::new();
    clip_mv.set_text("FROM_A");
    sess_mv.set_text_exchange(Box::new(clip_mv));
    sess_mv.focus_node_with_modality(Some(id_a), FocusModality::Pointer).expect("focus A");
    let _ = sess_mv
        .handle_keyboard_input(&Key::Character("v".into()), Some("v"), primary_paste_mods())
        .expect("paste A");
    assert_eq!(sess_mv.focused_node(), Some(id_b), "on_paste moved focus from A to B");
    assert!(buf_b.lock().expect("b").is_empty(), "field B must NOT receive field A's pasted text");
    assert!(buf_a.lock().expect("a").is_empty(), "field A lost focus during on_paste and must not mutate");
}
