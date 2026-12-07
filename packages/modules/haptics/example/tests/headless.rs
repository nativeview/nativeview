//! Native end-to-end verification of `HapticsShowcaseApp` driving real `ReactiveRuntimeApp` +
//! bound `DirectHostEnv` (`ViewHapticInterceptor` + `MemoryHaptics`), `HeadlessBackend`, and
//! `WebBackend` + `HapticWebSystem` decoration mirrors.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, SurfaceToken, TimestampUs,
    NV_POINTER_TYPE_TOUCH,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_engine::{AppFrame, RuntimeApp, StoreBackend, Viewport};
use nativeview_haptics::{
    box_haptics_host_ops, node_haptic_for, node_haptic_packed, pack_haptic_trigger, Haptic,
    HapticTrigger, ImpactStyle, InteractionHaptic, MemoryHaptics, PressHaptic, RecordedHaptic,
};
use nativeview_haptics_showcase::create_haptics_surface;
use nativeview_haptics_showcase::state::{HAPTICS_PRESETS, TRIGGER_OPTIONS};
use nativeview_haptics_web::HapticWebSystem;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

struct HapticsHarness {
    app: ReactiveRuntimeApp,
    _direct: Arc<WebDirectState>,
    recorder: Arc<MemoryHaptics>,
    headless: HeadlessBackend,
    web: WebBackend,
    changes_scratch: ChangeSet,
    frame: FrameId,
}

impl HapticsHarness {
    fn new() -> Self {
        let recorder = Arc::new(MemoryHaptics::new());
        let ops: Vec<Box<dyn DirectOpsEntry>> =
            vec![Box::new(box_haptics_host_ops(Arc::clone(&recorder)))];
        let direct = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), ops);

        let mut app = ReactiveRuntimeApp::new(create_haptics_surface());
        app.bind_direct_host(Some(direct.direct_env()));

        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 800.0,
                height: 600.0,
                scale_factor: 1.0,
            },
        );
        let mut web = WebBackend::new();
        web.register_table_system(HapticWebSystem::with_ios_overlay_forced(true));

        let mut harness = Self {
            app,
            _direct: direct,
            recorder,
            headless,
            web,
            changes_scratch: ChangeSet::default(),
            frame: FrameId::ZERO,
        };
        harness.commit();
        harness
    }

    fn commit(&mut self) {
        self.frame = self.frame.next();
        let has_changes = match self.app.render_frame(self.frame) {
            AppFrame::Direct { changes } => {
                self.changes_scratch.copy_from(changes);
                true
            }
            _ => false,
        };
        if has_changes {
            let store = self.app.surface().store();
            self.headless
                .commit(store, &self.changes_scratch)
                .expect("headless commit succeeded");
            self.web
                .commit(store, &self.changes_scratch)
                .expect("web mirror commit succeeded");
        }
    }

    fn store(&self) -> &NodeStore {
        self.app.surface().store()
    }

    fn node(&self, test_id: &str) -> NodeId {
        self.store()
            .find_by_test_id(test_id)
            .expect("target test_id must exist")
    }

    fn text_of(&self, test_id: &str) -> String {
        let id = self.node(test_id);
        collect_text(self.store(), id)
    }

    fn dispatch_press(&mut self, test_id: &str) {
        let node = self.node(test_id);
        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::ROOT,
            node,
            TimestampUs(self.frame.0 * 16_000),
            12.0,
            12.0,
        );
        self.app.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn dispatch_pointer_down(&mut self, test_id: &str) {
        let node = self.node(test_id);
        let mut batch = EventBatchBuf::new();
        batch.push_pointer_ex_norm(
            SurfaceId::ROOT,
            node,
            TimestampUs(self.frame.0 * 16_000),
            InteractionEvent::PointerDown,
            12.0,
            12.0,
            1,
            1,
            NV_POINTER_TYPE_TOUCH,
            true,
            EventFlags(0),
            None,
        );
        self.app.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn dispatch_context_menu(&mut self, test_id: &str) {
        let node = self.node(test_id);
        let mut batch = EventBatchBuf::new();
        batch.push_context_menu(
            SurfaceId::ROOT,
            node,
            TimestampUs(self.frame.0 * 16_000),
            12.0,
            12.0,
        );
        self.app.dispatch_events(batch.as_validated());
        self.commit();
    }
}

fn collect_text(store: &NodeStore, id: NodeId) -> String {
    let mut out = String::new();
    if let Some(tc) = store.try_row::<TextContent>(id) {
        out.push_str(tc.text());
    }
    for &child in store.children(id) {
        out.push_str(&collect_text(store, child));
    }
    out
}

