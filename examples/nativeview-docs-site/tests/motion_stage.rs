//! Headless behavioral tests for the Motion interactive stage (`module-motion`) on
//! `/docs/modules/motion`: preset switching, `LayoutProjection` spring updates, FLIP chip
//! reordering and expansion, shared-element `layout_id` handoffs, and reduced-motion parity.
#![cfg(test)]

mod support;

use nativeview_abi::Key64;
use nativeview_docs::ZOOM_LAYOUT_GROUP;
use nativeview_motion::projection::read_layout_projection;
use nativeview_motion::{LayoutAnimMode, SpringSpec};
use nativeview_tables::tables::DebugId;
use support::InteractiveHarness;

fn chip_order(h: &InteractiveHarness) -> Vec<String> {
    let grid = h.find("pg-mod-motion-grid");
    let store = h.surface.store();
    store
        .children(grid)
        .iter()
        .filter_map(|&id| store.try_row::<DebugId>(id).map(|d| d.test_id().to_owned()))
        .collect()
}

fn motion_scoped(local: &str) -> Key64 {
    Key64::of(ZOOM_LAYOUT_GROUP)
        .combine(Key64::of("motion-stage"))
        .combine(Key64::of(local))
}

#[test]
fn presets_update_readout_parameters_and_flip_spring() {
    let mut h = InteractiveHarness::mount("/docs/modules/motion");

    assert!(h.maybe_find("docs-stage-module-motion").is_some());
    assert!(h.maybe_find("pg-mod-motion-root").is_some());
    assert!(h.text_of("pg-mod-motion-readout").contains("Snappy"));
    assert_eq!(h.text_of("pg-mod-motion-stiffness-val"), "400");
    assert_eq!(h.text_of("pg-mod-motion-damping-val"), "30");
    assert_eq!(h.text_of("pg-mod-motion-mass-val"), "1.0");

    // Active preset pill uses a scoped shared-element layout_id.
    let pill = h.find("pg-mod-motion-preset-pill");
    let pill_proj = read_layout_projection(h.surface.store(), pill).expect("preset pill projection");
    assert_eq!(pill_proj.layout_id, motion_scoped("motion-preset-pill"));

    // Switch through Gentle, Bouncy, Stiff and verify sliders + FLIP chip spring track it.
    for (id, name, spec) in [
        ("pg-mod-motion-preset-gentle", "Gentle", SpringSpec::gentle()),
        ("pg-mod-motion-preset-bouncy", "Bouncy", SpringSpec::bouncy()),
        ("pg-mod-motion-preset-stiff", "Stiff", SpringSpec::stiff()),
    ] {
        h.press(id);
        let readout = h.text_of("pg-mod-motion-readout");
        assert!(readout.contains(name), "expected {name} in {readout}");
        assert_eq!(
            h.text_of("pg-mod-motion-stiffness-val"),
            format!("{:.0}", spec.stiffness)
        );
        assert_eq!(
            h.text_of("pg-mod-motion-damping-val"),
            format!("{:.0}", spec.damping)
        );

        let chip = h.find("pg-mod-motion-chip-0");
        let chip_proj = read_layout_projection(h.surface.store(), chip).expect("chip FLIP projection");
        assert_eq!(chip_proj.mode, LayoutAnimMode::Bounds);
        let chip_spring = chip_proj.spring.expect("chip spring spec");
        assert!((chip_spring.stiffness - spec.stiffness).abs() < 0.1);
        assert!((chip_spring.damping - spec.damping).abs() < 0.1);
    }
}

