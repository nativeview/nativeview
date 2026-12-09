//! Zero-allocation performance guards for `RowHeights`, `VirtualListState`, and real mounted
//! `VirtualList` (`ReactiveSurface` + `HeadlessBackend`) using `nativeview_test_support`'s
//! process-wide `measure_process_allocs` (allocation count and allocated bytes).
//!
//! All checks execute sequentially inside a single `#[test]` entry point so no concurrent libtest
//! worker threads can introduce spurious allocations into the global counters.

mod common;

use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::UiHarness;
use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_reactive::{LocalSignal, ReadSignal, Signal};
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, AnyView, Text, View};

use nativeview_test_support::measure_process_allocs;
nativeview_test_support::install_counting_allocator!();

static LAST_LIVE_MUTATE_ALLOCS: AtomicUsize = AtomicUsize::new(usize::MAX);
static LAST_LIVE_MUTATE_BYTES: AtomicUsize = AtomicUsize::new(usize::MAX);
static LAST_LIVE_NOTIFY_BYTES: AtomicUsize = AtomicUsize::new(usize::MAX);

#[component]
fn Live100RowVirtualListApp() -> impl View {
    let heights = LocalSignal::new(RowHeights::variable_from_fn(100, |i| {
        32 + ((i % 4) as u32) * 8
    }));

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                VirtualList(
                    test_id: "live-vlist-100",
                    heights: heights,
                    viewport_height: 300.0,
                    overscan: 2,
                    initial_selected: 0usize,
                    render_row: move |(idx, _sel): (usize, ReadSignal<bool>)| {
                        AnyView::new(Text(format!("Row #{idx}")))
                    },
                )
            }
        }
    }
}

#[component]
fn Live100kVirtualListApp() -> impl View {
    let heights = LocalSignal::new(RowHeights::variable_from_fn(100_000, |i| {
        32 + ((i % 4) as u32) * 8
    }));
    let scroll_target = LocalSignal::new(Option::<f32>::None);
    let scroll_seq = Signal::new(0u32);

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                Button(
                    test_id: "mutate-row-50k",
                    on_press: move |()| {
                        // Measure `heights.with_mut(|h| h.set_row_height(50_000, 76))` in one
                        // window: proves BOTH in-place Fenwick mutation (zero COW!) AND reactive
                        // notification stay zero-allocation!
                        let (ok, mutate_stats) = measure_process_allocs(|| {
                            heights.with_mut(|h| h.set_row_height(50_000, 76))
                        });
                        assert!(ok);
                        LAST_LIVE_MUTATE_ALLOCS.store(mutate_stats.allocs, Ordering::SeqCst);
                        LAST_LIVE_MUTATE_BYTES.store(mutate_stats.bytes, Ordering::SeqCst);
                        LAST_LIVE_NOTIFY_BYTES.store(mutate_stats.bytes, Ordering::SeqCst);
                    },
                ) {
                    "Mutate50k"
                }
                Button(
                    test_id: "jump-500",
                    on_press: move |()| {
                        let off = heights.with_untracked(|h| h.offset_of(500) as f32);
                        scroll_target.set(Some(off));
                        let next = scroll_seq.peek().wrapping_add(1);
                        scroll_seq.set(if next == 0 { 1 } else { next });
                    },
                ) {
                    "Jump500"
                }
                Button(
                    test_id: "jump-0",
                    on_press: move |()| {
                        scroll_target.set(Some(0.0));
                        let next = scroll_seq.peek().wrapping_add(1);
                        scroll_seq.set(if next == 0 { 1 } else { next });
                    },
                ) {
                    "Jump0"
                }
                Button(
                    test_id: "shrink-to-5",
                    on_press: move |()| {
                        heights.set(RowHeights::uniform(5, 40));
                    },
                ) {
                    "Shrink"
                }
                VirtualList(
                    test_id: "live-vlist",
                    heights: heights,
                    viewport_height: 300.0,
                    overscan: 2,
                    initial_selected: 0usize,
                    scroll_to_offset: scroll_target,
                    scroll_seq: scroll_seq,
                    render_row: move |(idx, _sel): (usize, ReadSignal<bool>)| {
                        AnyView::new(Text(format!("Row #{idx}")))
                    },
                )
            }
        }
    }
}