#[test]
fn declarative_haptics_table_encoding_all_9_presets_triggers_and_global_mute() {
    let mut harness = HapticsHarness::new();
    let pad = harness.node("haptic-trigger-pad");
    let decl_press = harness.node("decl-press-card");
    let decl_down = harness.node("decl-down-card");
    let decl_long = harness.node("decl-long-press-card");
    let switch_node = harness.node("haptic-demo-switch");

    assert_eq!(HAPTICS_PRESETS.len(), 9);
    assert_eq!(
        node_haptic_for(harness.store(), pad, HapticTrigger::PressActivate),
        Some(PressHaptic::Impact(ImpactStyle::Medium))
    );
    assert_eq!(
        node_haptic_for(harness.store(), decl_press, HapticTrigger::PressActivate),
        Some(PressHaptic::Impact(ImpactStyle::Medium))
    );
    assert_eq!(
        node_haptic_for(harness.store(), decl_down, HapticTrigger::PressDown),
        Some(PressHaptic::Impact(ImpactStyle::Light))
    );
    assert_eq!(
        node_haptic_for(harness.store(), decl_long, HapticTrigger::LongPress),
        Some(PressHaptic::LongPress)
    );
    assert_eq!(
        node_haptic_for(harness.store(), switch_node, HapticTrigger::PressActivate),
        Some(PressHaptic::ToggleOn)
    );

    // Every preset (including Soft & Rigid) updates both pad and `view! haptic:` card.
    for preset in HAPTICS_PRESETS {
        harness.dispatch_press(preset.test_id);
        let expected_word =
            pack_haptic_trigger(0, HapticTrigger::PressActivate, Some(preset.style));
        assert_eq!(node_haptic_packed(harness.store(), pad), expected_word);
        assert_eq!(
            node_haptic_for(harness.store(), decl_press, HapticTrigger::PressActivate),
            Some(preset.style)
        );
    }

    // Switching trigger lanes updates packed word and HapticWebSystem eligibility.
    for opt in TRIGGER_OPTIONS {
        harness.dispatch_press(opt.test_id);
        let last_style = HAPTICS_PRESETS[HAPTICS_PRESETS.len() - 1].style;
        let expected_word = pack_haptic_trigger(0, opt.trigger, Some(last_style));
        assert_eq!(node_haptic_packed(harness.store(), pad), expected_word);
        assert_eq!(
            harness.web.renderer().has_plugin_decorations(pad),
            opt.trigger == HapticTrigger::PressActivate
        );
    }

    // Snap trigger labels itself as schema-reserved and does not increment Fires on press.
    assert!(harness.text_of("haptic-pad-title").contains("schema-reserved"));
    let fires_before_snap = harness.text_of("badge-fires");
    harness.dispatch_press("haptic-trigger-pad");
    assert_eq!(harness.text_of("badge-fires"), fires_before_snap);

    // Return to PressActivate, then mute ALL 5 haptic surfaces globally.
    harness.dispatch_press("trigger-press");
    assert!(harness.web.renderer().has_plugin_decorations(pad));
    assert!(harness.web.renderer().has_plugin_decorations(decl_press));
    assert!(harness.web.renderer().has_plugin_decorations(switch_node));

    harness.dispatch_press("toggle-haptics-enabled");
    for id in [pad, decl_press, decl_down, decl_long, switch_node] {
        assert_eq!(node_haptic_packed(harness.store(), id), 0);
        assert!(!harness.store().has::<Haptic>(id));
        assert!(!harness.web.renderer().has_plugin_decorations(id));
    }

    // Interacting with presets and Switch WHILE muted must keep every surface muted.
    harness.dispatch_press("preset-impact-soft");
    harness.dispatch_press("haptic-demo-switch");
    for id in [pad, decl_press, decl_down, decl_long, switch_node] {
        assert_eq!(node_haptic_packed(harness.store(), id), 0);
        assert!(!harness.web.renderer().has_plugin_decorations(id));
    }

    // Re-enabling restores all 5 surfaces cleanly (with Switch now at ToggleOff).
    harness.dispatch_press("toggle-haptics-enabled");
    assert_eq!(
        node_haptic_for(harness.store(), pad, HapticTrigger::PressActivate),
        Some(PressHaptic::Impact(ImpactStyle::Soft))
    );
    assert_eq!(
        node_haptic_for(harness.store(), decl_press, HapticTrigger::PressActivate),
        Some(PressHaptic::Impact(ImpactStyle::Soft))
    );
    assert_eq!(
        node_haptic_for(harness.store(), decl_down, HapticTrigger::PressDown),
        Some(PressHaptic::Impact(ImpactStyle::Light))
    );
    assert_eq!(
        node_haptic_for(harness.store(), decl_long, HapticTrigger::LongPress),
        Some(PressHaptic::LongPress)
    );
    assert_eq!(
        node_haptic_for(harness.store(), switch_node, HapticTrigger::PressActivate),
        Some(PressHaptic::ToggleOff)
    );
    assert!(harness.web.renderer().has_plugin_decorations(pad));
    assert!(harness.web.renderer().has_plugin_decorations(decl_press));
    assert!(harness.web.renderer().has_plugin_decorations(switch_node));
}

