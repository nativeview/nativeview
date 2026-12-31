//! Pass 3 live-Skia and `ReducedMotion` adversarial regressions for `IslandToastViewport`
//! (`P2-2`, `P3-2`).

use nativeview_abi::{DisplayCutout, InteractionEvent};
use nativeview_interop::traits::{HostToolkit, ReducedMotion};
use nativeview_tables::tables::{Layout, Visual};
use nativeview_ui::prelude::*;

use super::edge_cases::{island_harness, island_ptr, island_top};
use crate::common::UiHarness;

fn island_opacity(h: &UiHarness) -> f32 {
    h.surface
        .store()
        .try_row::<Visual>(h.find("ivp-shell"))
        .expect("island shell visual")
        .opacity()
}

fn island_width(h: &UiHarness) -> f32 {
    h.surface
        .store()
        .try_row::<Layout>(h.find("ivp-shell"))
        .expect("island shell layout")
        .width()
        .value()
}

/// P2-2 UI: Live `HostToolkit::Skia` & `ReducedMotion` stale-revision swipe-up recovery MUST
/// gate dismissal BEFORE `IslandToastPhysics::dismiss` so updated/replaced toasts never fling
/// off-screen or blink to `opacity == 0.0`, while an externally emptied queue still collapses.
#[test]
fn island_toast_viewport_stale_revision_live_and_reduced_motion_recover_without_fling_or_blink() {
    // (a) Live Skia (motion enabled), same id + bumped rev, fast upward fling (-40pt in 16ms):
    let (mut h, ctrl) = island_harness();
    let traits = h.traits.clone();
    let rest_top = island_top(&h);
    h.surface.in_root_scope(|| {
        traits.set::<HostToolkit>(HostToolkit::Skia);
        traits.set::<ReducedMotion>(false);
    });
    h.render();
    island_ptr(&mut h, InteractionEvent::PointerDown, 100.0, 1);
    island_ptr(&mut h, InteractionEvent::PointerMove, 60.0, 1);
    h.surface.run_in_runtime(|| {
        let _ = ctrl.push(ToastOptions::new("Fresh").with_key("sync"));
    });
    island_ptr(&mut h, InteractionEvent::PointerUp, 60.0, 0);
    assert_eq!(island_opacity(&h), 1.0, "rejected dismiss must keep opacity == 1.0");
    assert_eq!(h.text_of("ivp-title"), "Fresh");
    for _ in 0..30 {
        h.advance_real_time(18);
        let top = island_top(&h);
        assert!(
            top >= rest_top - 41.0,
            "rejected upward fling must return smoothly without flinging off-screen (top={top}, rest={rest_top})"
        );
        assert!(island_opacity(&h) > 0.95, "rejected dismiss must not fade/collapse");
    }
    assert!((island_top(&h) - rest_top).abs() < 0.5);

    // (b) Live Skia + ReducedMotion, same id + bumped rev: zero opacity blink & instant snap.
    let (mut hr, ctrl_r) = island_harness();
    let tr = hr.traits.clone();
    let rest_r = island_top(&hr);
    hr.surface.in_root_scope(|| {
        tr.set::<HostToolkit>(HostToolkit::Skia);
        tr.set::<ReducedMotion>(true);
    });
    hr.render();
    island_ptr(&mut hr, InteractionEvent::PointerDown, 100.0, 1);
    island_ptr(&mut hr, InteractionEvent::PointerMove, 60.0, 1);
    hr.surface.run_in_runtime(|| {
        let _ = ctrl_r.push(ToastOptions::new("Fresh RM").with_key("sync"));
    });
    island_ptr(&mut hr, InteractionEvent::PointerUp, 60.0, 0);
    assert_eq!(island_opacity(&hr), 1.0, "ReducedMotion stale-rev must not blink to opacity 0.0");
    assert_eq!(hr.text_of("ivp-title"), "Fresh RM");
    assert!((island_top(&hr) - rest_r).abs() < 0.1);

    // (c) Live Skia + ReducedMotion, replaced by a different toast id: zero opacity blink.
    let (mut hrep, ctrl_rep) = island_harness();
    let trep = hrep.traits.clone();
    let rest_rep = island_top(&hrep);
    hrep.surface.in_root_scope(|| {
        trep.set::<HostToolkit>(HostToolkit::Skia);
        trep.set::<ReducedMotion>(true);
    });
    hrep.render();
    island_ptr(&mut hrep, InteractionEvent::PointerDown, 100.0, 1);
    island_ptr(&mut hrep, InteractionEvent::PointerMove, 60.0, 1);
    hrep.surface.run_in_runtime(|| {
        ctrl_rep.clear();
        let _ = ctrl_rep.push(ToastOptions::new("Replacement"));
    });
    island_ptr(&mut hrep, InteractionEvent::PointerUp, 60.0, 0);
    assert_eq!(island_opacity(&hrep), 1.0, "replaced-id ReducedMotion must stay at opacity 1.0");
    assert_eq!(hrep.text_of("ivp-title"), "Replacement");
    assert!((island_top(&hrep) - rest_rep).abs() < 0.1);

    // (d) Queue became empty concurrently before PointerUp: swipe still dismisses cleanly.
    let (mut hemp, ctrl_emp) = island_harness();
    island_ptr(&mut hemp, InteractionEvent::PointerDown, 100.0, 1);
    island_ptr(&mut hemp, InteractionEvent::PointerMove, 60.0, 1);
    hemp.surface.run_in_runtime(|| ctrl_emp.clear());
    island_ptr(&mut hemp, InteractionEvent::PointerUp, 60.0, 0);
    assert!(hemp.surface.run_in_runtime(|| ctrl_emp.is_empty()));
    assert!(hemp.maybe_find("ivp-shell").is_none());
}

