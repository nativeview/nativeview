//! Native headless verification of `HapticsShowcaseApp`: 1-word `nv.haptic` table packing,
//! `NodeHapticExt` `view!` props, `Switch` C1 toggle haptics, mute detach/re-attach,
//! `dispatch_haptic_event` playback into `MemoryHaptics`, and `HapticWebSystem` decoration mirrors.
#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs,
    NV_POINTER_TYPE_TOUCH,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_haptics::{
    dispatch_haptic_event, node_haptic_for, node_haptic_packed, pack_haptic_trigger, Haptic,
    HapticTrigger, ImpactStyle, InteractionHaptic, MemoryHaptics, PressHaptic, RecordedHaptic,
};
use nativeview_haptics_showcase::create_haptics_surface;
use nativeview_haptics_showcase::state::{HAPTICS_PRESETS, TRIGGER_OPTIONS};
use nativeview_haptics_web::HapticWebSystem;
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;

struct HapticsHarness {
    surface: ReactiveSurface,
    headless: HeadlessBackend,
    web: WebBackend,
    frame: FrameId,
}

impl HapticsHarness {
    fn new() -> Self {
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
            surface: create_haptics_surface(),
            headless,
            web,
            frame: FrameId::ZERO,
        };
        harness.commit();
        harness
    }

    fn commit(&mut self) {
        self.frame = self.frame.next();
        self.surface.reconcile(self.frame);
        let store = self.surface.store();
        let changes = self.surface.last_changes();
        self.headless
            .commit(store, changes)
            .expect("headless commit succeeded");
        self.web
            .commit(store, changes)
            .expect("web mirror commit succeeded");
    }

    fn node(&self, test_id: &str) -> nativeview_store::NodeId {
        self.surface
            .store()
            .find_by_test_id(test_id)
            .expect("target test_id must exist")
    }

    fn press(&mut self, test_id: &str) {
        let node = self.node(test_id);
        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::ROOT,
            node,
            TimestampUs(self.frame.0 * 16_000),
            12.0,
            12.0,
        );
        self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }
}

#[test]
fn declarative_haptics_table_encoding_presets_triggers_and_mute_clear() {
    let mut harness = HapticsHarness::new();
    let pad = harness.node("haptic-trigger-pad");
    let decl_press = harness.node("decl-press-card");
    let decl_down = harness.node("decl-down-card");
    let decl_long = harness.node("decl-long-press-card");
    let switch_node = harness.node("haptic-demo-switch");

    // Initial state: pad armed on PressActivate with ImpactMedium; declarative cards match their view! props.
    assert_eq!(
        node_haptic_for(harness.surface.store(), pad, HapticTrigger::PressActivate),
        Some(PressHaptic::Impact(ImpactStyle::Medium))
    );
    assert_eq!(
        node_haptic_for(
            harness.surface.store(),
            decl_press,
            HapticTrigger::PressActivate
        ),
        Some(PressHaptic::Impact(ImpactStyle::Medium))
    );
    assert_eq!(
        node_haptic_for(harness.surface.store(), decl_down, HapticTrigger::PressDown),
        Some(PressHaptic::Impact(ImpactStyle::Light))
    );
    assert_eq!(
        node_haptic_for(harness.surface.store(), decl_long, HapticTrigger::LongPress),
        Some(PressHaptic::LongPress)
    );
    assert_eq!(
        node_haptic_for(
            harness.surface.store(),
            switch_node,
            HapticTrigger::PressActivate
        ),
        Some(PressHaptic::ToggleOn)
    );

    // Every preset updates both the configurable pad and the reactive `view! haptic:` card.
    for preset in HAPTICS_PRESETS {
        harness.press(preset.test_id);
        let expected_word =
            pack_haptic_trigger(0, HapticTrigger::PressActivate, Some(preset.style));
        assert_eq!(node_haptic_packed(harness.surface.store(), pad), expected_word);
        assert_eq!(
            node_haptic_for(
                harness.surface.store(),
                decl_press,
                HapticTrigger::PressActivate
            ),
            Some(preset.style)
        );
    }

    // Switching trigger lanes packs the exact byte lane and updates HapticWebSystem eligibility.
    for opt in TRIGGER_OPTIONS {
        harness.press(opt.test_id);
        let expected_word = pack_haptic_trigger(
            0,
            opt.trigger,
            Some(HAPTICS_PRESETS[HAPTICS_PRESETS.len() - 1].style),
        );
        assert_eq!(node_haptic_packed(harness.surface.store(), pad), expected_word);
        assert_eq!(
            harness.web.renderer().has_plugin_decorations(pad),
            opt.trigger == HapticTrigger::PressActivate,
            "HapticWebSystem must only attach iOS switch overlay on PressActivate"
        );
    }

    // Return to PressActivate, then mute: Haptic row must detach completely and clear Web decoration.
    harness.press("trigger-press");
    assert!(harness.web.renderer().has_plugin_decorations(pad));
    harness.press("toggle-haptics-enabled");
    assert_eq!(node_haptic_packed(harness.surface.store(), pad), 0);
    assert!(!harness.surface.store().has::<Haptic>(pad));
    assert!(!harness.web.renderer().has_plugin_decorations(pad));

    // Re-enable restores the packed Haptic row and decoration cleanly.
    harness.press("toggle-haptics-enabled");
    assert_ne!(node_haptic_packed(harness.surface.store(), pad), 0);
    assert!(harness.web.renderer().has_plugin_decorations(pad));

    // Toggling the Switch flips C1 ToggleOn -> ToggleOff -> ToggleOn.
    harness.press("haptic-demo-switch");
    assert_eq!(
        node_haptic_for(
            harness.surface.store(),
            switch_node,
            HapticTrigger::PressActivate
        ),
        Some(PressHaptic::ToggleOff)
    );
    harness.press("haptic-demo-switch");
    assert_eq!(
        node_haptic_for(
            harness.surface.store(),
            switch_node,
            HapticTrigger::PressActivate
        ),
        Some(PressHaptic::ToggleOn)
    );
}

