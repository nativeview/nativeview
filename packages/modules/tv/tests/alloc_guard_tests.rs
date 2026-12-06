//! Zero-heap guards for the TV input hot paths, counted per thread so parallel tests never skew
//! the result: every `map_web_tv_key` call and every warm `move_focus` / `handle_input` on a
//! 200-node grid performs exactly 0 allocations, including the group-memory LRU eviction.


use nativeview_tv::{
    FocusDirection, FocusOutcome, GROUP_MEMORY_CAPACITY, GamepadFrame, GamepadRepeater, NodeId, RemoteAction, RemoteInput,
    RemoteTimestampUs,
    SpatialFocusEngine, SpatialFocusGroupId, SpatialFocusNode, SpatialRect, TextInputContext,
    WebKeyInput, WebTvPlatform, map_web_tv_key,
};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

/// 20 x 10 grid in 2 groups with one explicit override per row.
fn grid_200() -> SpatialFocusEngine {
    let mut engine = SpatialFocusEngine::new().with_wrap_axis(true);
    for row in 0..10u32 {
        for col in 0..20u32 {
            let rect = SpatialRect::new(col as f32 * 120.0, row as f32 * 90.0, 110.0, 80.0);
            let mut node = SpatialFocusNode::new(NodeId::new(row * 20 + col + 1, 3), rect)
                .with_group(SpatialFocusGroupId(row / 5));
            if col == 19 {
                node = node.with_next(FocusDirection::Right, NodeId::new(row * 20 + 1, 3));
            }
            engine.register(node);
        }
    }
    engine
}

#[test]
fn counter_observes_allocations_on_this_thread() {
    let (v, allocs) = count_allocs(|| Vec::<u64>::with_capacity(4));
    assert_eq!((allocs, v.capacity()), (1, 4), "guard must not pass vacuously");
}

#[test]
fn warm_move_focus_and_handle_input_allocate_nothing() {
    let mut engine = grid_200();
    // Warm-up: visit both groups so group memory has a slot for each.
    for _ in 0..12 {
        let _ = engine.move_focus(FocusDirection::Down);
    }
    let path = [
        FocusDirection::Right,
        FocusDirection::Down,
        FocusDirection::Left,
        FocusDirection::Up,
    ];
    let (moved, allocs) = count_allocs(|| {
        let mut moved = 0usize;
        for step in 0..2_000usize {
            moved += usize::from(engine.move_focus(path[step % 4]).is_some());
            // Explicit override + wrap path (row-end Right) and the throttled dispatcher.
            let outcome = engine.handle_input(RemoteInput {
                action: RemoteAction::Move(FocusDirection::Right),
                repeat: step % 2 == 1,
                timestamp_us: RemoteTimestampUs(step as u64 * 30_000),
            });
            moved += usize::from(matches!(outcome, FocusOutcome::Moved(_)));
        }
        moved
    });
    assert!(
        moved > 2_000,
        "moves must actually navigate (moved {moved})"
    );
    assert_eq!(
        allocs, 0,
        "warm move_focus / handle_input must not allocate"
    );
}

#[test]
fn map_web_tv_key_allocates_nothing_across_all_tiers_and_platforms() {
    let platforms = [
        WebTvPlatform::Standard,
        WebTvPlatform::Tizen,
        WebTvPlatform::WebOs,
        WebTvPlatform::AndroidTv,
        WebTvPlatform::Xbox,
        WebTvPlatform::PlayStation,
    ];
    let inputs = [
        ("ArrowLeft", "ArrowLeft", 37, TextInputContext::None),
        ("Unidentified", "", 10009, TextInputContext::None),
        ("Unidentified", "", 10182, TextInputContext::None),
        ("Unidentified", "", 10252, TextInputContext::None),
        ("Unidentified", "", 461, TextInputContext::None),
        ("Foxtrot", "", 461, TextInputContext::None),
        ("PageUp", "PageUp", 33, TextInputContext::None),
        ("PageDown", "PageDown", 34, TextInputContext::None),
        ("Unidentified", "", 415, TextInputContext::None),
        ("Unidentified", "", 413, TextInputContext::None),
        ("Unidentified", "", 412, TextInputContext::None),
        ("Unidentified", "", 417, TextInputContext::None),
        ("Unidentified", "", 457, TextInputContext::None),
        ("Unidentified", "Digit7", 0, TextInputContext::None),
        ("", "", 19, TextInputContext::None),
        ("ColorF2Yellow", "", 405, TextInputContext::None),
        ("ArrowUp", "ArrowUp", 38, TextInputContext::MultiLine),
        ("é", "KeyE", 69, TextInputContext::SingleLine),
    ];
    let (mapped, allocs) = count_allocs(|| {
        let mut mapped = 0usize;
        for platform in platforms {
            for &(key, code, key_code, text_input) in &inputs {
                let input = WebKeyInput {
                    key,
                    code,
                    key_code,
                    text_input,
                    ..WebKeyInput::default()
                };
                mapped += usize::from(map_web_tv_key(platform, &input).is_some());
            }
        }
        mapped
    });
    assert!(
        mapped >= 4 * platforms.len(),
        "most probes must map (mapped {mapped})"
    );
    assert_eq!(allocs, 0, "map_web_tv_key must not allocate");
}

