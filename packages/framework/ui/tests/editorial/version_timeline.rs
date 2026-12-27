//! Unit, zero-alloc, headless UI, RTL, theme, and Web SSR tests for `VersionTimeline`.

use std::sync::{Arc, Mutex};

use nativeview_backend_web::WebBackend;
use nativeview_linking::Link as LinkTable;
use nativeview_tables::tables::{Accessibility, AriaCurrent, AriaRole, BorderStyle, Visual};
use nativeview_tables::LayoutDirection;
use nativeview_test_support::count_allocs;
use nativeview_ui::{
    parse_iso_date, use_version_timeline, RevisionStatus, RevisionStop, Theme, ThemeProvider,
    VersionTimeline, VersionTimelineAction, VersionTimelineMode, VersionTimelineState,
};
use nativeview_view::{component, view, View};

use crate::common::{subtree_text, TextScope, UiHarness};

fn sample_stops() -> Vec<RevisionStop> {
    vec![
        RevisionStop::new("v1", "v1.0", "2022-01-01")
            .with_end_date("2022-12-31")
            .with_status(RevisionStatus::Historical)
            .with_summary("Initial baseline release.")
            .with_href("/docs/spec?rev=v1"),
        RevisionStop::new("v2", "v2.0", "2024-01-01")
            .with_end_date("2025-12-31")
            .with_status(RevisionStatus::Active)
            .with_badge("Current")
            .with_summary("Current production specification.")
            .with_href("/docs/spec?rev=v2"),
        RevisionStop::new("v3", "v3.0", "2027-01-01")
            .with_status(RevisionStatus::Upcoming)
            .with_badge("Scheduled")
            .with_summary("Scheduled next major revision.")
            .with_href("/docs/spec?rev=v3"),
        RevisionStop::new("draft", "Draft", "")
            .with_status(RevisionStatus::Unknown)
            .with_summary("Unscheduled working draft."),
    ]
}

#[test]
fn parse_iso_date_validates_calendar_bounds_and_leap_years() {
    assert_eq!(parse_iso_date("2024-02-29"), Some((2024, 2, 29)));
    assert_eq!(parse_iso_date("2000-02-29"), Some((2000, 2, 29)));
    assert_eq!(parse_iso_date("2025-02-29"), None);
    assert_eq!(parse_iso_date("1900-02-29"), None);
    assert_eq!(parse_iso_date("2025-04-31"), None);
    assert_eq!(parse_iso_date("2025-13-01"), None);
    assert_eq!(parse_iso_date("2025-00-10"), None);
    assert_eq!(parse_iso_date("2025-01-00"), None);
    assert_eq!(parse_iso_date(""), None);
    assert_eq!(parse_iso_date("2025-01-01T00:00:00Z"), None);
    assert_eq!(parse_iso_date(" 2026-06-15 "), Some((2026, 6, 15)));
}