#[test]
fn pre_dispatch_haptic_playback_matches_triggers_and_honors_mute() {
    let mut harness = HapticsHarness::new();
    let pad = harness.node("haptic-trigger-pad");
    let decl_down = harness.node("decl-down-card");
    let decl_long = harness.node("decl-long-press-card");
    let switch_node = harness.node("haptic-demo-switch");
    let recorder = MemoryHaptics::new();

    // Press on default ImpactMedium pad.
    let mut press_batch = EventBatchBuf::new();
    press_batch.push_press(SurfaceId::ROOT, pad, TimestampUs(100), 10.0, 10.0);
    for ev in press_batch.as_validated().iter() {
        let _ = dispatch_haptic_event(harness.surface.store(), &ev, &recorder);
    }

    // PointerDown on `haptic_down: Impact(Light)`.
    let mut down_batch = EventBatchBuf::new();
    down_batch.push_pointer_ex_norm(
        SurfaceId::ROOT,
        decl_down,
        TimestampUs(200),
        InteractionEvent::PointerDown,
        10.0,
        10.0,
        1,
        1,
        NV_POINTER_TYPE_TOUCH,
        true,
        EventFlags(0),
        None,
    );
    for ev in down_batch.as_validated().iter() {
        let _ = dispatch_haptic_event(harness.surface.store(), &ev, &recorder);
    }

    // ContextMenu on `haptic_long_press: LongPress`.
    let mut long_batch = EventBatchBuf::new();
    long_batch.push_context_menu(SurfaceId::ROOT, decl_long, TimestampUs(300), 10.0, 10.0);
    for ev in long_batch.as_validated().iter() {
        let _ = dispatch_haptic_event(harness.surface.store(), &ev, &recorder);
    }

    // Switch press plays ToggleOn before toggling.
    let mut sw_batch = EventBatchBuf::new();
    sw_batch.push_press(SurfaceId::ROOT, switch_node, TimestampUs(400), 10.0, 10.0);
    for ev in sw_batch.as_validated().iter() {
        let _ = dispatch_haptic_event(harness.surface.store(), &ev, &recorder);
    }

    assert_eq!(
        recorder.log(),
        vec![
            RecordedHaptic::Impact(ImpactStyle::Medium),
            RecordedHaptic::Impact(ImpactStyle::Light),
            RecordedHaptic::Interaction(InteractionHaptic::LongPress),
            RecordedHaptic::Interaction(InteractionHaptic::ToggleOn),
        ]
    );

    // Muting the pad silences pre-dispatch playback completely.
    recorder.clear();
    harness.press("toggle-haptics-enabled");
    let mut muted_batch = EventBatchBuf::new();
    muted_batch.push_press(SurfaceId::ROOT, pad, TimestampUs(500), 10.0, 10.0);
    for ev in muted_batch.as_validated().iter() {
        let _ = dispatch_haptic_event(harness.surface.store(), &ev, &recorder);
    }
    assert!(recorder.log().is_empty(), "muted pad must not emit haptics");
}
