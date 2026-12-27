//! Unit, zero-alloc, headless UI, mobile-compact, RTL, theme, and Web SSR tests for
//! `Pagination` and `FacetRail`.

use std::sync::{Arc, Mutex};

use nativeview_backend_web::WebBackend;
use nativeview_interop::traits::SizeClass;
use nativeview_linking::Link as LinkTable;
use nativeview_tables::tables::{Accessibility, AriaCurrent, AriaRole, AriaTriState};
use nativeview_test_support::count_allocs;
use nativeview_ui::{
    use_facet_rail, use_pagination, FacetGroup, FacetOption, FacetRail, FacetRailState, PageSlot,
    Pagination, PaginationState, Theme, ThemeProvider,
};
use nativeview_view::{component, view, View};

use crate::common::{subtree_text, TextScope, UiHarness};

fn sample_facet_groups() -> Vec<FacetGroup> {
    vec![
        FacetGroup::new(
            "category",
            "Category",
            vec![
                FacetOption::new("guides", "Guides", 42)
                    .with_selected(true)
                    .with_href("/catalog?category=guides"),
                FacetOption::new("api", "API Reference", 18).with_href("/catalog?category=api"),
                FacetOption::new("empty", "Empty Category", 0),
                FacetOption::new("selected-zero", "Pinned Zero", 0).with_selected(true),
            ],
        ),
        FacetGroup::new(
            "release",
            "Release",
            vec![
                FacetOption::new("v2", "v2.x", 30).with_selected(true),
                FacetOption::new("v1", "v1.x", 12),
            ],
        )
        .with_multi_select(false)
        .with_collapsed_by_default(true),
    ]
}

#[test]
fn pagination_state_ellipsis_windows_extreme_counts_and_zero_alloc() {
    // 0 items -> empty slots, disabled edges
    let zero = PaginationState::new(1, 20, Some(0));
    assert_eq!(zero.total_pages(), Some(0));
    assert!(!zero.has_prev && !zero.has_next);
    assert_eq!(zero.item_range(), None);
    assert!(zero.page_slots(1).is_empty());
    assert_eq!(zero.summary_text(), "No results");

    // 1 page
    let one = PaginationState::new(1, 20, Some(7));
    assert_eq!(one.total_pages(), Some(1));
    assert_eq!(one.page_slots(1), vec![PageSlot::Page(1)]);
    assert_eq!(one.item_range(), Some((1, 7)));
    assert_eq!(one.summary_text(), "Page 1 of 1");

    // 7 pages fits completely without ellipsis for sibling_count=1
    let seven = PaginationState::new(4, 10, Some(70));
    assert_eq!(
        seven.page_slots(1),
        (1..=7).map(PageSlot::Page).collect::<Vec<_>>()
    );

    // 100,000+ pages stays strictly bounded (<= 7 slots for sibling_count = 1)
    let start_win = PaginationState::new(2, 25, Some(2_500_000));
    assert_eq!(start_win.total_pages(), Some(100_000));
    assert_eq!(
        start_win.page_slots(1),
        vec![
            PageSlot::Page(1),
            PageSlot::Page(2),
            PageSlot::Page(3),
            PageSlot::Page(4),
            PageSlot::Page(5),
            PageSlot::Ellipsis,
            PageSlot::Page(100_000),
        ]
    );

    let mid_win = PaginationState::new(50_000, 25, Some(2_500_000));
    assert_eq!(
        mid_win.page_slots(1),
        vec![
            PageSlot::Page(1),
            PageSlot::Ellipsis,
            PageSlot::Page(49_999),
            PageSlot::Page(50_000),
            PageSlot::Page(50_001),
            PageSlot::Ellipsis,
            PageSlot::Page(100_000),
        ]
    );

    let end_win = PaginationState::new(99_999, 25, Some(2_500_000));
    assert_eq!(
        end_win.page_slots(1),
        vec![
            PageSlot::Page(1),
            PageSlot::Ellipsis,
            PageSlot::Page(99_996),
            PageSlot::Page(99_997),
            PageSlot::Page(99_998),
            PageSlot::Page(99_999),
            PageSlot::Page(100_000),
        ]
    );

    // Overflow safety at u64::MAX items
    let max_items = PaginationState::new(1, 25, Some(u64::MAX));
    assert!(max_items.total_pages().unwrap() > 100_000);
    assert!(max_items.page_slots(1).len() <= 7);

    // Unknown total (cursor-backed feed)
    let cursor = PaginationState::unbounded(5, 20, true);
    assert_eq!(cursor.total_pages(), None);
    assert!(cursor.has_prev && cursor.has_next);
    assert_eq!(cursor.summary_text(), "Page 5");
    assert_eq!(
        cursor.page_slots(1),
        vec![PageSlot::Page(1), PageSlot::Ellipsis, PageSlot::Page(5)]
    );

    // Zero-alloc stack slot generation
    let mut stack_buf = [PageSlot::Ellipsis; 16];
    let ((), allocs) = count_allocs(|| {
        let n = mid_win.write_page_slots(1, &mut stack_buf);
        assert_eq!(n, 7);
        assert_eq!(stack_buf[3], PageSlot::Page(50_000));
    });
    assert_eq!(allocs, 0, "pagination_write_page_slots must perform 0 allocs");
}

