use std::sync::{Arc, Mutex};
use std::time::Duration;

use nativeview_abi::{
    ColorRgba, ColorScheme, EventBatchBuf, FrameId, InteractionEvent, LocalAsyncTable, NodeId,
    NvModStatus, OwnedBufGuard, SurfaceId, SurfaceToken,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_tui::terminal::input::{KeyMods, KeyPhase, MouseKind, ProbeReply, TerminalInput};
use nativeview_backend_tui::{
    A11yEditOp, CompositorTableSystem, EditCtx, EditHandler, EditImeEvent, EditKeyInput,
    EditKeyOutcome, EditOutcome, RetainedEditHost, TuiBackend, TuiPainter, TuiTableSystem,
};
use nativeview_clipboard::osc52::{extract_query_target, target_matches};
use nativeview_clipboard::{
    ClipboardService, DirectClipboardClient, Osc52Clipboard, Osc52Passthrough,
    Osc52Target, Osc52Transport,
};
use nativeview_engine::{LayoutRect, TextExchange};
use nativeview_layout::TextMeasurer;
use nativeview_store::{NodeStore, NvTable, TableSlot};
use nativeview_system_env::{
    decode_system_env_theme_changed, DirectSystemEnvClient, ThemeSnapshot,
    EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nativeview_tables::tables::Interaction;
use nativeview_tables::FocusModality;
use nativeview_reactive::{spawn, Signal};
use nativeview_ui::{Button, Input};
use nativeview_view::{view, Node, ReactiveSurface, Text, View};
use nv_runtime::direct::{DirectEventHub, DirectSurfaceBinding};
use nv_runtime::WakeBridge;

use crate::clipboard::Osc52TextExchange;
use crate::dispatch::{handle_terminal_input, InputOutcome};
use crate::host::{register_global_system_env, AppHost, TuiSystemEnv};
use crate::{TuiAppOptions, TuiAppSource, TuiSystems};

/// Serializes tests in this binary that register/emit on process-global `DirectHostRegistry` /
/// `DirectEventHub` so parallel `cargo test` runs never cross-contaminate retained events.
pub(crate) static GLOBAL_DIRECT_TEST_LOCK: Mutex<()> = Mutex::new(());

/// What the tests draw with: text fields, and nothing that loads in the background.
pub(crate) const SYSTEMS: TuiSystems = TuiSystems {
    register: |backend| {
        nativeview_text_input_tui::register_on(backend);
    },
    set_wake: |_| {},
};

/// A button, a text field and a line of text.
fn controls_view() -> impl View {
    let presses = Signal::new(0_u32);
    view! {
        Node {
            Button(label: "Press", on_press: move |()| presses.set(presses.get() + 1))
            Input(placeholder: "Text")
            Text(move || format!("Presses: {}", presses.get()))
        }
    }
}

pub(crate) fn controls(scheme: ColorScheme) -> AppHost {
    let source = TuiAppSource::from_view(controls_view);
    AppHost::open(source, SYSTEMS, 80, 24, scheme, None, &[]).unwrap()
}

struct DispatchHarness {
    host: AppHost,
    sys_env: TuiSystemEnv,
    osc52: Arc<Osc52Clipboard<MockOsc52Transport>>,
    clipboard: Osc52TextExchange<MockOsc52Transport>,
    batch: EventBatchBuf,
    close_buf: EventBatchBuf,
    raw_batch: EventBatchBuf,
    saved_focus: Option<NodeId>,
    mode_2031_active: bool,
}

impl DispatchHarness {
    fn from_host(host: AppHost, scheme: ColorScheme) -> Self {
        let osc52 = Arc::new(Osc52Clipboard::with_config(
            MockOsc52Transport::new(None),
            Osc52Target::Clipboard,
            Osc52Passthrough::None,
            1024,
            Duration::from_millis(10),
        ));
        Self {
            host,
            sys_env: TuiSystemEnv::new(scheme),
            clipboard: Osc52TextExchange::new(Arc::clone(&osc52)),
            osc52,
            batch: EventBatchBuf::new(),
            close_buf: EventBatchBuf::new(),
            raw_batch: EventBatchBuf::new(),
            saved_focus: None,
            mode_2031_active: false,
        }
    }

    fn controls(scheme: ColorScheme) -> Self {
        Self::from_host(controls(scheme), scheme)
    }

    fn send(
        &mut self,
        ev: TerminalInput,
        now_us: u64,
        pinned: Option<ColorScheme>,
    ) -> InputOutcome {
        handle_terminal_input(
            &mut self.host,
            ev,
            now_us,
            &mut self.batch,
            &mut self.close_buf,
            &mut self.raw_batch,
            &mut self.clipboard,
            &self.sys_env,
            pinned,
            &mut self.mode_2031_active,
            &mut self.saved_focus,
        )
    }

    fn send_key(
        &mut self,
        key: &str,
        code: &str,
        mods: KeyMods,
        phase: KeyPhase,
        now_us: u64,
    ) -> InputOutcome {
        self.send(
            TerminalInput::Key {
                key: key.into(),
                code: code.into(),
                mods,
                phase,
            },
            now_us,
            None,
        )
    }
}

struct MockOsc52Transport {
    written: Mutex<Vec<Vec<u8>>>,
    next_reply: Mutex<Option<String>>,
}

impl MockOsc52Transport {
    fn new(reply: Option<&str>) -> Self {
        Self {
            written: Mutex::new(Vec::new()),
            next_reply: Mutex::new(reply.map(str::to_owned)),
        }
    }
}

impl Osc52Transport for MockOsc52Transport {
    fn write_sequence(&self, seq: &[u8]) -> Result<(), NvModStatus> {
        self.written.lock().unwrap().push(seq.to_vec());
        Ok(())
    }

    fn query_sequence(
        &self,
        query: &[u8],
        _timeout: Duration,
    ) -> Result<Option<String>, NvModStatus> {
        self.written.lock().unwrap().push(query.to_vec());
        Ok(self.next_reply.lock().unwrap().take())
    }
}

#[test]
fn direct_clipboard_and_system_env_clients_deliver_osc52_and_retained_theme_events() {
    let _global_lock = GLOBAL_DIRECT_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    // 1. DirectClipboardClient routed through Osc52Clipboard + global Direct-FFI ops.
    let osc52 = Arc::new(Osc52Clipboard::with_config(
        MockOsc52Transport::new(Some("ZnJvbSBkaXJlY3Q=")),
        Osc52Target::Clipboard,
        Osc52Passthrough::None,
        1024,
        Duration::from_millis(10),
    ));
    let clip_service = ClipboardService::new(Arc::clone(&osc52));
    let clip_ops = clip_service.host_ops();
    assert_eq!(clip_ops.register_global(), NvModStatus::Ok);

    // 2. DirectSystemEnvClient + EVENT_THEME_CHANGED routed through TuiSystemEnv + global ops.
    let sys_env = Arc::new(TuiSystemEnv::new(ColorScheme::Dark));
    let _sys_env_guard = register_global_system_env(&sys_env);

    let wake = Arc::new(WakeBridge::new());
    let (binding, _) = DirectSurfaceBinding::new(SurfaceToken::new(SurfaceId::ROOT, 1), wake);
    let env = binding.env();

    // SAFETY: `binding` and registered global host ops outlive `clip_client`.
    let clip_client = unsafe {
        DirectClipboardClient::from_env(env, Arc::new(LocalAsyncTable::new()))
            .expect("global DirectClipboardClient must resolve")
    };
    // SAFETY: `binding` and registered global host ops outlive `env_client`.
    let env_client = unsafe {
        DirectSystemEnvClient::from_env(env, Arc::new(LocalAsyncTable::new()))
            .expect("global DirectSystemEnvClient must resolve")
    };

    // Exercise DirectClipboardClient write -> read (terminal reply) -> timeout fallback.
    clip_client.write_text("hello direct").expect("direct write_text");
    assert_eq!(
        clip_client.read_text().expect("direct read_text").as_deref(),
        Some("from direct")
    );
    assert_eq!(
        clip_client
            .read_text()
            .expect("direct fallback read_text")
            .as_deref(),
        Some("from direct")
    );

    // Observe EVENT_THEME_CHANGED on DirectEventHub::global() (receives retained Dark replay,
    // then live Light update, and NO duplicate on redundant Light).
    let seen = Arc::new(Mutex::new(Vec::<Option<ColorScheme>>::new()));
    let seen_cb = Arc::clone(&seen);
    let obs_id = DirectEventHub::global().add_observer_and_replay_retained(Arc::new(
        move |_target, service_id, event_id, _flags, payload| {
            let guard = OwnedBufGuard::new(payload);
            if service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID
                && event_id == EVENT_THEME_CHANGED
                && let Ok(ev) = decode_system_env_theme_changed(guard.as_slice())
            {
                let snap = ThemeSnapshot::from(ev.snapshot);
                seen_cb.lock().unwrap().push(snap.color_scheme);
            }
        },
    ));

    let raw_dark = env_client.get_theme().expect("direct get_theme dark");
    assert_eq!(ThemeSnapshot::from(raw_dark).color_scheme, Some(ColorScheme::Dark));

    let (_, changed_to_light) = sys_env.update_color_scheme(ColorScheme::Light);
    assert!(changed_to_light);
    let raw_light = env_client.get_theme().expect("direct get_theme light");
    assert_eq!(ThemeSnapshot::from(raw_light).color_scheme, Some(ColorScheme::Light));

    let (_, changed_again) = sys_env.update_color_scheme(ColorScheme::Light);
    assert!(!changed_again, "redundant identical ColorScheme must not report changed");

    DirectEventHub::global().remove_observer(obs_id);
    clip_ops.unregister_global();

    let events = seen.lock().unwrap().clone();
    assert_eq!(
        events,
        vec![Some(ColorScheme::Dark), Some(ColorScheme::Light)],
        "expected retained Dark replay + single Light transition (no duplicate on redundant update)"
    );
}

#[test]
fn ctrl_shift_c_avoids_quit_and_late_osc11_does_not_clobber_mode_2031() {
    let _global_lock = GLOBAL_DIRECT_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    // Query target extraction + matching covers raw, tmux, screen, clipboard, and primary.
    assert_eq!(extract_query_target(b"\x1b]52;c;?\x1b\\"), "c");
    assert_eq!(extract_query_target(b"\x1b]52;p;?\x07"), "p");
    assert_eq!(
        extract_query_target(b"\x1bPtmux;\x1b\x1b]52;c;?\x1b\x1b\\\x1b\\"),
        "c"
    );
    assert_eq!(
        extract_query_target(b"\x1bP\x1b]52;p;?\x07\x1b\\"),
        "p"
    );
    assert!(target_matches("c", "c"));
    assert!(target_matches("pc", "c"));
    assert!(target_matches("", "c"));
    assert!(!target_matches("p", "c"));

    let mut h = DispatchHarness::controls(ColorScheme::Dark);

    // 1. Ctrl+Shift+C must NOT quit the shell.
    let out_shift_c = h.send_key("C", "KeyC", KeyMods::CTRL.union(KeyMods::SHIFT), KeyPhase::Press, 100);
    assert!(!out_shift_c.quit, "Ctrl+Shift+C must not quit");

    // 2. Plain Ctrl+C outside editable input quits cleanly.
    let out_ctrl_c = h.send_key("c", "KeyC", KeyMods::CTRL, KeyPhase::Press, 200);
    assert!(out_ctrl_c.quit, "plain Ctrl+C outside text input must quit");
    assert!(!out_ctrl_c.suspend);

    // 2b. Ctrl+Shift+Z must NOT suspend; plain Ctrl+Z outside text input suspends on Unix.
    let out_shift_z = h.send_key("Z", "KeyZ", KeyMods::CTRL.union(KeyMods::SHIFT), KeyPhase::Press, 210);
    assert!(!out_shift_z.suspend, "Ctrl+Shift+Z must not suspend");
    assert!(!out_shift_z.quit);

    let out_ctrl_z = h.send_key("z", "KeyZ", KeyMods::CTRL, KeyPhase::Press, 220);
    assert_eq!(
        out_ctrl_z.suspend,
        cfg!(unix),
        "plain Ctrl+Z outside text input must request suspend on Unix"
    );
    assert!(!out_ctrl_z.quit);

    // 2c. KeyPhase::Repeat on Ctrl+Z must NEVER request suspend.
    let out_ctrl_z_rep = h.send_key("z", "KeyZ", KeyMods::CTRL, KeyPhase::Repeat, 230);
    assert!(!out_ctrl_z_rep.suspend, "Ctrl+Z Repeat must not suspend");
    assert!(!out_ctrl_z_rep.quit);

    // 3. Unsolicited primary ("p") OSC 52 reply must NOT overwrite clipboard ("c") fallback.
    h.osc52.fallback().set_text(Some("keep-me".into()));
    let _ = h.send(
        TerminalInput::Osc52 {
            target: "p".into(),
            payload: "d3Jvbmc=".into(),
        },
        300,
        None,
    );
    assert_eq!(h.osc52.fallback().text().as_deref(), Some("keep-me"));

    // 4. DEC mode 2031 Light sets mode_2031_active, flips polarity + default_bg, and requests OSC 11 re-query.
    let out_light = h.send(TerminalInput::ColorScheme(ColorScheme::Light), 400, None);
    assert!(h.mode_2031_active);
    assert!(out_light.dirty && out_light.requery_osc11);
    assert!(!h.host.backend().media_env().dark_mode);
    assert_eq!(h.host.backend().grid().default_bg(), ColorRgba::WHITE);

    // 5. Late Dark OSC 11 updates default_bg WITHOUT clobbering authoritative mode-2031 Light polarity.
    let dark_bg = ColorRgba::rgb(0x0f, 0x17, 0x2a);
    let out_osc11 = h.send(
        TerminalInput::Probe(ProbeReply::OscColor {
            index: 11,
            r: dark_bg.r,
            g: dark_bg.g,
            b: dark_bg.b,
        }),
        500,
        None,
    );
    assert!(out_osc11.dirty);
    assert_eq!(h.host.backend().grid().default_bg(), dark_bg);
    assert!(!h.host.backend().media_env().dark_mode, "late OSC 11 must not clobber mode 2031");
    assert_eq!(h.sys_env.snapshot().color_scheme, Some(ColorScheme::Light));

    // 6. CSI 14t (WindowPixels) updates cell pixels until CSI 16t (CellPixels) takes precedence.
    let out_win_px = h.send(
        TerminalInput::Probe(ProbeReply::WindowPixels {
            height: 480,
            width: 800,
        }),
        600,
        None,
    );
    assert!(out_win_px.dirty);
    assert_eq!(h.host.backend().presenter().cell_pixels(), (10, 20));

    let out_cell_px = h.send(
        TerminalInput::Probe(ProbeReply::CellPixels {
            height: 22,
            width: 11,
        }),
        700,
        None,
    );
    assert!(out_cell_px.dirty);
    assert_eq!(h.host.backend().presenter().cell_pixels(), (11, 22));

    // Redundant CSI 16t and subsequent CSI 14t must both return dirty == false.
    let out_cell_dup = h.send(
        TerminalInput::Probe(ProbeReply::CellPixels {
            height: 22,
            width: 11,
        }),
        800,
        None,
    );
    assert!(!out_cell_dup.dirty);

    let out_win_after = h.send(
        TerminalInput::Probe(ProbeReply::WindowPixels {
            height: 384,
            width: 640,
        }),
        900,
        None,
    );
    assert!(!out_win_after.dirty);
    assert_eq!(h.host.backend().presenter().cell_pixels(), (11, 22));
}

#[test]
fn pinned_theme_ignores_mode_2031_and_osc11_overrides() {
    let mut h = DispatchHarness::controls(ColorScheme::Light);
    let initial_bg = h.host.backend().grid().default_bg();

    let out_2031 = h.send(
        TerminalInput::ColorScheme(ColorScheme::Dark),
        100,
        Some(ColorScheme::Light),
    );
    assert!(!out_2031.dirty && !out_2031.requery_osc11);
    assert!(!h.host.backend().media_env().dark_mode, "pinned Light must ignore Mode 2031 Dark");
    assert_eq!(h.sys_env.snapshot().color_scheme, Some(ColorScheme::Light));
    assert_eq!(h.host.backend().grid().default_bg(), initial_bg);

    let out_osc11 = h.send(
        TerminalInput::Probe(ProbeReply::OscColor {
            index: 11,
            r: 0x0f,
            g: 0x17,
            b: 0x2a,
        }),
        200,
        Some(ColorScheme::Light),
    );
    assert!(!out_osc11.dirty);
    assert!(!h.host.backend().media_env().dark_mode, "pinned Light must ignore Dark OSC 11");
    assert_eq!(h.sys_env.snapshot().color_scheme, Some(ColorScheme::Light));
    assert_eq!(h.host.backend().grid().default_bg(), initial_bg);
}

#[test]
fn ctrl_z_respects_prevent_default_editable_input_ignored_and_repeat() {
    use std::cell::Cell;
    use std::rc::Rc;

    // 1. Global on_key_down calling prevent_default() intercepts Ctrl+Z outside editable inputs.
    let seen_ctrl_z = Rc::new(Cell::new(0u32));
    let seen_cb = Rc::clone(&seen_ctrl_z);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cb = Rc::clone(&seen_cb);
        Node::new()
            .global_key_target(true)
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if cx.event().key().eq_ignore_ascii_case("z") {
                    cb.set(cb.get() + 1);
                    cx.prevent_default();
                }
            })
    });
    surface.reconcile(FrameId(1));
    let mut backend = TuiBackend::new(80, 24);
    backend.set_auto_paint(false);
    let mut h_global = DispatchHarness::from_host(
        AppHost::in_process(ReactiveRuntimeApp::new(surface), backend, None),
        ColorScheme::Dark,
    );
    let out_prevented = h_global.send_key("z", "KeyZ", KeyMods::CTRL, KeyPhase::Press, 100);
    assert_eq!(seen_ctrl_z.get(), 1, "app on_key_down must see Ctrl+Z before suspend");
    assert!(!out_prevented.suspend, "prevent_default() must suppress Ctrl+Z suspend");

    // 2. Real editable `TextInput` in the controls: Repeat never suspends; unprevented ForwardKeydown falls back.
    let mut h_controls = DispatchHarness::controls(ColorScheme::Dark);
    h_controls.host.commit_frame(FrameId(1)).expect("commit controls");
    let editable_id = {
        let (store, backend) = h_controls.host.store_and_backend();
        let id = store
            .live_nodes()
            .find(|&id| backend.is_editable_node(store, id))
            .expect("the controls must contain an editable node");
        backend.set_focus(store, Some(id), FocusModality::Keyboard);
        id
    };
    assert_eq!(h_controls.host.backend().focused_node(), Some(editable_id));

    let out_edit_repeat = h_controls.send_key("z", "KeyZ", KeyMods::CTRL, KeyPhase::Repeat, 200);
    assert!(!out_edit_repeat.suspend, "Ctrl+Z Repeat inside editable input must not suspend");
    let out_edit_press = h_controls.send_key("z", "KeyZ", KeyMods::CTRL, KeyPhase::Press, 210);
    assert_eq!(
        out_edit_press.suspend,
        cfg!(unix),
        "unconsumed ForwardKeydown Ctrl+Z inside editable input falls back to suspend on Unix"
    );

    // 3. Editable control returning `EditKeyOutcome::Ignored` must NOT suspend on Ctrl+Z
    //    (while Ctrl+C still quits cleanly).
    struct IgnoredEditSystem(NodeId, TableSlot);
    impl CompositorTableSystem for IgnoredEditSystem {
        fn slot(&self) -> TableSlot {
            self.1
        }
        fn edit_handler(&self) -> Option<&dyn EditHandler> {
            Some(self)
        }
    }
    impl TuiTableSystem for IgnoredEditSystem {
        fn paint(&self, _store: &NodeStore, _node: NodeId, _painter: &mut TuiPainter<'_>) -> bool {
            false
        }
    }
    impl EditHandler for IgnoredEditSystem {
        fn handles_node(&self, _store: &NodeStore, node: NodeId) -> bool {
            node == self.0
        }
        fn on_focus_changed(&self, _: &NodeStore, _: Option<NodeId>, _: Option<NodeId>) {}
        fn on_commit_sync(&self, _: &NodeStore, _: NodeId) {}
        fn reset_edit_state(&self) {}
        fn node_value(&self, _: &NodeStore, _: NodeId) -> Option<String> { None }
        fn selection_bytes(&self, _: NodeId) -> Option<(usize, usize)> { None }
        fn selected_text(&self, _: &NodeStore, _: NodeId) -> Option<String> { None }
        fn is_composing(&self) -> bool { false }
        fn cancel_composition(&self, _: NodeId, _: SurfaceId, _: nativeview_abi::TimestampUs, _: &mut EventBatchBuf) -> bool { false }
        fn ime_cursor_rect(&self, _: &NodeStore, _: NodeId, _: LayoutRect, _: f32, _: &dyn TextMeasurer) -> Option<LayoutRect> { None }
        fn handle_ime(&self, _: &mut EditCtx<'_>, _: NodeId, _: EditImeEvent<'_>) -> EditOutcome { EditOutcome::default() }
        fn handle_key(&self, _: &mut EditCtx<'_>, _: NodeId, _: LayoutRect, _: EditKeyInput<'_>, _: &mut dyn TextExchange) -> EditKeyOutcome {
            EditKeyOutcome::Ignored
        }
        fn handle_pointer_down(&self, _: &mut EditCtx<'_>, _: NodeId, _: f32, _: f32, _: LayoutRect, _: u32) -> bool { false }
        fn handle_pointer_move(&self, _: &mut EditCtx<'_>, _: Option<NodeId>, _: f32, _: f32, _: Option<LayoutRect>) -> Option<NodeId> { None }
        fn clear_pointer_drag(&self) {}
        fn is_dragging_selection(&self) -> bool { false }
        fn handle_a11y_edit(&self, _: &mut EditCtx<'_>, _: NodeId, _: A11yEditOp<'_>) -> Option<EditOutcome> { None }
    }

    let mut edit_surface = ReactiveSurface::new(SurfaceId::ROOT, Input::new);
    edit_surface.reconcile(FrameId(1));
    let focus_id = edit_surface
        .store()
        .live_nodes()
        .find(|&id| edit_surface.store().has::<Interaction>(id))
        .expect("TextInput surface must contain a focusable Interaction node");
    let mut edit_backend = TuiBackend::new(80, 24);
    edit_backend.set_auto_paint(false);
    edit_backend.register_table_system(IgnoredEditSystem(focus_id, Interaction::slot()));
    let _ = nativeview_engine::StoreBackend::commit(
        &mut edit_backend,
        edit_surface.store(),
        &nativeview_store::ChangeSet::default(),
    );
    edit_backend.set_focus(edit_surface.store(), Some(focus_id), FocusModality::Keyboard);
    assert_eq!(edit_backend.focused_node(), Some(focus_id));
    assert!(edit_backend.is_editable_node(edit_surface.store(), focus_id));
    let mut h_ignored = DispatchHarness::from_host(
        AppHost::in_process(ReactiveRuntimeApp::new(edit_surface), edit_backend, None),
        ColorScheme::Dark,
    );
    let out_ignored_z = h_ignored.send_key("z", "KeyZ", KeyMods::CTRL, KeyPhase::Press, 300);
    assert!(!out_ignored_z.suspend, "EditKeyOutcome::Ignored must NOT suspend on Ctrl+Z");
    assert!(!out_ignored_z.quit);
    let out_ignored_c = h_ignored.send_key("c", "KeyC", KeyMods::CTRL, KeyPhase::Press, 310);
    assert!(out_ignored_c.quit, "EditKeyOutcome::Ignored must still quit on Ctrl+C");
}

#[test]
fn double_click_on_a_control_that_is_not_editable_counts_two_clicks() {
    let mut h = DispatchHarness::controls(ColorScheme::Dark);
    h.host.commit_frame(FrameId(1)).expect("commit controls");
    let (col, row) = {
        let (store, backend) = h.host.store_and_backend();
        (0..24u16)
            .flat_map(|row| (0..80u16).map(move |col| (col, row)))
            .find(|&(col, row)| {
                backend.hit_test_cell(store, col, row).is_some_and(|id| {
                    store.has::<Interaction>(id) && !backend.is_editable_node(store, id)
                })
            })
            .expect("the controls have a control that is not editable")
    };
    for (clicks, now_us) in [(1, 100_000), (2, 200_000)] {
        for (kind, delay_us) in [(MouseKind::Down, 0), (MouseKind::Up, 10_000)] {
            let _ = h.send(TerminalInput::Mouse { col, row, button: 0, kind, mods: KeyMods::NONE }, now_us + delay_us, None);
        }
        assert_eq!(h.host.backend().scene().interaction_tracker().click_count(), clicks);
    }
}

#[test]
fn an_app_of_this_binary_gets_async_wakes_the_color_scheme_and_a_picture() {
    use nativeview_interop::traits::use_trait;

    let _global_lock = GLOBAL_DIRECT_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (tx, rx) = std::sync::mpsc::channel::<std::task::Waker>();
    let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let task_ready = Arc::clone(&ready);
    let root = move || {
        let loaded = Signal::new("waiting".to_owned());
        spawn(async move {
            std::future::poll_fn(|cx| {
                if task_ready.load(std::sync::atomic::Ordering::Acquire) {
                    return std::task::Poll::Ready(());
                }
                let _ = tx.send(cx.waker().clone());
                std::task::Poll::Pending
            })
            .await;
            loaded.set("arrived".to_owned());
        });
        Text(move || format!("{} {:?}", loaded.get(), use_trait::<ColorScheme>()))
    };
    let session = nv_runtime::RetainedSession::new(30_000);
    let mut host = AppHost::open(
        TuiAppSource::from_view(root),
        SYSTEMS,
        40,
        4,
        ColorScheme::Dark,
        Some(session.services()),
        &[],
    )
    .unwrap();
    let shown = |host: &mut AppHost, frame: u64| {
        host.commit_frame(FrameId(frame)).unwrap();
        host.ensure_painted();
        host.backend().snapshot_text()
    };
    let _ = host.drain_async_and_direct();
    assert!(shown(&mut host, 1).contains("waiting Dark"));

    // The frame started a task: it asks for a round of the loop, which polls it.
    assert!(session.services().take_pending_app_wake());
    let _ = host.drain_async_and_direct();
    let waker = rx.try_recv().expect("the round polled the task");

    // The task wakes the loop from another thread, and its result is on the next frame.
    let _ = session.services().take_pending_app_wake();
    ready.store(true, std::sync::atomic::Ordering::Release);
    std::thread::spawn(move || waker.wake()).join().unwrap();
    assert!(session.services().take_pending_app_wake());
    assert!(host.drain_async_and_direct());
    assert!(shown(&mut host, 2).contains("arrived Dark"));

    let env = TuiSystemEnv::new(ColorScheme::Dark);
    assert!(host.apply_color_scheme(ColorScheme::Light, &env));
    assert!(shown(&mut host, 3).contains("arrived Light"));

    let options = TuiAppOptions {
        color_scheme: Some(ColorScheme::Light),
        ..TuiAppOptions::default()
    };
    let source = TuiAppSource::from_view(|| Text(|| format!("{:?}", use_trait::<ColorScheme>())));
    let frame = crate::snapshot(source, &options, SYSTEMS, 10, 2).unwrap();
    assert!(frame.text.contains("Light") && frame.svg.contains("<svg"));
}