#[test]
fn virtual_list_zero_allocation_guards() {
    // 0. Sanity check: verify CountingAlloc genuinely observes heap allocations and byte counts.
    let (_, sanity) = measure_process_allocs(|| {
        let v = black_box(Vec::<u32>::with_capacity(64));
        drop(v);
    });
    assert!(
        sanity.allocs >= 1 && sanity.bytes >= 64 * std::mem::size_of::<u32>(),
        "CountingAlloc must observe Vec allocation & bytes, got {sanity:?}"
    );

    const N: usize = 100_000;
    let var_heights = RowHeights::variable_from_fn(N, |i| 28 + ((i * 13) % 52) as u32);
    let total_px = var_heights.total_height() as f64;
    let mut state = VirtualListState::new(var_heights.clone(), 600.0, 3);

    // 1. 0 heap allocations & 0 bytes for RowHeights::slice(), VirtualListState::slice(),
    //    scroll_to_index(), handle_key(), and VirtualListState::clone() on 100k variable rows.
    let (checksum, slice_stats) = measure_process_allocs(|| {
        let mut acc = 0usize;
        let edge_offsets = [
            0.0f64,
            0.5,
            123.4,
            total_px * 0.5,
            total_px - 600.0,
            total_px - 1.0,
            total_px,
            total_px + 500_000.0,
            -500.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ];
        for &off in &edge_offsets {
            for &overscan in &[0usize, 3, 32, 64, usize::MAX] {
                let s = var_heights.slice(black_box(off), 600.0, overscan);
                acc = acc.wrapping_add(s.visible_count);
            }
            state.set_scroll_offset(off);
            let s = state.slice();
            acc = acc.wrapping_add(s.start ^ s.end);
        }

        // Fling sweep across 500 scroll positions spanning the entire 100,000-row document.
        for step in 0..500usize {
            let off = (step as f64 / 499.0) * total_px;
            state.set_scroll_offset(off);
            let s = state.slice();
            acc = acc.wrapping_add(s.first_visible + s.end_visible);
        }

        // scroll_to_index (all 4 alignments), handle_key (all keys), and state.clone() -> 0 allocs.
        for &(idx, align) in &[
            (0usize, ScrollAlign::Start),
            (25_000, ScrollAlign::Center),
            (75_000, ScrollAlign::End),
            (50_000, ScrollAlign::Nearest),
        ] {
            let off = state.scroll_to_index(idx, align);
            acc = acc.wrapping_add(off as usize);
        }
        for key in [
            "ArrowDown",
            "PageDown",
            "PageUp",
            "ArrowUp",
            "End",
            "Home",
            "Tab",
        ] {
            if let Some(sel) = state.handle_key(key) {
                acc = acc.wrapping_add(sel);
            }
        }
        let cloned_state = black_box(state.clone());
        acc = acc.wrapping_add(cloned_state.heights.len());
        black_box(acc)
    });
    assert!(checksum > 0);
    assert_eq!(
        (slice_stats.allocs, slice_stats.bytes),
        (0, 0),
        "100k Variable slice/scroll_to_index/handle_key/clone must allocate 0 bytes, got {slice_stats:?}"
    );

    // 2. Uniform no-op & OOB stay Uniform with 0 allocs; after one-time uniform->variable
    //    promotion, uniquely owned set_row_height() performs 0 heap allocations with exact
    //    expected revision bump count.
    let mut promo = RowHeights::uniform(N, 44);
    let (_, uniform_noop) = measure_process_allocs(|| {
        assert!(promo.set_row_height(50_000, 44));
        assert!(!promo.set_row_height(N, 88));
        assert!(!promo.is_variable());
    });
    assert_eq!(
        (uniform_noop.allocs, uniform_noop.bytes),
        (0, 0),
        "Uniform no-op/OOB set_row_height must allocate 0 bytes, got {uniform_noop:?}"
    );

    // One-time O(N) promotion.
    assert!(promo.set_row_height(50_000, 92));
    assert!(promo.is_variable());

    let ((actual_rev_changes, expected_rev_changes), update_stats) = measure_process_allocs(|| {
        let mut actual_changes = 0usize;
        let mut expected_changes = 0usize;
        for step in 0..1_000usize {
            let idx = (step * 97) % N;
            let new_h = 24 + ((step * 17) % 90) as u32;
            let old_h = promo.row_height(idx);
            let before = promo.revision();
            assert!(promo.set_row_height(idx, new_h));
            if new_h != old_h {
                expected_changes += 1;
            }
            if promo.revision() != before {
                actual_changes += 1;
            }
        }
        assert!(!promo.set_row_height(N, 50));
        let same_h = promo.row_height(0);
        let rev_before_noop = promo.revision();
        assert!(promo.set_row_height(0, same_h));
        assert_eq!(promo.revision(), rev_before_noop);
        (actual_changes, expected_changes)
    });
    assert_eq!(
        actual_rev_changes, expected_rev_changes,
        "revision must bump iff row height actually changed"
    );
    assert!(expected_rev_changes > 0);
    assert_eq!(
        (update_stats.allocs, update_stats.bytes),
        (0, 0),
        "Post-promotion uniquely owned set_row_height() must allocate 0 bytes, got {update_stats:?}"
    );

    // 3. O(1) zero-allocation render-path sync for BOTH Variable (100k) and Uniform (100k).
    let uniform_100k = RowHeights::uniform(N, 44);
    let mut render_var = VirtualListState::new(var_heights.clone(), 600.0, 3);
    let render_uni = VirtualListState::new(uniform_100k.clone(), 600.0, 3);
    let (sum_h, render_sync_stats) = measure_process_allocs(|| {
        let mut acc_h = 0u64;
        for frame in 0..10_000usize {
            let inc_v = black_box(var_heights.clone());
            assert_eq!(black_box(&render_var.heights), black_box(&inc_v));
            assert_eq!(render_var.heights.revision(), inc_v.revision());

            let inc_u = black_box(RowHeights::uniform(N, 44));
            assert_eq!(black_box(&render_uni.heights), black_box(&inc_u));
            assert_eq!(render_uni.heights.revision(), inc_u.revision());

            if frame % 100 == 0 {
                render_var.set_scroll_offset((frame as f64) * 180.0);
                let sl = render_var.slice();
                for idx in sl.start..sl.end {
                    acc_h += u64::from(render_var.heights.row_height(idx));
                }
            }
        }
        black_box(acc_h)
    });
    assert!(sum_h > 0);
    assert_eq!(
        (render_sync_stats.allocs, render_sync_stats.bytes),
        (0, 0),
        "100k Variable + Uniform render-path sync must allocate 0 bytes, got {render_sync_stats:?}"
    );

    // 4. Shared Variable no-op & OOB set_row_height() avoids COW clone (0 allocs, 0 bytes).
    let mut shared = var_heights.clone();
    let shared_rev = shared.revision();
    let existing_h = shared.row_height(12_345);
    let (_, shared_noop) = measure_process_allocs(|| {
        assert!(shared.set_row_height(12_345, existing_h));
        assert!(!shared.set_row_height(N, 99));
    });
    assert_eq!(shared.revision(), shared_rev);
    assert_eq!(
        (shared_noop.allocs, shared_noop.bytes),
        (0, 0),
        "Shared Variable no-op/OOB set_row_height must not COW-clone, got {shared_noop:?}"
    );

    // 5. Real mounted 100k headless VirtualList (ReactiveSurface + HeadlessBackend):
    //    - Parent `heights.with_mut(|h| h.set_row_height(50_000, 76))` allocates 0 bytes (no 1.2 MB COW!).
    //    - Scrolling to row #50,000 + re-rendering allocates strictly O(viewport) bytes (< 64 KiB)
    //      and renders row #50,000 with its exact live-updated 76px height.
    //    - Shrinking `heights` to 5 rows clamps both scroll_offset and selected_index cleanly.
    let mut harness = UiHarness::new(|| Live100kVirtualListApp::builder().build());
    assert!(harness.maybe_find("live-vlist-row-0").is_some());

    // Live mutation on parent LocalSignal<RowHeights> while VirtualList is mounted.
    harness.press("mutate-row-50k");
    assert_eq!(
        (
            LAST_LIVE_MUTATE_ALLOCS.load(Ordering::SeqCst),
            LAST_LIVE_MUTATE_BYTES.load(Ordering::SeqCst),
        ),
        (0, 0),
        "Parent set_row_height() while VirtualList is mounted must allocate 0 bytes (no COW clone!)"
    );
    let notify_bytes = LAST_LIVE_NOTIFY_BYTES.load(Ordering::SeqCst);
    assert!(
        notify_bytes < 4 * 1024,
        "LocalSignal::with_mut() notification must stay tiny O(1) (< 4 KiB), got {notify_bytes} B"
    );

    // Measure pure ReactiveSurface scroll dispatch + commit_to at N=100 vs N=100,000
    // (1,000x larger dataset!) to prove strictly O(viewport) allocation independent of N.
    let mut harness_100 = UiHarness::new(|| Live100RowVirtualListApp::builder().build());
    let vlist_100_id = harness_100.find("live-vlist-100");
    let mut scroll_100_buf = EventBatchBuf::with_capacity(1, 0);
    scroll_100_buf.push_scroll(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: vlist_100_id, timestamp: TimestampUs(16_000), x: 0.0, y: 1_800.0, content_width: 800.0, content_height: 4_400.0 });
    let (_, scroll_100_stats) = measure_process_allocs(|| {
        assert!(harness_100
            .surface
            .dispatch_events(scroll_100_buf.as_validated()));
        harness_100
            .surface
            .commit_to(FrameId(2), &mut harness_100.backend)
            .expect("commit 100 scroll frame");
    });

    let vlist_100k_id = harness.find("live-vlist");
    let mut scroll_100k_buf = EventBatchBuf::with_capacity(1, 0);
    scroll_100k_buf.push_scroll(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: vlist_100k_id, timestamp: TimestampUs(32_000), x: 0.0, y: 2_200_000.0, content_width: 800.0, content_height: 5_000_000.0 });
    let (_, scroll_100k_stats) = measure_process_allocs(|| {
        assert!(harness
            .surface
            .dispatch_events(scroll_100k_buf.as_validated()));
        harness
            .surface
            .commit_to(FrameId(10), &mut harness.backend)
            .expect("commit 100k scroll frame");
    });

    // 100k-row ReactiveSurface scroll+render must match 100-row O(viewport) footprint within 16 KiB
    // and stay well under 256 KiB (proving zero 1.2 MB Fenwick tree clone!).
    assert!(
        scroll_100k_stats.bytes <= scroll_100_stats.bytes + 16 * 1024
            && scroll_100k_stats.bytes < 256 * 1024,
        "100k VirtualList scroll+render must stay O(viewport) & N-independent: N=100k allocated {} B ({} allocs) vs N=100 allocated {} B ({} allocs)",
        scroll_100k_stats.bytes,
        scroll_100k_stats.allocs,
        scroll_100_stats.bytes,
        scroll_100_stats.allocs,
    );
    eprintln!(
        "[CountingAlloc live VirtualList] parent set_row_height=(0 allocs, 0 B) | signal notify={} B | scroll+render N=100: {} B ({} allocs) vs N=100k: {} B ({} allocs)",
        notify_bytes,
        scroll_100_stats.bytes,
        scroll_100_stats.allocs,
        scroll_100k_stats.bytes,
        scroll_100k_stats.allocs,
    );
    let row_50k_id = harness.find("live-vlist-row-50000");
    let row_50k_h = harness.backend.layout_of(row_50k_id).unwrap().height;
    assert_eq!(
        row_50k_h, 76.0,
        "live mutated row #50,000 must render at updated 76px height, got {row_50k_h}"
    );

    // Controlled programmatic scroll_seq jumps (Jump #500 -> user scroll -> Jump #0 -> repeat Jump #0)
    // must advance `Scroll::requested_scroll_seq` monotonically without remounting and keep
    // allocations strictly O(viewport) across 100k rows.
    let (_, jump_stats) = measure_process_allocs(|| harness.press("jump-500"));
    assert!(
        jump_stats.bytes < 256 * 1024,
        "100k VirtualList Jump #500 must stay O(viewport), got {jump_stats:?}"
    );
    assert!(harness.maybe_find("live-vlist-row-500").is_some());
    let (req_y1, seq1) = harness
        .scroll_requested(harness.find("live-vlist"))
        .expect("Scroll row after Jump #500");
    assert!(req_y1.is_some_and(|y| y > 20_000.0));
    assert!(seq1 >= 1);

    // User scroll moves away freely without fighting `scroll_seq`.
    harness.scroll("live-vlist", 400.0);
    assert_eq!(
        harness
            .scroll_requested(harness.find("live-vlist"))
            .expect("Scroll row after user scroll")
            .1,
        seq1
    );

    // Jump #0 -> user scroll away -> repeat Jump #0 MUST bump seq again!
    harness.press("jump-0");
    let (req_y2, seq2) = harness
        .scroll_requested(harness.find("live-vlist"))
        .expect("Scroll row after 1st Jump #0");
    assert_eq!(req_y2, Some(0.0));
    assert!(seq2 > seq1);
    harness.scroll("live-vlist", 800.0);
    harness.press("jump-0");
    let (req_y3, seq3) = harness
        .scroll_requested(harness.find("live-vlist"))
        .expect("Scroll row after 2nd Jump #0");
    assert_eq!(req_y3, Some(0.0));
    assert!(seq3 > seq2);
    assert!(harness.maybe_find("live-vlist-row-0").is_some());

    // Select row #50,000 then shrink list to 5 rows: both scroll_offset and selected_index clamp.
    harness.scroll("live-vlist", 2_200_000.0);
    harness.press("live-vlist-row-50000");
    assert_eq!(
        harness.raw_str(harness.find("live-vlist-row-50000"), "ariaSelected"),
        Some("true")
    );
    harness.press("shrink-to-5");
    assert!(harness.maybe_find("live-vlist-row-50000").is_none());
    assert!(harness.maybe_find("live-vlist-row-0").is_some());
    assert_eq!(
        harness.raw_str(harness.find("live-vlist-row-4"), "ariaSelected"),
        Some("true"),
        "selected_index must clamp to len - 1 (4) when heights shrinks"
    );
}
