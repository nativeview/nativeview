//! Zero-allocation guards ([INV:bench-and-alloc-guards]) for the Tier-1 Core Controls hot paths
//! measured in `benches/core_controls_bench.rs`: slider quantization / pointer mapping / key
//! stepping / formatting-free comparisons, Unicode typeahead push + match over a warmed buffer,
//! radio navigation, the `Select` keyboard map, and the steady-state form sync comparison.

nativeview_test_support::install_counting_allocator!();

use std::hint::black_box;

use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};
use nativeview_ui::form_draft::FormController;
use nativeview_ui::{
    enabled_index_of, parse_slider_key, radio_nav_index, radio_tab_stop, ListOption, SelectAction,
    SelectState, SliderRange, TypeaheadBuffer,
};

#[test]
fn counting_allocator_is_thread_scoped_and_detects_allocations() {
    assert_counts_only_this_thread();
}

#[test]
fn slider_math_is_allocation_free_across_10k_ticks() {
    let (acc, allocs) = count_allocs(|| {
        let mut acc = 0.0;
        for i in 0..10_000 {
            let raw = f64::from(i) * 0.000_137;
            let tenth = SliderRange::new(0.0, 1.0, black_box(0.1));
            let thirds = SliderRange::new(0.0, 10.0, black_box(3.0));
            acc += tenth.quantize(black_box(raw));
            acc += thirds.value_from_norm(black_box(i as f32 * 1e-4 - 0.2), i % 2 == 0);
            acc += thirds.step_by(black_box(acc % 10.0), (i % 21) - 10);
            acc += f64::from(thirds.percent(acc % 10.0));
            if let Some(step) = parse_slider_key(black_box("PageUp"), false, true, 10) {
                acc += f64::from(matches!(step, nativeview_ui::SliderKeyStep::Steps(10)) as u8);
            }
        }
        acc
    });
    assert!(acc.is_finite());
    assert_eq!(allocs, 0, "SliderRange hot path allocated {allocs} times");
}

#[test]
fn select_keyboard_map_is_allocation_free_when_warm() {
    let opts: Vec<ListOption> = (0..1_000)
        .map(|i| ListOption::new(format!("v{i}"), format!("Übung {i}")).disabled(i % 5 == 0))
        .collect();
    let mut s = SelectState::new();
    // Warm the typeahead buffer's capacity once.
    let _ = s.handle_key(&opts, None, "x", false, 0);
    let _ = s.close();
    let keys = ["ArrowDown", "ArrowDown", "PageDown", "End", "Home", "ü", "b", "ArrowUp", "Escape"];
    let (commits, allocs) = count_allocs(|| {
        let mut commits = 0usize;
        for round in 0..200u64 {
            let selected = enabled_index_of(&opts, Some(black_box("v501")));
            let _ = s.open(&opts, selected);
            for (i, k) in keys.iter().enumerate() {
                let act = s.handle_key(&opts, selected, black_box(k), false, round * 10_000 + i as u64);
                commits += matches!(act, SelectAction::Commit(_)) as usize;
            }
            let _ = s.hover(&opts, (round as usize * 7) % 1_000);
            commits += matches!(s.commit(&opts, 3), SelectAction::Commit(3)) as usize;
        }
        commits
    });
    assert_eq!(allocs, 0, "Select keyboard map allocated {allocs} times");
    assert_eq!(commits, 200);
}

#[test]
fn steady_state_form_sync_comparison_is_allocation_free() {
    let mut ctrl = FormController::new();
    ctrl.mark_optional("volume");
    ctrl.ensure_text_field("volume", "42.5");
    let (equal, allocs) = count_allocs(|| {
        (0..10_000).filter(|_| ctrl.text_ref(black_box("volume")) == Some(black_box("42.5"))).count()
    });
    assert_eq!(allocs, 0, "form sync comparison allocated {allocs} times");
    assert_eq!(equal, 10_000);
}

#[test]
fn typeahead_and_radio_navigation_are_allocation_free_when_warm() {
    let opts: Vec<ListOption> = (0..1_000)
        .map(|i| {
            let stem = ["Ελληνικά", "Русский", "Übung", "東京"][i % 4];
            ListOption::new(format!("v{i}"), format!("{stem} {i}")).disabled(i % 3 == 0)
        })
        .collect();
    let mut buf = TypeaheadBuffer::new();
    // Warm the buffer's capacity once; steady-state typing must not allocate.
    buf.push_key("x", 0);
    buf.clear();

    let (hits, allocs) = count_allocs(|| {
        let mut hits = 0usize;
        for round in 0..100u64 {
            buf.clear();
            for k in ["ε", "Λ", "λ"] {
                buf.push_key(black_box(k), round);
            }
            hits += buf
                .match_option(&opts, Some((round as usize) % 1_000), |o| o.label.as_str(), |o| o.disabled)
                .is_some() as usize;
            hits += radio_nav_index(&opts, Some(round as usize), "ArrowDown", false).is_some() as usize;
            hits += radio_tab_stop(&opts, Some("v500")).is_some() as usize;
        }
        hits
    });
    assert_eq!(allocs, 0, "typeahead/radio navigation allocated {allocs} times");
    assert!(hits >= 200, "expected matches, got {hits}");
}