#[test]
fn reactive_runtime_app_interceptor_fires_haptics_tracks_fires_and_honors_global_mute() {
    let mut harness = HapticsHarness::new();
    harness.recorder.clear();

    // 1. PressActivate pad (default ImpactMedium): Press increments Fires and plays ImpactMedium.
    harness.dispatch_press("haptic-trigger-pad");
    assert_eq!(harness.text_of("badge-fires"), "Fires: 1");

    // 2. Switch pad to PressDown: Press does NOT increment Fires; PointerDown DOES.
    harness.dispatch_press("trigger-down");
    harness.recorder.clear();
    harness.dispatch_press("haptic-trigger-pad");
    assert_eq!(harness.text_of("badge-fires"), "Fires: 1");
    assert!(harness.recorder.log().is_empty());

    harness.dispatch_pointer_down("haptic-trigger-pad");
    assert_eq!(harness.text_of("badge-fires"), "Fires: 2");
    assert_eq!(
        harness.recorder.log(),
        vec![RecordedHaptic::Impact(ImpactStyle::Medium)]
    );

    // 3. Switch pad to LongPress: ContextMenu fires ImpactMedium and increments Fires.
    harness.dispatch_press("trigger-long-press");
    harness.recorder.clear();
    harness.dispatch_context_menu("haptic-trigger-pad");
    assert_eq!(harness.text_of("badge-fires"), "Fires: 3");
    assert_eq!(
        harness.recorder.log(),
        vec![RecordedHaptic::Impact(ImpactStyle::Medium)]
    );

    // 4. Declarative cards (`decl-down-card`, `decl-long-press-card`) + Switch C1 ToggleOn/ToggleOff.
    harness.recorder.clear();
    harness.dispatch_pointer_down("decl-down-card");
    harness.dispatch_context_menu("decl-long-press-card");
    harness.dispatch_press("haptic-demo-switch");
    harness.dispatch_press("haptic-demo-switch");
    assert_eq!(harness.text_of("badge-fires"), "Fires: 5");
    assert_eq!(
        harness.recorder.log(),
        vec![
            RecordedHaptic::Impact(ImpactStyle::Light),
            RecordedHaptic::Interaction(InteractionHaptic::LongPress),
            RecordedHaptic::Interaction(InteractionHaptic::ToggleOn),
            RecordedHaptic::Interaction(InteractionHaptic::ToggleOff),
        ]
    );

    // 5. Global Mute silences ALL 5 surfaces through ViewHapticInterceptor.
    harness.dispatch_press("trigger-press");
    harness.dispatch_press("toggle-haptics-enabled");
    harness.recorder.clear();

    harness.dispatch_press("haptic-trigger-pad");
    harness.dispatch_press("decl-press-card");
    harness.dispatch_pointer_down("decl-down-card");
    harness.dispatch_context_menu("decl-long-press-card");
    harness.dispatch_press("haptic-demo-switch");
    assert!(
        harness.recorder.log().is_empty(),
        "muted showcase must emit 0 haptics across pad, declarative cards, and Switch, got {:?}",
        harness.recorder.log()
    );
    assert_eq!(harness.text_of("badge-fires"), "Fires: 5");

    // 6. Re-enable resumes playback immediately.
    harness.dispatch_press("toggle-haptics-enabled");
    harness.dispatch_press("preset-impact-rigid");
    harness.recorder.clear();
    harness.dispatch_press("haptic-trigger-pad");
    assert_eq!(
        harness.recorder.log(),
        vec![RecordedHaptic::Impact(ImpactStyle::Rigid)]
    );
    assert_eq!(harness.text_of("badge-fires"), "Fires: 6");
}