#[test]
fn flip_grid_reorders_expands_and_honors_reduced_motion() {
    let mut h = InteractiveHarness::mount("/docs/modules/motion");

    // 4-step clockwise FLIP rotation cycles chip order cleanly back to start with no redundant subtitle.
    assert!(h.maybe_find("pg-mod-motion-flip-status").is_none());
    assert_eq!(
        chip_order(&h),
        [
            "pg-mod-motion-chip-0",
            "pg-mod-motion-chip-1",
            "pg-mod-motion-chip-2",
            "pg-mod-motion-chip-3",
        ]
    );
    h.press("pg-mod-motion-reorder");
    assert_eq!(
        chip_order(&h),
        [
            "pg-mod-motion-chip-3",
            "pg-mod-motion-chip-0",
            "pg-mod-motion-chip-1",
            "pg-mod-motion-chip-2",
        ]
    );
    h.press("pg-mod-motion-reorder");
    assert_eq!(
        chip_order(&h),
        [
            "pg-mod-motion-chip-2",
            "pg-mod-motion-chip-3",
            "pg-mod-motion-chip-0",
            "pg-mod-motion-chip-1",
        ]
    );
    h.press("pg-mod-motion-reorder");
    h.press("pg-mod-motion-reorder");
    assert_eq!(
        chip_order(&h),
        [
            "pg-mod-motion-chip-0",
            "pg-mod-motion-chip-1",
            "pg-mod-motion-chip-2",
            "pg-mod-motion-chip-3",
        ]
    );

    // Clicking a chip expands it and mounts the shared focus pill; switching chips moves it.
    assert!(h.maybe_find("pg-mod-motion-chip-focus").is_none());
    h.press("pg-mod-motion-chip-1");
    assert_eq!(h.text_of("pg-mod-motion-flip-status"), "Expanded: Decay");
    let focus = h.find("pg-mod-motion-chip-focus");
    let focus_proj = read_layout_projection(h.surface.store(), focus).expect("chip focus layout_id");
    assert_eq!(focus_proj.layout_id, motion_scoped("motion-chip-focus"));

    h.press("pg-mod-motion-chip-3");
    assert_eq!(h.text_of("pg-mod-motion-flip-status"), "Expanded: Group");
    h.press("pg-mod-motion-chip-3");
    assert!(h.maybe_find("pg-mod-motion-flip-status").is_none());

    // Detents & impulse buttons remain interactive without panics.
    h.press("pg-mod-motion-detent-0");
    h.press("pg-mod-motion-trigger");
    h.press("pg-mod-motion-puck");

    // Reduced-motion toggle switches readout, disables FLIP bounds projection, and restores cleanly.
    assert_eq!(h.text_of("pg-mod-motion-reduced"), "Motion");
    h.press("pg-mod-motion-reduced");
    assert_eq!(h.text_of("pg-mod-motion-reduced"), "Reduced");
    assert!(h.text_of("pg-mod-motion-readout").contains("Reduced motion"));
    let chip_reduced_mode = read_layout_projection(h.surface.store(), h.find("pg-mod-motion-chip-0"))
        .map_or(LayoutAnimMode::None, |p| p.mode);
    assert_eq!(chip_reduced_mode, LayoutAnimMode::None);

    h.press("pg-mod-motion-reduced");
    assert_eq!(h.text_of("pg-mod-motion-reduced"), "Motion");
    let chip_restored = read_layout_projection(h.surface.store(), h.find("pg-mod-motion-chip-0"))
        .expect("chip projection restored");
    assert_eq!(chip_restored.mode, LayoutAnimMode::Bounds);
}

#[test]
fn persistent_motion_stage_preserves_state_and_adapts_focus_across_sibling_routes() {
    let mut h = InteractiveHarness::mount("/docs/modules/motion");

    // Mutate live state on Overview: pick Bouncy and rotate FLIP chips once.
    h.press("pg-mod-motion-preset-bouncy");
    assert!(h.text_of("pg-mod-motion-readout").contains("Bouncy"));
    h.press("pg-mod-motion-reorder");
    let rotated = [
        "pg-mod-motion-chip-3",
        "pg-mod-motion-chip-0",
        "pg-mod-motion-chip-1",
        "pg-mod-motion-chip-2",
    ];
    assert_eq!(chip_order(&h), rotated);

    // Navigate via sidebar to Getting Started (Springs, Transitions & Keyframes):
    // Bouncy spring & rotated FLIP order survive, focus adapts to Spring, and no duplicate
    // StageActionStrip is rendered inside the motion stage.
    h.press("docs-nav-modules-motion-getting-started");
    assert!(
        h.text_of("pg-mod-motion-readout").contains("Bouncy"),
        "spring preset must persist across sibling motion routes"
    );
    assert_eq!(chip_order(&h), rotated, "FLIP chip order must persist across sibling routes");
    assert_eq!(h.text_of("pg-mod-motion-chapter-badge"), "Focus · Spring");
    assert_eq!(h.text_of("pg-mod-motion-flip-status"), "Expanded: Spring");
    assert!(
        h.maybe_find("docs-stage-actions").is_none(),
        "motion stage must not duplicate StageActionStrip pills above its own controls"
    );

    h.press("pg-mod-motion-preset-gentle");
    assert!(h.text_of("pg-mod-motion-readout").contains("Gentle"));

    // Navigate to Presence, Layout & Shared Elements: Gentle survives, focus adapts to FLIP.
    h.press("docs-nav-modules-motion-layout-and-presence");
    assert!(h.text_of("pg-mod-motion-readout").contains("Gentle"));
    assert_eq!(h.text_of("pg-mod-motion-chapter-badge"), "Focus · FLIP");
    assert_eq!(h.text_of("pg-mod-motion-flip-status"), "Expanded: FLIP");

    // Navigate to Reduced Motion, Platforms & Headless Testing: focus adapts to Group.
    h.press("docs-nav-modules-motion-testing-and-platforms");
    assert_eq!(h.text_of("pg-mod-motion-chapter-badge"), "Focus · Group");
    assert_eq!(h.text_of("pg-mod-motion-flip-status"), "Expanded: Group");
    h.press("pg-mod-motion-reduced");
    assert_eq!(h.text_of("pg-mod-motion-reduced"), "Reduced");
}

