//! `HeroStore` swipe-back release momentum for flights without center travel, and the dp-scale
//! default hero spring.

use nativeview_router::hero::DEFAULT_HERO_SPRING;
use nativeview_router::{FlipTransform, HeroRect, HeroStore, SpringSpec};

const DT: f32 = 1.0 / 120.0;

/// Store with an active `"m"` flight `from -> to` launched by a mount handoff.
fn store_flying(from: HeroRect, to: HeroRect) -> HeroStore {
    let mut store = HeroStore::new();
    let a = store.register_mount("m");
    assert!(store.on_layout("m", a, from, None).is_none());
    store.on_unmount("m", a);
    let b = store.register_mount("m");
    assert!(store.on_layout("m", b, to, None).is_some(), "flight launches");
    store
}

/// Scrubs `"m"` to `progress`, releases with `progress_per_s`, and steps one frame.
fn release_and_step(from: HeroRect, to: HeroRect, progress: f32, progress_per_s: f32, commit: bool) -> FlipTransform {
    let mut store = store_flying(from, to);
    assert!(store.scrub("m", progress).is_some());
    assert!(store.release("m", progress_per_s, commit));
    assert!(store.step(DT));
    store.transform("m").expect("still flying")
}

#[test]
fn centered_expansion_release_keeps_swipe_momentum() {
    // Centered modal expansion: both rects share the center (100, 100).
    let from = HeroRect::new(80.0, 80.0, 40.0, 40.0, 20.0);
    let to = HeroRect::new(0.0, 0.0, 200.0, 200.0, 0.0);
    let committed = release_and_step(from, to, 0.5, 3.0, true);
    let coasting = release_and_step(from, to, 0.5, 0.0, true);
    assert!(committed.current_rect.width > coasting.current_rect.width, "{committed:?} vs {coasting:?}");
    assert!(committed.border_radius < coasting.border_radius);
    // Swipe-back cancel toward the source keeps the backward momentum as well.
    let back = release_and_step(from, to, 0.5, -3.0, false);
    let back_coast = release_and_step(from, to, 0.5, 0.0, false);
    assert!(back.current_rect.width < back_coast.current_rect.width, "{back:?} vs {back_coast:?}");
    for tf in [committed, back] {
        assert!((tf.translate_x).abs() < 1e-3 && (tf.translate_y).abs() < 1e-3, "{tf:?}");
    }
}

#[test]
fn radius_only_swipe_back_release_keeps_momentum_and_reports_progress() {
    let from = HeroRect::new(40.0, 40.0, 120.0, 120.0, 0.0);
    let to = HeroRect::new(40.0, 40.0, 120.0, 120.0, 60.0);
    let mut store = store_flying(from, to);
    while store.step(DT) {}
    // Interactive return toward the source after the forward flight settled.
    let scrubbed = store.scrub_return("m", 0.5).expect("scrub_return launches a return flight");
    assert_eq!((scrubbed.progress, scrubbed.border_radius), (0.5, 30.0));
    let mut coast = store.clone();
    assert!(store.release("m", -4.0, false));
    assert!(coast.release("m", 0.0, false));
    assert!(store.step(DT) && coast.step(DT));
    let (fast, slow) = (store.transform("m").unwrap(), coast.transform("m").unwrap());
    assert!(fast.border_radius < slow.border_radius, "{fast:?} vs {slow:?}");
    // Progress tracks the radius ratio instead of snapping to the direction's endpoint.
    assert!((fast.progress - fast.border_radius / 60.0).abs() < 1e-6, "{fast:?}");
    while store.step(DT) {}
    assert_eq!(store.last_rect("m"), Some(from));
}

#[test]
fn default_hero_spring_settles_at_dp_scale_thresholds() {
    let store = HeroStore::new();
    assert_eq!(store.default_spring(), DEFAULT_HERO_SPRING);
    assert_eq!(
        (DEFAULT_HERO_SPRING.stiffness, DEFAULT_HERO_SPRING.damping, DEFAULT_HERO_SPRING.mass),
        (400.0, 30.0, 1.0)
    );
    let from = HeroRect::new(0.0, 0.0, 80.0, 80.0, 12.0);
    let to = HeroRect::new(0.0, 400.0, 390.0, 260.0, 0.0);
    let frames = |spec: SpringSpec| {
        let mut store = HeroStore::new();
        store.set_default_spring(spec);
        let a = store.register_mount("m");
        let _ = store.on_layout("m", a, from, None);
        store.on_unmount("m", a);
        let b = store.register_mount("m");
        let _ = store.on_layout("m", b, to, None);
        let mut n = 0;
        while store.step(DT) {
            n += 1;
        }
        assert_eq!(store.last_rect("m"), Some(to));
        n
    };
    let (dp, generic) = (frames(DEFAULT_HERO_SPRING), frames(SpringSpec::snappy()));
    // The generic `1e-3` thresholds integrate an invisible sub-pixel tail for many more frames.
    assert!(dp + 30 <= generic, "dp-scale {dp} frames vs generic {generic}");
}