#[test]
fn timeline_state_validity_ranges_gaps_upcoming_and_zero_alloc_lookups() {
    let mut stops = sample_stops();
    // Add an inverted-range stop that must never match any date.
    stops.push(
        RevisionStop::new("bad", "Inverted", "2026-06-01")
            .with_end_date("2026-01-01")
            .with_status(RevisionStatus::Unknown),
    );
    let state = VersionTimelineState::new(stops);

    // Before earliest stop -> None
    assert_eq!(state.stop_at_date("2021-12-31"), None);
    // Inside first closed range
    assert_eq!(state.stop_at_date("2022-01-01"), Some(0));
    assert_eq!(state.stop_at_date("2022-12-31"), Some(0));
    // Gap year 2023 -> None
    assert_eq!(state.stop_at_date("2023-06-15"), None);
    // Active range 2024..=2025
    assert_eq!(state.stop_at_date("2024-01-01"), Some(1));
    assert_eq!(state.stop_at_date("2025-12-31"), Some(1));
    // Gap year 2026 (also tests inverted stop rejection) -> None
    assert_eq!(state.stop_at_date("2026-03-01"), None);
    // Open-ended upcoming stop starting 2027-01-01
    assert_eq!(state.stop_at_date("2027-01-01"), Some(2));
    assert_eq!(state.stop_at_date("2035-08-20"), Some(2));
    // Invalid query date
    assert_eq!(state.stop_at_date("not-a-date"), None);

    // Open-ended predecessor superseded by later stop & adjacent same-day boundaries
    let chain = VersionTimelineState::new(vec![
        RevisionStop::new("a", "A", "2020-01-01"),
        RevisionStop::new("b", "B", "2022-01-01").with_end_date("2023-01-01"),
        RevisionStop::new("c", "C", "2023-01-01"),
    ]);
    assert_eq!(chain.stop_at_date("2021-07-01"), Some(0));
    assert_eq!(chain.stop_at_date("2022-01-01"), Some(1));
    assert_eq!(chain.stop_at_date("2023-01-01"), Some(2));

    // Verify 0 heap allocations on pure lookups AND selection/compare state transitions.
    let mut state = state;
    let ((), allocs) = count_allocs(|| {
        assert_eq!(state.stop_at_date("2024-06-10"), Some(1));
        assert_eq!(state.stop_at_date("2023-05-01"), None);
        assert_eq!(state.index_of_id("v3"), Some(2));
        assert!(state.selected_stop().is_some());
        assert_eq!(state.ordered_compare_pair(), None);
        assert!(!state.is_in_compare_span(1));
        assert!(state.apply(VersionTimelineAction::Next));
        assert!(state.apply(VersionTimelineAction::ToggleCompare));
        assert!(state.apply(VersionTimelineAction::SwapCompare));
        assert!(state.apply(VersionTimelineAction::Select(0)));
        assert!(state.handle_key("ArrowRight", false).is_some());
    });
    assert_eq!(allocs, 0, "version_timeline pure lookups and selection changes must perform 0 allocs");
}

#[test]
fn timeline_state_compare_invariants_keyboard_rtl_and_edge_cases() {
    // Empty timeline
    let mut empty = VersionTimelineState::new(Vec::new());
    assert!(empty.is_empty());
    assert_eq!(empty.selected_index(), None);
    assert!(!empty.apply(VersionTimelineAction::ToggleCompare));
    assert!(!empty.apply(VersionTimelineAction::Next));

    // Single stop cannot enter compare mode
    let mut single = VersionTimelineState::new(vec![RevisionStop::new("only", "v1", "2025-01-01")]);
    assert_eq!(single.selected_index(), Some(0));
    assert!(!single.can_compare());
    assert!(!single.toggle_compare());
    assert_eq!(single.mode(), VersionTimelineMode::Single);

    // Multi-stop timeline defaults to first Active stop (index 1)
    let mut state = VersionTimelineState::new(sample_stops());
    assert_eq!(state.selected_index(), Some(1));
    assert_eq!(state.mode(), VersionTimelineMode::Single);

    // Toggle compare selects distinct adjacent baseline (0)
    assert!(state.apply(VersionTimelineAction::ToggleCompare));
    assert_eq!(state.mode(), VersionTimelineMode::Compare);
    assert_eq!(state.raw_compare_pair(), Some((0, 1)));
    assert_eq!(state.ordered_compare_pair(), Some((0, 1)));

    // Selecting index 3 spans stops 1 and 2
    assert!(state.apply(VersionTimelineAction::Select(3)));
    assert_eq!(state.ordered_compare_pair(), Some((0, 3)));
    assert!(state.is_in_compare_span(1));
    assert!(state.is_in_compare_span(2));
    assert!(!state.is_in_compare_span(0));
    assert!(!state.is_in_compare_span(3));

    // Swap reverses raw pair while ordered_compare_pair stays ascending
    assert!(state.apply(VersionTimelineAction::SwapCompare));
    assert_eq!(state.raw_compare_pair(), Some((3, 0)));
    assert_eq!(state.ordered_compare_pair(), Some((0, 3)));

    // Selecting current baseline swaps cleanly instead of collapsing endpoints
    assert!(state.select(3));
    assert_eq!(state.raw_compare_pair(), Some((0, 3)));

    // Normalize restores chronological order
    assert!(state.swap_compare());
    assert!(state.normalize_compare_order());
    assert_eq!(state.raw_compare_pair(), Some((0, 3)));

    // RTL keyboard stepping reverses Left/Right
    assert!(state.toggle_compare());
    assert_eq!(state.mode(), VersionTimelineMode::Single);
    assert!(state.select(1));
    assert_eq!(state.handle_key("ArrowRight", false), Some(VersionTimelineAction::Next));
    assert_eq!(state.selected_index(), Some(2));
    assert_eq!(state.handle_key("ArrowRight", true), Some(VersionTimelineAction::Prev));
    assert_eq!(state.selected_index(), Some(1));
    assert_eq!(state.handle_key("End", false), Some(VersionTimelineAction::Last));
    assert_eq!(state.selected_index(), Some(3));
    assert_eq!(state.handle_key("Home", false), Some(VersionTimelineAction::First));
    assert_eq!(state.selected_index(), Some(0));

    // Large timeline (2,000 stops) sorts cleanly and resolves quickly
    let large_stops: Vec<RevisionStop> = (1..=2_000)
        .map(|i| {
            let year = 2000 + (i / 12);
            let month = (i % 12) + 1;
            RevisionStop::new(format!("r-{i}"), format!("r{i}"), format!("{year:04}-{month:02}-01"))
                .with_status(RevisionStatus::Historical)
        })
        .collect();
    let large = VersionTimelineState::chronological(large_stops);
    assert_eq!(large.len(), 2_000);
    assert!(large.stop_at_date("2050-06-15").is_some());
}

