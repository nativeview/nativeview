//! Zero-heap guards for `nativeview-tv-web` (its key hooks through `WebBackend::run_key_down`, on warm spatial nav and
//! Tizen/webOS remote action dispatch), counted per thread so parallel tests never skew results.


use nativeview_backend_web::{WebKeyDown, WebBackend};
use nativeview_engine::ext::input::Disposition;
use nativeview_tv::{NodeId, SpatialFocusGroupId, SpatialFocusNode, SpatialRect, WebTvPlatform};
use nativeview_tv_web::{WebTvConfig, WebTvController};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn counter_observes_allocations_on_this_thread() {
    let (v, allocs) = count_allocs(|| Vec::<u64>::with_capacity(4));
    assert_eq!((allocs, v.capacity()), (1, 4));
}

#[test]
fn warm_controller_spatial_and_tizen_webos_dispatch_allocate_nothing() {
    let mut tizen_backend = WebBackend::new();
    let tizen_tv = WebTvController::install(
        &mut tizen_backend,
        WebTvConfig {
            wrap_axis: true,
            ..WebTvConfig::for_platform(WebTvPlatform::Tizen)
        },
    );
    tizen_tv.with_engine(|engine| {
        for row in 0..5u32 {
            let group = SpatialFocusGroupId(row + 1);
            for col in 0..10u32 {
                let id = NodeId::new(row * 10 + col + 1, 0);
                let rect = SpatialRect::new(col as f32 * 120.0, row as f32 * 90.0, 100.0, 80.0);
                engine.register(SpatialFocusNode::new(id, rect).with_group(group));
            }
        }
    });
    tizen_tv.set_action_handler(|_, _| true);

    // Warm up per-group memory slots before measuring the 0-alloc steady state.
    for info in [
        WebKeyDown::new("ArrowRight", "ArrowRight", 39),
        WebKeyDown::new("ArrowDown", "ArrowDown", 40),
        WebKeyDown::new("ArrowDown", "ArrowDown", 40),
        WebKeyDown::new("ArrowDown", "ArrowDown", 40),
        WebKeyDown::new("ArrowDown", "ArrowDown", 40),
        WebKeyDown::new("ArrowDown", "ArrowDown", 40),
    ] {
        assert_eq!(
            tizen_backend.run_key_down(&info, || Some(nativeview_abi::KeyOutcome::Unconsumed)),
            Disposition::ConsumedPreventDefault
        );
    }

    let mut webos_backend = WebBackend::new();
    let webos_tv = WebTvController::install(
        &mut webos_backend,
        WebTvConfig::for_platform(WebTvPlatform::WebOs),
    );
    webos_tv.set_action_handler(|_, _| true);

    let tizen_keys = [
        WebKeyDown::new("ArrowRight", "ArrowRight", 39),
        WebKeyDown::new("ArrowRight", "ArrowRight", 39),
        WebKeyDown::new("ArrowDown", "ArrowDown", 40),
        WebKeyDown::new("ArrowLeft", "ArrowLeft", 37),
        WebKeyDown::new("ArrowUp", "ArrowUp", 38),
        WebKeyDown::new("ArrowDown", "ArrowDown", 40),
        WebKeyDown::new("Unidentified", "", 10009),
        WebKeyDown::new("Unidentified", "", 10252),
        WebKeyDown::new("Unidentified", "", 415),
        WebKeyDown::new("Unidentified", "", 403),
        WebKeyDown::new("Unidentified", "", 10182),
    ];
    let webos_keys = [
        WebKeyDown::new("Unidentified", "", 461),
        WebKeyDown::new("PageUp", "PageUp", 33),
        WebKeyDown::new("PageDown", "PageDown", 34),
        WebKeyDown::new("Unidentified", "", 457),
    ];

    let ((consumed, moves), allocs) = count_allocs(|| {
        let mut count = 0usize;
        let mut moved = 0usize;
        let mut last_focus = tizen_tv.with_engine(|e| e.focused()).flatten();
        for _ in 0..200 {
            for info in &tizen_keys {
                if tizen_backend.run_key_down(info, || Some(nativeview_abi::KeyOutcome::Unconsumed)) == Disposition::ConsumedPreventDefault {
                    count += 1;
                }
                let next_focus = tizen_tv.with_engine(|e| e.focused()).flatten();
                if next_focus != last_focus {
                    moved += 1;
                    last_focus = next_focus;
                }
            }
            for info in &webos_keys {
                if webos_backend.run_key_down(info, || Some(nativeview_abi::KeyOutcome::Unconsumed)) == Disposition::ConsumedPreventDefault {
                    count += 1;
                }
            }
        }
        (count, moved)
    });
    assert_eq!(consumed, 200 * (tizen_keys.len() + webos_keys.len()));
    assert!(
        moves >= 200 * 5,
        "expected active 4-direction + group-wrap navigation, got only {moves} focus moves"
    );
    assert_eq!(
        allocs, 0,
        "warm WebTvController spatial + Tizen/webOS dispatch must not allocate"
    );
}