fn active_detent(h: &InteractiveHarness) -> usize {
    let store = h.surface.store();
    for idx in 0..3 {
        let detent = h.find(&format!("pg-mod-motion-detent-{idx}"));
        let dot = store.children(detent)[0];
        let w = store
            .try_row::<nativeview_tables::tables::Layout>(dot)
            .map_or(0.0, |l| l.width().value());
        if w >= 7.5 {
            return idx;
        }
    }
    panic!("no active motion detent found");
}

#[test]
fn puck_drag_suppresses_release_press_and_first_post_drag_click_fires_impulse() {
    use nativeview_abi::{
        EventBatchBuf, EventFlags, FrameId, InteractionEvent, NV_POINTER_TYPE_MOUSE, NodeId,
        PointerEventInput, SurfaceId, TimestampUs,
    };
    use nativeview_backend_web::WebBackend;
    use nativeview_docs::DocsViewport;
    use nativeview_docs_site::create_nv_docs_surface;
    use nativeview_interop::traits::PlatformOs;
    use nativeview_interop::traits::reactive::provide_root_host_traits;

    // Mount without `WebGestureSystem` (`HostEngineMark`) so Stage 3 runs the real `DragController`
    // pan recognizer directly on `ReactiveSurface::dispatch_events`.
    let mut backend = WebBackend::new();
    let mut surface =
        create_nv_docs_surface("/docs/modules/motion", "", DocsViewport::desktop_default());
    {
        let _enter = surface.runtime().enter();
        nativeview_reactive::provide_context_in_scope(
            nativeview_reactive::ScopeId::ROOT,
            nativeview_view::MountBudget::EAGER,
        );
        provide_root_host_traits(PlatformOs::Web, &backend.host_environment_batch());
    }
    surface.commit_to(FrameId(1), &mut backend).expect("initial commit_to");
    let mut h = InteractiveHarness { surface, backend, frame_id: 1 };
    assert_eq!(active_detent(&h), 1, "puck starts centered at detent 1");

    let puck = h.find("pg-mod-motion-puck");
    let dispatch_ptr = |h: &mut InteractiveHarness,
                        node: NodeId,
                        event: InteractionEvent,
                        ts_ms: u64,
                        x: f32,
                        buttons: u16,
                        also_press: bool| {
        let mut batch = EventBatchBuf::new();
        let ts = TimestampUs(ts_ms * 1_000);
        batch.push_pointer(PointerEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: ts,
            event,
            x,
            y: 18.0,
            pointer_id: 1,
            buttons,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            primary: true,
            flags: EventFlags::EMPTY,
            norm: Default::default(),
        });
        if also_press {
            batch.push_press_with_detail(SurfaceId::ROOT, node, ts, x, 18.0, 1);
        }
        let _ = h.surface.dispatch_events(batch.as_validated());
        h.frame_id += 1;
        h.surface
            .commit_to(nativeview_abi::FrameId(h.frame_id), &mut h.backend)
            .expect("commit_to");
    };

    // Drag left onto detent 0 with a same-timestamp synthesized Press on PointerUp:
    // DragController snaps detent_idx to 0 and Stage 3 suppresses the release Press so
    // fire_impulse() does NOT jump detent_idx to 2.
    dispatch_ptr(&mut h, puck, InteractionEvent::PointerDown, 10, 108.0, 1, false);
    for step in 1..=5u64 {
        dispatch_ptr(
            &mut h,
            puck,
            InteractionEvent::PointerMove,
            10 + step * 16,
            108.0 - (step as f32) * 18.0,
            1,
            false,
        );
    }
    dispatch_ptr(&mut h, puck, InteractionEvent::PointerUp, 110, 18.0, 0, true);
    assert_eq!(
        active_detent(&h),
        0,
        "drag release must snap to detent 0 without firing impulse Press"
    );

    // The very next legitimate click on the puck MUST fire fire_impulse() immediately
    // (detent 0 -> 2), proving no stuck drag_moved flag swallows the first click after a drag.
    dispatch_ptr(&mut h, puck, InteractionEvent::PointerDown, 400, 18.0, 1, false);
    dispatch_ptr(&mut h, puck, InteractionEvent::PointerUp, 430, 18.0, 0, true);
    assert_eq!(
        active_detent(&h),
        2,
        "first click after drag must immediately fire impulse to detent 2"
    );

    // Non-translated puck wrapper must let clicks pass through to center detent 1 while the puck
    // itself stays interactive (`pointer-events: none` on slot, `auto` on puck).
    use nativeview_tables::tables::{Interaction, PointerEvents};
    let slot = h.find("pg-mod-motion-puck-slot");
    let store = h.surface.store();
    assert_eq!(
        store.try_row::<Interaction>(slot).and_then(|r| r.pointer_events()),
        Some(PointerEvents::None),
        "puck slot must not block center detent 1"
    );
    assert_eq!(
        store.try_row::<Interaction>(puck).and_then(|r| r.pointer_events()),
        Some(PointerEvents::Auto),
        "puck must remain directly clickable and draggable"
    );
}