type CompareLog = Arc<Mutex<Vec<Option<(usize, usize)>>>>;

#[test]
fn version_timeline_view_interactions_status_styles_links_themes_and_ssr() {
    let selected_log = Arc::new(Mutex::new(Vec::<usize>::new()));
    let compare_log: CompareLog = Arc::new(Mutex::new(Vec::new()));
    let sel_cb = Arc::clone(&selected_log);
    let cmp_cb = Arc::clone(&compare_log);

    #[component]
    fn TimelineApp(
        dark: bool,
        rtl: bool,
        sel_cb: Arc<Mutex<Vec<usize>>>,
        cmp_cb: CompareLog,
    ) -> impl View {
        let handle = use_version_timeline(sample_stops());
        let theme = if dark { Theme::DARK } else { Theme::LIGHT };
        let dir = if rtl {
            LayoutDirection::Rtl
        } else {
            LayoutDirection::Ltr
        };
        view! {
            ThemeProvider(theme: theme) {
                VersionTimeline(
                    test_id: "tl-root",
                    handle: handle,
                    direction: dir,
                    on_select: move |idx: usize| sel_cb.lock().unwrap().push(idx),
                    on_compare_change: move |pair: Option<(usize, usize)>| {
                        cmp_cb.lock().unwrap().push(pair);
                    },
                )
            }
        }
    }

    let mut h = UiHarness::new(move || {
        TimelineApp::builder()
            .dark(false)
            .rtl(false)
            .sel_cb(sel_cb)
            .cmp_cb(cmp_cb)
            .build()
    });

    // Rail has WAI-ARIA tablist + horizontal orientation.
    let rail = h.find("version-timeline-rail");
    let rail_a11y = h.surface.store().try_row::<Accessibility>(rail).unwrap();
    assert_eq!(rail_a11y.role(), Some(AriaRole::TabList));

    // Active stop (index 1) carries aria-current="date" and nv.link href for zero-JS SSR.
    let stop1 = h.find("version-timeline-stop-1");
    let stop1_a11y = h.surface.store().try_row::<Accessibility>(stop1).unwrap();
    assert_eq!(stop1_a11y.current(), Some(AriaCurrent::Date));
    let link1 = h.surface.store().try_row::<LinkTable>(stop1).expect("nv.link on stop 1");
    assert_eq!(link1.href(), "/docs/spec?rev=v2");

    // Upcoming stop (index 2) renders dashed border; Unknown stop (index 3) renders dotted border.
    let stop2_vis = h.surface.store().try_row::<Visual>(h.find("version-timeline-stop-2")).unwrap();
    assert_eq!(stop2_vis.border_style(), BorderStyle::Dashed);
    let stop3_vis = h.surface.store().try_row::<Visual>(h.find("version-timeline-stop-3")).unwrap();
    assert_eq!(stop3_vis.border_style(), BorderStyle::Dotted);

    // Step next via keyboard ArrowRight moves from 1 -> 2.
    h.keydown("version-timeline-stop-1", "ArrowRight", false);
    assert_eq!(*selected_log.lock().unwrap(), vec![2]);

    // Toggle Compare mode -> shows Base & Target role pills and Swap button.
    h.press("version-timeline-compare");
    assert!(h.maybe_find("version-timeline-swap").is_some());
    assert_eq!(
        subtree_text(h.surface.store(), h.find("version-timeline-role-1"), TextScope::All),
        "Base"
    );
    assert_eq!(
        subtree_text(h.surface.store(), h.find("version-timeline-role-2"), TextScope::All),
        "Target"
    );
    assert_eq!(*compare_log.lock().unwrap(), vec![Some((1, 2))]);

    // Swap button reverses baseline & target labels.
    h.press("version-timeline-swap");
    assert_eq!(
        subtree_text(h.surface.store(), h.find("version-timeline-role-2"), TextScope::All),
        "Base"
    );
    assert_eq!(
        subtree_text(h.surface.store(), h.find("version-timeline-role-1"), TextScope::All),
        "Target"
    );

    // Web SSR HTML emits tablist, aria-current, and revision labels.
    let ssr = WebBackend::new().render_html(h.surface.store());
    assert!(ssr.contains("role=\"tablist\""), "missing tablist in SSR: {ssr}");
    assert!(ssr.contains("v2.0"), "missing stop label in SSR: {ssr}");
    assert!(ssr.contains("Comparing"), "missing compare header in SSR: {ssr}");

    // Dark + RTL mount and empty-state render cleanly.
    let dark_h = UiHarness::new(|| {
        TimelineApp::builder()
            .dark(true)
            .rtl(true)
            .sel_cb(Arc::new(Mutex::new(Vec::new())))
            .cmp_cb(Arc::new(Mutex::new(Vec::new())))
            .build()
    });
    assert!(dark_h.maybe_find("version-timeline-rail").is_some());

    let empty_h = UiHarness::new(|| {
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                VersionTimeline(test_id: "tl-empty", stops: Vec::<RevisionStop>::new())
            }
        }
    });
    assert!(empty_h.maybe_find("version-timeline-empty").is_some());
    assert!(empty_h.maybe_find("version-timeline-compare").is_none());
}