#[test]
fn facet_rail_state_zero_count_hiding_single_vs_multi_and_zero_alloc() {
    let mut state = FacetRailState::new(sample_facet_groups());
    assert!(state.hide_zero_counts());
    assert!(state.is_group_collapsed("release"));
    assert!(!state.is_group_collapsed("category"));

    // Zero-count unselected option is suppressed, while selected zero-count remains visible!
    let visible: Vec<&str> = state
        .visible_options("category")
        .map(|o| o.value.as_str())
        .collect();
    assert_eq!(visible, vec!["guides", "api", "selected-zero"]);

    // Zero-alloc pure lookup checks
    let ((), allocs) = count_allocs(|| {
        assert!(state.is_selected("category", "guides"));
        assert!(!state.is_selected("category", "api"));
        assert_eq!(state.active_count(), 3);
        assert_eq!(state.group_active_count("category"), 2);
        assert!(state.is_group_collapsed("release"));
        assert_eq!(state.visible_options("category").count(), 3);
    });
    assert_eq!(allocs, 0, "facet_rail_pure_lookups must perform 0 allocs");

    // Unselecting selected-zero now hides it automatically under hide_zero_counts
    assert_eq!(state.toggle("category", "selected-zero"), Some(false));
    assert_eq!(state.visible_options("category").count(), 2);

    // Single-select exclusivity in "release" group
    assert_eq!(state.toggle("release", "v1"), Some(true));
    assert!(state.is_selected("release", "v1"));
    assert!(!state.is_selected("release", "v2"));

    // Active chips & clear operations
    assert_eq!(state.active_chips().len(), 2);
    assert!(state.clear_group("category"));
    assert_eq!(state.group_active_count("category"), 0);
    assert_eq!(state.active_count(), 1);
    assert!(state.clear_all());
    assert_eq!(state.active_count(), 0);
    assert!(!state.clear_all());
}

#[test]
fn pagination_view_nav_semantics_links_mobile_summary_and_ssr() {
    let pages_visited = Arc::new(Mutex::new(Vec::<u64>::new()));
    let cb_log = Arc::clone(&pages_visited);

    #[component]
    fn PagerApp(dark: bool, cb_log: Arc<Mutex<Vec<u64>>>) -> impl View {
        let handle = use_pagination(PaginationState::new(1, 20, Some(240)));
        let theme = if dark { Theme::DARK } else { Theme::LIGHT };
        view! {
            ThemeProvider(theme: theme) {
                Pagination(
                    test_id: "pager",
                    handle: handle,
                    page_href: move |p: u64| format!("/catalog?page={p}"),
                    on_page_change: move |p: u64| cb_log.lock().unwrap().push(p),
                )
            }
        }
    }

    let mut h = UiHarness::new(move || PagerApp::builder().dark(false).cb_log(cb_log).build());

    // UiHarness defaults TraitStore SizeClass to Compact; initialize desktop size class first.
    let traits = h.traits.clone();
    let _ = h
        .surface
        .in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.render();

    // <nav aria-label="Pagination">
    let nav = h.find("pager");
    let nav_a11y = h.surface.store().try_row::<Accessibility>(nav).unwrap();
    assert_eq!(nav_a11y.role(), Some(AriaRole::Navigation));
    assert_eq!(nav_a11y.label(), "Pagination");

    // Page 1 carries aria-current="page" and nv.link href; Prev has no link when disabled.
    let p1 = h.find("pagination-page-1");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(p1)
            .and_then(|a| a.current()),
        Some(AriaCurrent::Page)
    );
    assert_eq!(
        h.surface.store().try_row::<LinkTable>(p1).unwrap().href(),
        "/catalog?page=1"
    );
    assert!(
        h.surface
            .store()
            .try_row::<LinkTable>(h.find("pagination-prev"))
            .is_none()
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<LinkTable>(h.find("pagination-next"))
            .unwrap()
            .href(),
        "/catalog?page=2"
    );

    // Click Next -> Page 2 becomes current and Prev acquires href="/catalog?page=1".
    h.press("pagination-next");
    assert_eq!(*pages_visited.lock().unwrap(), vec![2]);
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(h.find("pagination-page-2"))
            .and_then(|a| a.current()),
        Some(AriaCurrent::Page)
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<LinkTable>(h.find("pagination-prev"))
            .unwrap()
            .href(),
        "/catalog?page=1"
    );

    // Web SSR HTML emits <nav, aria-label="Pagination", and aria-current="page".
    let ssr = WebBackend::new().render_html(h.surface.store());
    assert!(ssr.contains("<nav"), "missing <nav> in SSR: {ssr}");
    assert!(ssr.contains("aria-label=\"Pagination\""), "missing nav label: {ssr}");
    assert!(ssr.contains("aria-current=\"page\""), "missing aria-current: {ssr}");

    // Compact mobile mode hides page strip and shows "Page 2 of 12".
    let traits = h.traits.clone();
    let _ = h.surface.in_root_scope(|| traits.set::<SizeClass>(SizeClass::Compact));
    h.render();
    assert!(h.maybe_find("pagination-pages").is_none());
    assert_eq!(
        subtree_text(h.surface.store(), h.find("pagination-summary"), TextScope::All),
        "Page 2 of 12"
    );
}

