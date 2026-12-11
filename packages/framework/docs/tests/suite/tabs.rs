//! [`TabView`]: Enter / Space select the focused tab, tabs and panel reference each other through
//! `aria-controls` / `aria-labelledby`, and the underline indicator sits inside the tab.

use nativeview_docs::{TabIndicator, TabItem, TabView};
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::Layout;
use nativeview_view::Text;

use crate::common::DocsHarness;

const TABS: [&str; 3] = ["t-tab-overview", "t-tab-usage", "t-tab-api"];

fn mount(indicator: TabIndicator, panels: bool) -> DocsHarness {
    DocsHarness::mount_view(move || {
        let items = ["Overview", "Usage", "API"].into_iter().enumerate().map(|(i, l)| TabItem::new(i, l)).collect();
        let tabs = TabView::bound("t", "Sections", items, LocalSignal::new(0usize)).indicator(indicator);
        if panels { tabs.panels(|i: &usize| Text(format!("panel {i}"))).build() } else { tabs.build() }
    })
}

fn selected(h: &DocsHarness) -> Vec<bool> {
    TABS.iter().map(|t| h.aria_selected(h.find(t)) == Some(true)).collect()
}

fn key(h: &mut DocsHarness, tab: &str, key: &str) {
    h.keydown(tab, key, false, false, false, false);
}

#[test]
fn enter_and_space_select_the_focused_tab_not_the_current_one() {
    let mut h = mount(TabIndicator::Segment, true);
    assert_eq!(selected(&h), [true, false, false]);
    key(&mut h, "t-tab-usage", "Enter");
    assert_eq!(selected(&h), [false, true, false]);
    assert_eq!(h.text_of("t-panel"), "panel 1");
    key(&mut h, "t-tab-api", " ");
    assert_eq!(selected(&h), [false, false, true]);
    key(&mut h, "t-tab-overview", "Space");
    assert_eq!(selected(&h), [true, false, false]);
    // Arrow keys still move relative to the selected tab, wrapping at the ends.
    key(&mut h, "t-tab-overview", "ArrowLeft");
    assert_eq!(selected(&h), [false, false, true]);
    assert_eq!(h.text_of("t-panel"), "panel 2");
}

#[test]
fn tabs_and_panel_reference_each_other() {
    let mut h = mount(TabIndicator::Segment, true);
    for tab in TABS {
        let id = h.find(tab);
        assert_eq!(h.raw_str(id, "id").as_deref(), Some(tab), "tab DOM id");
        assert_eq!(h.raw_str(id, "aria-controls").as_deref(), Some("t-panel"));
    }
    let panel = h.find("t-panel");
    assert_eq!(h.raw_str(panel, "id").as_deref(), Some("t-panel"));
    assert_eq!(h.raw_str(panel, "aria-labelledby").as_deref(), Some("t-tab-overview"));
    h.press("t-tab-api");
    assert_eq!(h.raw_str(h.find("t-panel"), "aria-labelledby").as_deref(), Some("t-tab-api"));

    let h = mount(TabIndicator::Segment, false);
    assert_eq!(h.raw_str(h.find("t-tab-usage"), "aria-controls"), None, "no panel, no aria-controls");
}

#[test]
fn underline_indicator_sits_on_the_selected_tab_bottom_edge() {
    let mut h = mount(TabIndicator::Underline, false);
    let underline = |h: &DocsHarness, tab: &str| {
        let store = h.surface.store();
        store.children(h.find(tab)).iter().find_map(|&c| {
            let l = store.try_row::<Layout>(c)?;
            (l.height().value() == 2.0).then(|| l.inset_bottom())
        })
    };
    let bottom = underline(&h, "t-tab-overview").expect("selected tab draws the underline");
    assert!(bottom.is_points() && bottom.value() == 0.0, "inside the tab, never below it: {bottom:?}");
    assert!(underline(&h, "t-tab-usage").is_none());
    h.press("t-tab-usage");
    assert!(underline(&h, "t-tab-overview").is_none());
    assert_eq!(underline(&h, "t-tab-usage").map(|b| b.value()), Some(0.0));
}