#[test]
fn version_timeline_reactively_updates_stop_status_and_href_without_key_change() {
    use std::cell::Cell;
    use std::rc::Rc;

    let handle_slot: Rc<Cell<Option<nativeview_ui::VersionTimelineHandle>>> = Rc::new(Cell::new(None));
    let cap = Rc::clone(&handle_slot);

    let mut h = UiHarness::new(move || {
        let handle = use_version_timeline(vec![
            RevisionStop::new("rev-a", "v1", "2024-01-01").with_status(RevisionStatus::Historical),
            RevisionStop::new("rev-b", "v2", "2025-01-01").with_status(RevisionStatus::Active),
        ]);
        cap.set(Some(handle));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                VersionTimeline(test_id: "tl-dyn", handle: handle)
            }
        }
    });

    let handle = handle_slot.get().expect("handle captured");
    let stop0 = h.find("version-timeline-stop-0");
    assert!(h.surface.store().try_row::<LinkTable>(stop0).is_none());
    assert_eq!(
        h.surface.store().try_row::<Visual>(stop0).unwrap().border_style(),
        BorderStyle::Solid
    );

    // 1. Add href + change status on same stop key "rev-a" -> nv.link attaches & border turns Dashed.
    h.surface.run_in_runtime(|| {
        handle.set_stops(vec![
            RevisionStop::new("rev-a", "v1", "2024-01-01")
                .with_status(RevisionStatus::Upcoming)
                .with_href("/docs/v1"),
            RevisionStop::new("rev-b", "v2", "2025-01-01").with_status(RevisionStatus::Active),
        ]);
    });
    h.render();
    let stop0 = h.find("version-timeline-stop-0");
    assert_eq!(
        h.surface.store().try_row::<LinkTable>(stop0).expect("link added").href(),
        "/docs/v1"
    );
    assert_eq!(
        h.surface.store().try_row::<Visual>(stop0).unwrap().border_style(),
        BorderStyle::Dashed
    );

    // 2. Replace href on same stop key -> nv.link updates in place.
    h.surface.run_in_runtime(|| {
        handle.set_stops(vec![
            RevisionStop::new("rev-a", "v1", "2024-01-01")
                .with_status(RevisionStatus::Unknown)
                .with_href("/docs/v1-updated"),
            RevisionStop::new("rev-b", "v2", "2025-01-01").with_status(RevisionStatus::Active),
        ]);
    });
    h.render();
    let stop0 = h.find("version-timeline-stop-0");
    assert_eq!(
        h.surface.store().try_row::<LinkTable>(stop0).expect("link updated").href(),
        "/docs/v1-updated"
    );
    assert_eq!(
        h.surface.store().try_row::<Visual>(stop0).unwrap().border_style(),
        BorderStyle::Dotted
    );

    // 3. Remove href on same stop key -> nv.link detaches cleanly.
    h.surface.run_in_runtime(|| {
        handle.set_stops(vec![
            RevisionStop::new("rev-a", "v1", "2024-01-01").with_status(RevisionStatus::Historical),
            RevisionStop::new("rev-b", "v2", "2025-01-01").with_status(RevisionStatus::Active),
        ]);
    });
    h.render();
    let stop0 = h.find("version-timeline-stop-0");
    let stop1 = h.find("version-timeline-stop-1");
    assert!(h.surface.store().try_row::<LinkTable>(stop0).is_none(), "link must detach when href removed");

    // 4. Mounted selection updates preserve existing stop nodes (no For re-mount / stop Vec clone)
    // and transition aria-current cleanly.
    h.surface.run_in_runtime(|| {
        assert!(handle.apply(VersionTimelineAction::Select(0)));
    });
    h.render();
    assert_eq!(h.find("version-timeline-stop-0"), stop0);
    assert_eq!(h.find("version-timeline-stop-1"), stop1);
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(stop0)
            .and_then(|a| a.current()),
        Some(AriaCurrent::Date)
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(stop1)
            .and_then(|a| a.current()),
        None
    );
}