/// P2-1 & P3-2 UI: Enabling `ReducedMotion` during `Collapsing` freezes in-flight geometry without
/// popping back out to expanded width, and when opacity has already settled it immediately hides
/// and clears stale `display_item`.
#[test]
fn island_toast_viewport_reduced_motion_collapsing_to_hidden_unmounts_and_clears_stale_item() {
    // (a) Mid-collapse while opacity > 0: ReducedMotion freezes current width without popping out.
    let (mut hm, ctrl_m) = island_harness();
    let tm = hm.traits.clone();
    hm.surface.in_root_scope(|| {
        tm.set::<DisplayCutout>(DisplayCutout::dynamic_island(393.0));
        tm.set::<HostToolkit>(HostToolkit::Skia);
        tm.set::<ReducedMotion>(false);
    });
    hm.render();
    let expanded_w = island_width(&hm);
    island_ptr(&mut hm, InteractionEvent::PointerDown, 100.0, 1);
    island_ptr(&mut hm, InteractionEvent::PointerMove, 40.0, 1);
    island_ptr(&mut hm, InteractionEvent::PointerUp, 40.0, 0);
    assert!(hm.surface.run_in_runtime(|| ctrl_m.is_empty()));
    for _ in 0..3 {
        hm.advance_real_time(18);
    }
    let mid_w = island_width(&hm);
    assert!(mid_w < expanded_w - 5.0 && island_opacity(&hm) > 0.05);
    hm.surface.in_root_scope(|| tm.set::<ReducedMotion>(true));
    hm.render();
    assert!(
        (island_width(&hm) - mid_w).abs() < 0.5,
        "mid-collapse ReducedMotion must freeze width ({}) without popping back to {expanded_w}",
        island_width(&hm)
    );

    // (b) Faded collapse (`opacity == 0.0` while geometry still settles): ReducedMotion hides
    // immediately and clears stale `display_item` so a fresh push renders cleanly.
    let (mut h, ctrl) = island_harness();
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| {
        traits.set::<DisplayCutout>(DisplayCutout::dynamic_island(393.0));
        traits.set::<HostToolkit>(HostToolkit::Skia);
        traits.set::<ReducedMotion>(false);
    });
    h.render();
    island_ptr(&mut h, InteractionEvent::PointerDown, 100.0, 1);
    island_ptr(&mut h, InteractionEvent::PointerMove, 40.0, 1);
    island_ptr(&mut h, InteractionEvent::PointerUp, 40.0, 0);
    assert!(h.surface.run_in_runtime(|| ctrl.is_empty()));
    for _ in 0..60 {
        if h.maybe_find("ivp-shell").is_none() || island_opacity(&h) == 0.0 {
            break;
        }
        h.advance_real_time(18);
    }
    assert!(
        h.maybe_find("ivp-shell").is_some() && island_opacity(&h) == 0.0,
        "expected shell still collapsing on geometry after opacity settled to exact 0.0"
    );
    h.surface.in_root_scope(|| traits.set::<ReducedMotion>(true));
    h.render();
    assert!(h.maybe_find("ivp-shell").is_none(), "ReducedMotion must hide faded collapse");

    // Re-presenting a fresh toast after Collapsing -> Hidden renders cleanly without stale state.
    h.surface.run_in_runtime(|| {
        let _ = ctrl.push(ToastOptions::new("After Clear"));
    });
    h.render();
    assert!(h.maybe_find("ivp-shell").is_some());
    assert_eq!(h.text_of("ivp-title"), "After Clear");
}
