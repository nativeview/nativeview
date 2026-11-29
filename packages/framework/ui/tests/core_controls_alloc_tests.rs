//! Zero-allocation guards ([INV:bench-and-alloc-guards]) for the Tier-1 Core Controls hot paths
//! measured in `benches/core_controls_bench.rs`: slider quantization / pointer mapping / key
//! stepping, Unicode typeahead push + match over a warmed buffer, and radio navigation.

#[path = "../../../core/layout/tests/support/counting_alloc.rs"]
mod counting_alloc;

use std::hint::black_box;

use counting_alloc::{assert_counts_only_this_thread, count_allocs};
use nve_ui::{
    parse_slider_key, radio_nav_index, radio_tab_stop, ListOption, SliderMath, TypeaheadBuffer,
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
            acc += SliderMath::quantize_value(black_box(raw), 0.0, 1.0, 0.1);
            acc += SliderMath::value_from_norm(black_box(i as f32 * 1e-4 - 0.2), 0.0, 10.0, 3.0, i % 2 == 0);
            acc += SliderMath::step_value(black_box(acc % 10.0), (i % 21) - 10, 0.0, 10.0, 3.0);
            acc += f64::from(SliderMath::percent_of(acc % 10.0, 0.0, 10.0));
            if let Some(step) = parse_slider_key(black_box("PageUp"), false, true, 10) {
                acc += f64::from(matches!(step, nve_ui::SliderKeyStep::Steps(10)) as u8);
            }
        }
        acc
    });
    assert!(acc.is_finite());
    assert_eq!(allocs, 0, "SliderMath hot path allocated {allocs} times");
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