#[test]
fn version_timeline_unchanged_stop_zero_allocs_on_selection_change() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_reactive::LocalSignal;
    use nativeview_tables::TestIdExt;
    use nativeview_ui::components::version_timeline::stop::render_stop_node;
    use nativeview_view::{AnyView, OptProp, ReactiveSurface};
    #[cfg(feature = "web-html")]
    use nativeview_web_html::HtmlDataAttrs;

    let handle_slot: Rc<Cell<Option<nativeview_ui::VersionTimelineHandle>>> = Rc::new(Cell::new(None));
    let cap = Rc::clone(&handle_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let stops = sample_stops();
        let unchanged = stops[2].clone();
        let handle = use_version_timeline(stops);
        cap.set(Some(handle));
        let entry_sig = LocalSignal::new((2usize, unchanged)).read_only();
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(render_stop_node(
                handle,
                entry_sig,
                OptProp::<LayoutDirection>::default().into_copy(),
                |_| {},
                |_, _, _| {},
            )))
            .build()
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).unwrap();

    let stop2 = surface
        .store()
        .find_by_test_id("version-timeline-stop-2")
        .expect("mounted stop 2");
    #[cfg(feature = "web-html")]
    assert!(
        surface.store().has::<HtmlDataAttrs>(stop2),
        "web-html data-* attributes must be attached to mounted stop"
    );
    let _ = stop2;

    let handle = handle_slot.get().expect("handle captured");
    // Warm up one selection transition between stops 1 -> 0 (leaving stop 2 untouched).
    surface.run_in_runtime(|| {
        assert!(handle.apply(VersionTimelineAction::Select(0)));
    });
    surface.commit_to(FrameId(2), &mut backend).unwrap();

    // Moving selection 0 -> 1 leaves stop 2's visual/data state unchanged -> strictly 0 allocs.
    let ((), allocs) = count_allocs(|| {
        surface.run_in_runtime(|| {
            assert!(handle.apply(VersionTimelineAction::Select(1)));
        });
        surface.commit_to(FrameId(3), &mut backend).unwrap();
    });
    assert_eq!(
        allocs, 0,
        "unchanged mounted stop must allocate 0 bytes on selection change (including web-html data attrs)"
    );
}