#[test]
fn facet_rail_view_toggles_chips_zero_count_mobile_drawer_and_ssr() {
    let toggles = Arc::new(Mutex::new(Vec::<(String, String, bool)>::new()));
    let clears = Arc::new(Mutex::new(0u32));
    let toggle_cb = Arc::clone(&toggles);
    let clear_cb = Arc::clone(&clears);

    #[component]
    fn FacetApp(
        toggle_cb: Arc<Mutex<Vec<(String, String, bool)>>>,
        clear_cb: Arc<Mutex<u32>>,
    ) -> impl View {
        let handle = use_facet_rail(sample_facet_groups());
        view! {
            ThemeProvider(theme: Theme::DARK) {
                FacetRail(
                    test_id: "facets",
                    handle: handle,
                    clear_all_href: "/catalog",
                    facet_href: move |(g, v, sel): (String, String, bool)| {
                        format!("/catalog?toggle={g}:{v}:{sel}")
                    },
                    on_toggle: move |ev| toggle_cb.lock().unwrap().push(ev),
                    on_clear_all: move |()| *clear_cb.lock().unwrap() += 1,
                )
            }
        }
    }

    let mut h = UiHarness::new(move || {
        FacetApp::builder()
            .toggle_cb(toggle_cb)
            .clear_cb(clear_cb)
            .build()
    });

    // UiHarness defaults TraitStore SizeClass to Compact; initialize desktop size class first.
    let traits = h.traits.clone();
    let _ = h
        .surface
        .in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.render();

    // Zero-count unselected option ("empty") is suppressed; selected zero-count remains visible.
    assert!(h.maybe_find("facet-option-category-empty").is_none());
    assert!(h.maybe_find("facet-option-category-selected-zero").is_some());

    // SSR href on explicit option and Clear all link.
    assert_eq!(
        h.surface
            .store()
            .try_row::<LinkTable>(h.find("facet-option-category-api"))
            .unwrap()
            .href(),
        "/catalog?category=api"
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<LinkTable>(h.find("facet-rail-clear-all"))
            .unwrap()
            .href(),
        "/catalog"
    );

    // Toggle multi-select option "api" -> becomes checked.
    h.press("facet-option-category-api");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(h.find("facet-option-category-api"))
            .and_then(|a| a.checked()),
        Some(AriaTriState::True)
    );
    assert_eq!(
        *toggles.lock().unwrap(),
        vec![("category".to_owned(), "api".to_owned(), true)]
    );

    // Collapsed-by-default "release" group expands on header press.
    assert!(h.maybe_find("facet-option-release-v1").is_none());
    h.press("facet-group-toggle-release");
    assert!(h.maybe_find("facet-option-release-v1").is_some());

    // Single-select radio toggles v1 on and clears v2.
    h.press("facet-option-release-v1");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(h.find("facet-option-release-v2"))
            .and_then(|a| a.checked()),
        Some(AriaTriState::False)
    );

    // One-click chip removal removes "api".
    h.press("facet-chip-remove-category-api");
    assert!(h.maybe_find("facet-chip-category-api").is_none());

    // Clear all removes remaining active chips.
    h.press("facet-rail-clear-all");
    assert_eq!(*clears.lock().unwrap(), 1);
    assert!(h.maybe_find("facet-rail-active-chips").is_none());

    // Web SSR HTML renders <aside>, counts, and labels cleanly.
    let ssr = WebBackend::new().render_html(h.surface.store());
    assert!(ssr.contains("<aside"), "missing <aside> in SSR: {ssr}");
    assert!(ssr.contains("API Reference"), "missing option label in SSR: {ssr}");
    assert!(ssr.contains("42"), "missing live count in SSR: {ssr}");

    // Mobile drawer disclosure collapses groups until tapped.
    let traits = h.traits.clone();
    let _ = h.surface.in_root_scope(|| traits.set::<SizeClass>(SizeClass::Compact));
    h.render();
    assert!(h.maybe_find("facet-rail-mobile-toggle").is_some());
    assert!(h.maybe_find("facet-rail-groups").is_none());
    h.press("facet-rail-mobile-toggle");
    assert!(h.maybe_find("facet-rail-groups").is_some());
}
