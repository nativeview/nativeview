//! Zero-heap guards for `nve-tv-web` (its key hooks through `WebBackend::replay_key_down`, on warm spatial nav and
//! Tizen/webOS remote action dispatch), counted per thread so parallel tests never skew results.


use nve_backend_web::{KeyDownReplay, WebBackend};
use nve_engine::ext::input::Disposition;
use nve_tv::{NodeId, SpatialFocusGroupId, SpatialFocusNode, SpatialRect, WebTvPlatform};
use nve_tv_web::{WebTvConfig, WebTvController};

use nve_test_support::count_allocs;
nve_test_support::install_counting_allocator!();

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
        KeyDownReplay::new("ArrowRight", "ArrowRight", 39),
        KeyDownReplay::new("ArrowDown", "ArrowDown", 40),
        KeyDownReplay::new("ArrowDown", "ArrowDown", 40),
        KeyDownReplay::new("ArrowDown", "ArrowDown", 40),
        KeyDownReplay::new("ArrowDown", "ArrowDown", 40),
        KeyDownReplay::new("ArrowDown", "ArrowDown", 40),
    ] {
        assert_eq!(
            tizen_backend.replay_key_down(&info, false),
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
        KeyDownReplay::new("ArrowRight", "ArrowRight", 39),
        KeyDownReplay::new("ArrowRight", "ArrowRight", 39),
        KeyDownReplay::new("ArrowDown", "ArrowDown", 40),
        KeyDownReplay::new("ArrowLeft", "ArrowLeft", 37),
        KeyDownReplay::new("ArrowUp", "ArrowUp", 38),
        KeyDownReplay::new("ArrowDown", "ArrowDown", 40),
        KeyDownReplay::new("Unidentified", "", 10009),
        KeyDownReplay::new("Unidentified", "", 10252),
        KeyDownReplay::new("Unidentified", "", 415),
        KeyDownReplay::new("Unidentified", "", 403),
        KeyDownReplay::new("Unidentified", "", 10182),
    ];
    let webos_keys = [
        KeyDownReplay::new("Unidentified", "", 461),
        KeyDownReplay::new("PageUp", "PageUp", 33),
        KeyDownReplay::new("PageDown", "PageDown", 34),
        KeyDownReplay::new("Unidentified", "", 457),
    ];

    let ((consumed, moves), allocs) = count_allocs(|| {
        let mut count = 0usize;
        let mut moved = 0usize;
        let mut last_focus = tizen_tv.with_engine(|e| e.focused()).flatten();
        for _ in 0..200 {
            for info in &tizen_keys {
                if tizen_backend.replay_key_down(info, false) == Disposition::ConsumedPreventDefault {
                    count += 1;
                }
                let next_focus = tizen_tv.with_engine(|e| e.focused()).flatten();
                if next_focus != last_focus {
                    moved += 1;
                    last_focus = next_focus;
                }
            }
            for info in &webos_keys {
                if webos_backend.replay_key_down(info, false) == Disposition::ConsumedPreventDefault {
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