#[test]
fn gamepad_repeater_and_user_agent_detection_allocate_nothing() {
    let mut pad = GamepadRepeater::new();
    let (emitted, allocs) = count_allocs(|| {
        let mut emitted = 0usize;
        for frame in 0..600u64 {
            let pressed = if frame % 100 < 60 { 1 << 15 } else { 0 };
            pad.update(
                GamepadFrame {
                    pressed,
                    axis_x: 0.0,
                    axis_y: 0.9,
                },
                frame * 16_667,
                |_| {
                    emitted += 1;
                },
            );
        }
        emitted += usize::from(
            WebTvPlatform::from_user_agent("Mozilla/5.0 (SMART-TV; Linux; Tizen 6.5)")
                == WebTvPlatform::Tizen,
        );
        emitted
    });
    assert!(emitted > 12);
    assert_eq!(
        allocs, 0,
        "gamepad polling + UA detection must not allocate"
    );
}

#[test]
fn warm_replace_nodes_snapshots_with_override_and_wrap_hits_allocate_nothing() {
    let mut engine = grid_200();
    let snapshot: Vec<SpatialFocusNode> = engine.nodes().to_vec();
    for _ in 0..12 {
        let _ = engine.move_focus(FocusDirection::Down);
    }
    let id = |index: u32| NodeId::new(index, 3);
    let ((overrides, wraps, moved), allocs) = count_allocs(|| {
        let (mut overrides, mut wraps, mut moved) = (0usize, 0usize, 0usize);
        for step in 0..500u32 {
            // The just-in-time DOM path: a fresh layout snapshot before every move.
            engine.replace_nodes(snapshot.iter().copied());
            let row = step % 10;
            engine.set_focus(id(row * 20 + 20));
            overrides += usize::from(
                engine.move_focus(FocusDirection::Right) == Some(id(row * 20 + 1)),
            );
            engine.set_focus(id(step % 20 + 1));
            wraps += usize::from(
                engine
                    .move_focus(FocusDirection::Up)
                    .is_some_and(|n| n.index() > 100),
            );
            moved += usize::from(engine.move_focus(FocusDirection::Right).is_some());
        }
        (overrides, wraps, moved)
    });
    assert_eq!(overrides, 500, "every row-end Right takes the explicit override");
    assert_eq!(
        wraps, 500,
        "every top-row Up wraps into the bottom shelf (its group memory may pick the row)"
    );
    assert!(moved > 400, "moved {moved}");
    assert_eq!(allocs, 0, "warm replace_nodes + move_focus must not allocate");
}

#[test]
fn group_memory_lru_eviction_allocates_nothing() {
    // One focusable per group, stacked: twice the memory capacity of distinct groups.
    let groups = 2 * GROUP_MEMORY_CAPACITY as u32;
    let mut engine = SpatialFocusEngine::new();
    for row in 0..groups {
        let rect = SpatialRect::new(0.0, row as f32 * 90.0, 110.0, 80.0);
        engine.register(
            SpatialFocusNode::new(NodeId::new(row + 1, 0), rect)
                .with_group(SpatialFocusGroupId(row)),
        );
    }
    // Warm-up: fill the memory to capacity (its buffer reaches full size once).
    assert!(engine.set_focus(NodeId::new(1, 0)));
    for _ in 0..GROUP_MEMORY_CAPACITY {
        let _ = engine.move_focus(FocusDirection::Down);
    }
    let (evicting_moves, allocs) = count_allocs(|| {
        let mut moves = 0usize;
        for _ in GROUP_MEMORY_CAPACITY..groups as usize - 1 {
            moves += usize::from(
                engine
                    .move_focus(std::hint::black_box(FocusDirection::Down))
                    .is_some(),
            );
        }
        moves
    });
    assert_eq!(
        evicting_moves,
        groups as usize - 1 - GROUP_MEMORY_CAPACITY,
        "every move enters a new group and evicts the oldest"
    );
    assert_eq!(engine.focused(), Some(NodeId::new(groups, 0)));
    assert_eq!(
        engine.last_focused_in_group(SpatialFocusGroupId(0)),
        None,
        "the oldest group was evicted"
    );
    assert_eq!(
        engine.last_focused_in_group(SpatialFocusGroupId(groups - 1)),
        Some(NodeId::new(groups, 0))
    );
    assert_eq!(allocs, 0, "LRU eviction must not allocate");
}
