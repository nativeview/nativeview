//! Zero-allocation guards ([INV:bench-and-alloc-guards]) for the Tier-1 Core Controls hot paths
//! measured in `benches/core_controls.rs`: slider quantization / pointer mapping / key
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

#[test]
fn select_and_radio_component_keydown_handlers_are_allocation_free() {
    use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_tables::TestIdExt;
    use nativeview_ui::{RadioGroup, Select, Theme, ThemeProvider};
    use nativeview_view::{view, ReactiveSurface};

    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 },
    );
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let opts = vec![
            ListOption::new("a", "Alpha"),
            ListOption::new("b", "Beta"),
            ListOption::new("c", "Gamma"),
        ];
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Select(test_id: "sel", options: opts.clone())
                RadioGroup(test_id: "rg", options: opts)
            }
        }
    });
    surface
        .commit_to(FrameId::ZERO.next(), &mut backend)
        .expect("initial commit");

    let sel_trigger = surface.store().find_by_test_id("sel-trigger").expect("select trigger");
    let rg_a = surface.store().find_by_test_id("rg-a").expect("radio option a");

    // Open Select once and warm dispatch buffers.
    let mut open_batch = EventBatchBuf::new();
    open_batch.push_key_down(
        SurfaceId::ROOT,
        sel_trigger,
        TimestampUs(1_000),
        "ArrowDown",
        "",
        EventFlags::EMPTY,
        0,
    );
    assert!(surface.dispatch_events(open_batch.as_validated()));
    surface
        .commit_to(FrameId::ZERO.next().next(), &mut backend)
        .expect("open commit");

    let mut sel_down = EventBatchBuf::new();
    sel_down.push_key_down(
        SurfaceId::ROOT,
        sel_trigger,
        TimestampUs(2_000),
        "ArrowDown",
        "",
        EventFlags::EMPTY,
        0,
    );
    let mut rg_down = EventBatchBuf::new();
    rg_down.push_key_down(
        SurfaceId::ROOT,
        rg_a,
        TimestampUs(3_000),
        "ArrowDown",
        "",
        EventFlags::EMPTY,
        0,
    );

    // Warm one dispatch on each so any lazy runtime Vec capacity is already reserved.
    assert!(surface.dispatch_events(sel_down.as_validated()));
    assert!(surface.dispatch_events(rg_down.as_validated()));

    let (ok, allocs) = count_allocs(|| {
        let mut ok = true;
        for _ in 0..100 {
            ok &= surface.dispatch_events(sel_down.as_validated());
            ok &= surface.dispatch_events(rg_down.as_validated());
        }
        ok
    });
    assert!(ok);
    assert_eq!(allocs, 0, "Select/RadioGroup component keydown allocated {allocs} times");
}
