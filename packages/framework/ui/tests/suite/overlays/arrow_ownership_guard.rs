//! Dogfood guard for TV D-Pad arrow-key ownership (`ArrowAxes::of_ancestors`) built on `view!` +
//! [`common::UiHarness`] (zero Dioxus).
//!
//! Renders every arrow-interactive `nativeview-ui` widget (`Tabs`, `RadioGroup`, `Slider`,
//! `RangeSlider`, `SplitPane`, `BottomSheet`, `VirtualList`, `DropdownMenu`, `Select`, `Combobox`,
//! `DatePicker`) and asserts that:
//! 1. Each widget's rendered ARIA (`role`, `aria-orientation`, `aria-expanded`, `data-nv-spatial-nav`)
//!    maps via [`ArrowOwner::of`] / [`ArrowAxes::of_ancestors`] to the exact arrow axes the widget
//!    needs for TV D-Pad navigation without dead-ending form columns.
//! 2. Every arrow key the widget reacts to on its primary axis is owned by its rendered ARIA.

use crate::common;

use common::UiHarness;
use nativeview_backend_web::{ArrowAxes, ArrowOwner, ArrowOwnerFacts, WebTableRegistry};
use nativeview_i18n::CalendarDate;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::{NodeId, NodeStore, MAX_TREE_DEPTH};
use nativeview_tables::tables::Accessibility;
use nativeview_ui::{
    AriaConfig, BottomSheet, Col, Combobox, DatePicker, DropdownMenu, ListOption, MenuItem,
    Orientation, RadioGroup, RangeSlider, Select, SheetDetent, Slider, SplitBound, SplitPane,
    TabList, TabPanel, TabTrigger, TabsRoot, Theme, ThemeProvider, VirtualList,
};
use nativeview_view::{table_fn, view, AnyView, Text};
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};

/// Reads the `data-nv-spatial-nav` attribute on `id` if attached via [`HtmlDataAttrs`].
fn spatial_nav_attr(store: &NodeStore, id: NodeId) -> Option<String> {
    let res = store.try_row::<HtmlDataAttrs>(id)?.entries();
    let list = store.resource::<DataAttrList>(res)?;
    list.iter()
        .find(|(k, _)| *k == "nv-spatial-nav" || *k == "data-nv-spatial-nav")
        .map(|(_, v)| v.to_owned())
}

/// Computes [`ArrowAxes::of_ancestors`] from `target` up to `NodeId::ROOT` using the exact same
/// rendered tag and ARIA/attribute inputs that the Web keydown listener gathers into [`ArrowOwnerFacts`].
fn owned_arrows_of(store: &NodeStore, target: NodeId) -> ArrowAxes {
    let registry = WebTableRegistry::new();
    let mut owners = Vec::new();
    let mut cur = Some(target);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(id) = cur else {
            break;
        };
        let tag = registry.resolve_tag(store, id).0.to_ascii_uppercase();
        let a11y = store.try_row::<Accessibility>(id);
        let role = a11y.and_then(|a| a.role()).map(|r| r.as_aria_str());
        let orientation = a11y.and_then(|a| a.orientation()).map(|o| o.as_aria_str());
        let expanded = a11y.and_then(|a| a.expanded()).map(|e| e.as_aria_str());
        let spatial_nav = spatial_nav_attr(store, id);

        if role.is_some() || spatial_nav.is_some() || matches!(tag.as_str(), "SELECT" | "INPUT") {
            let facts = ArrowOwnerFacts {
                tag: &tag,
                input_type: "",
                role,
                orientation,
                expanded,
                list_box: false,
                spatial_nav: spatial_nav.as_deref(),
            };
            owners.push(ArrowOwner::of(&facts));
        }
        let next = store.parent(id);
        if next == Some(id) {
            break;
        }
        cur = next;
    }
    ArrowAxes::of_ancestors(owners)
}

fn owns_key(axes: ArrowAxes, key: &str) -> bool {
    match key {
        "ArrowLeft" | "ArrowRight" => axes.owns_horizontal(),
        "ArrowUp" | "ArrowDown" => axes.owns_vertical(),
        _ => false,
    }
}

#[test]
fn tabs_horizontal_and_vertical_arrows_match_rendered_aria_ownership() {
    let mut h = UiHarness::new(|| {
        let h_val = Signal::new("a".to_owned());
        let v_val = Signal::new("x".to_owned());
        view! {
            ThemeProvider(theme: Theme::DARK) {
                Col {
                    TabsRoot(
                        orientation: Orientation::Horizontal,
                        value: move || Some(h_val.get()),
                        on_change: move |v: String| h_val.set(v),
                        id_prefix: "ht",
                    ) {
                        TabList {
                            TabTrigger(value: "a") { Text("A") }
                            TabTrigger(value: "b") { Text("B") }
                        }
                        TabPanel(value: "a") { Text("PA") }
                        TabPanel(value: "b") { Text("PB") }
                    }
                    Text(move || h_val.get(), test_id: "ht-out")

                    TabsRoot(
                        orientation: Orientation::Vertical,
                        value: move || Some(v_val.get()),
                        on_change: move |v: String| v_val.set(v),
                        id_prefix: "vt",
                    ) {
                        TabList {
                            TabTrigger(value: "x") { Text("X") }
                            TabTrigger(value: "y") { Text("Y") }
                        }
                        TabPanel(value: "x") { Text("PX") }
                        TabPanel(value: "y") { Text("PY") }
                    }
                    Text(move || v_val.get(), test_id: "vt-out")
                }
            }
        }
    });

    let h_axes = owned_arrows_of(h.surface.store(), h.find("ht-tab-a"));
    assert_eq!(h_axes, ArrowAxes::HORIZONTAL);
    h.keydown("ht-tab-a", "ArrowRight", false);
    assert_eq!(h.text_of("ht-out"), "b");
    assert!(owns_key(h_axes, "ArrowRight"));
    // Unowned perpendicular arrow must not switch horizontal tabs.
    h.keydown("ht-tab-b", "ArrowDown", false);
    assert_eq!(h.text_of("ht-out"), "b");

    let v_axes = owned_arrows_of(h.surface.store(), h.find("vt-tab-x"));
    assert_eq!(v_axes, ArrowAxes::VERTICAL);
    h.keydown("vt-tab-x", "ArrowDown", false);
    assert_eq!(h.text_of("vt-out"), "y");
    assert!(owns_key(v_axes, "ArrowDown"));
    h.keydown("vt-tab-y", "ArrowRight", false);
    assert_eq!(h.text_of("vt-out"), "y");
}

#[test]
fn radio_group_slider_and_range_slider_own_their_axis_arrows() {
    let mut h = UiHarness::new(|| {
        let radio_h = Signal::new("a".to_owned());
        let radio_v = Signal::new("a".to_owned());
        let slider_h = Signal::new(5.0f64);
        let slider_v = Signal::new(5.0f64);
        let range = LocalSignal::new((20.0f64, 80.0f64));
        let opts = vec![ListOption::new("a", "A"), ListOption::new("b", "B")];

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    RadioGroup(
                        test_id: "rg-h",
                        orientation: Orientation::Horizontal,
                        options: opts.clone(),
                        value: move || Some(radio_h.get()),
                        on_change: move |v: String| radio_h.set(v),
                    )
                    Text(move || radio_h.get(), test_id: "rg-h-out")

                    RadioGroup(
                        test_id: "rg-v",
                        orientation: Orientation::Vertical,
                        options: opts,
                        value: move || Some(radio_v.get()),
                        on_change: move |v: String| radio_v.set(v),
                    )
                    Text(move || radio_v.get(), test_id: "rg-v-out")

                    Slider(
                        test_id: "sl-h",
                        orientation: Orientation::Horizontal,
                        value: slider_h,
                        min: 0.0,
                        max: 10.0,
                        step: 1.0,
                        on_change: move |v: f64| slider_h.set(v),
                    )
                    Text(move || slider_h.get().to_string(), test_id: "sl-h-out")

                    Slider(
                        test_id: "sl-v",
                        orientation: Orientation::Vertical,
                        value: slider_v,
                        min: 0.0,
                        max: 10.0,
                        step: 1.0,
                        on_change: move |v: f64| slider_v.set(v),
                    )
                    Text(move || slider_v.get().to_string(), test_id: "sl-v-out")

                    RangeSlider(
                        test_id: "rsl",
                        low: move || range.get().0,
                        high: move || range.get().1,
                        step: 10.0,
                        on_change: move |r: (f64, f64)| range.set(r),
                    )
                    Text(move || format!("{}-{}", range.get().0, range.get().1), test_id: "rsl-out")
                }
            }
        }
    });

    // RadioGroup horizontal / vertical
    let rg_h_axes = owned_arrows_of(h.surface.store(), h.find("rg-h-a"));
    assert_eq!(rg_h_axes, ArrowAxes::BOTH, "radio role owns both axes via ancestor union");
    h.keydown("rg-h-a", "ArrowRight", false);
    assert_eq!(h.text_of("rg-h-out"), "b");
    assert!(owns_key(rg_h_axes, "ArrowRight"));

    let rg_v_axes = owned_arrows_of(h.surface.store(), h.find("rg-v-a"));
    assert_eq!(rg_v_axes, ArrowAxes::BOTH);
    h.keydown("rg-v-a", "ArrowDown", false);
    assert_eq!(h.text_of("rg-v-out"), "b");
    assert!(owns_key(rg_v_axes, "ArrowDown"));

    // Slider horizontal / vertical
    let sl_h_axes = owned_arrows_of(h.surface.store(), h.find("sl-h-track"));
    assert_eq!(sl_h_axes, ArrowAxes::HORIZONTAL);
    h.keydown("sl-h-track", "ArrowRight", false);
    assert_eq!(h.text_of("sl-h-out"), "6");
    assert!(owns_key(sl_h_axes, "ArrowRight"));

    let sl_v_axes = owned_arrows_of(h.surface.store(), h.find("sl-v-track"));
    assert_eq!(sl_v_axes, ArrowAxes::VERTICAL);
    h.keydown("sl-v-track", "ArrowUp", false);
    assert_eq!(h.text_of("sl-v-out"), "6");
    assert!(owns_key(sl_v_axes, "ArrowUp"));

    // RangeSlider thumbs
    let rsl_axes = owned_arrows_of(h.surface.store(), h.find("rsl-low"));
    assert_eq!(rsl_axes, ArrowAxes::HORIZONTAL);
    h.keydown("rsl-low", "ArrowRight", false);
    assert_eq!(h.text_of("rsl-out"), "30-80");
    assert!(owns_key(rsl_axes, "ArrowRight"));
}

#[test]
fn split_pane_bottom_sheet_virtual_list_and_dropdown_own_their_arrows() {
    let mut h = UiHarness::new(|| {
        let sp_h = Signal::new(0.5f32);
        let sp_v = Signal::new(0.5f32);
        let sheet_detent = Signal::new("0.50".to_owned());
        let vl_sel = Signal::new(0u32);
        let dd_open = Signal::new(true);
        let dd_sel = Signal::new(String::new());
        let menu_items = vec![MenuItem::new("one", "One"), MenuItem::new("two", "Two")];

        view! {
            ThemeProvider(theme: Theme::DARK) {
                Col {
                    SplitPane(
                        test_id: "sph",
                        orientation: Orientation::Horizontal,
                        container_size: 406.0,
                        divider_size: 6.0,
                        initial_ratio: 0.5,
                        min_primary: SplitBound::Pixels(80.0),
                        max_primary: SplitBound::Pixels(320.0),
                        min_secondary: SplitBound::Pixels(80.0),
                        keyboard_step_px: 40.0,
                        on_change: move |r: f32| sp_h.set(r),
                        primary: AnyView::new(Text("L")),
                        secondary: AnyView::new(Text("R")),
                    )
                    Text(move || format!("{:.2}", sp_h.get()), test_id: "sph-out")

                    SplitPane(
                        test_id: "spv",
                        orientation: Orientation::Vertical,
                        container_size: 406.0,
                        divider_size: 6.0,
                        initial_ratio: 0.5,
                        min_primary: SplitBound::Pixels(80.0),
                        max_primary: SplitBound::Pixels(320.0),
                        min_secondary: SplitBound::Pixels(80.0),
                        keyboard_step_px: 40.0,
                        on_change: move |r: f32| sp_v.set(r),
                        primary: AnyView::new(Text("T")),
                        secondary: AnyView::new(Text("B")),
                    )
                    Text(move || format!("{:.2}", sp_v.get()), test_id: "spv-out")

                    BottomSheet(
                        test_id: "bs",
                        open: true,
                        title: "Detents",
                        viewport_height: 600.0,
                        initial_detent: 1usize,
                        on_detent_change: move |d: SheetDetent| {
                            sheet_detent.set(format!("{:.2}", d.fraction()));
                        },
                    ) {
                        Text("Body")
                    }
                    Text(move || sheet_detent.get(), test_id: "bs-out")

                    VirtualList(
                        test_id: "vl",
                        item_count: 10usize,
                        fixed_item_size: 32.0f32,
                        viewport_override: 160.0f32,
                        selected_index: move || Some(vl_sel.get() as usize),
                        aria: AriaConfig::listbox("Items"),
                        on_select: move |idx: usize| vl_sel.set(idx as u32),
                        render_item: move |idx: usize| AnyView::new(Text(format!("Row {idx}")).test_id(format!("vl-row-{idx}"))),
                    )
                    Text(move || vl_sel.get().to_string(), test_id: "vl-out")

                    DropdownMenu(
                        test_id: "dd",
                        open: dd_open,
                        trigger_label: "Menu",
                        items: menu_items,
                        on_open_change: move |v: bool| dd_open.set(v),
                        on_select: move |id: String| dd_sel.set(id),
                    )
                }
            }
        }
    });

    // Horizontal SplitPane has a vertical separator divider -> owns HORIZONTAL arrows.
    let sph_axes = owned_arrows_of(h.surface.store(), h.find("sph-divider"));
    assert_eq!(sph_axes, ArrowAxes::HORIZONTAL);
    h.keydown("sph-divider", "ArrowRight", false);
    assert_ne!(h.text_of("sph-out"), "0.50");
    assert!(owns_key(sph_axes, "ArrowRight"));

    // Vertical SplitPane has a horizontal separator divider -> owns VERTICAL arrows.
    let spv_axes = owned_arrows_of(h.surface.store(), h.find("spv-divider"));
    assert_eq!(spv_axes, ArrowAxes::VERTICAL);
    h.keydown("spv-divider", "ArrowDown", false);
    assert_ne!(h.text_of("spv-out"), "0.50");
    assert!(owns_key(spv_axes, "ArrowDown"));

    // BottomSheet drag handle -> role=slider + aria-orientation=vertical -> owns VERTICAL arrows.
    let bs_axes = owned_arrows_of(h.surface.store(), h.find("bs-handle"));
    assert_eq!(bs_axes, ArrowAxes::VERTICAL);
    h.keydown("bs-handle", "ArrowUp", false);
    assert_ne!(h.text_of("bs-out"), "0.50");
    assert!(owns_key(bs_axes, "ArrowUp"));

    // VirtualList -> role=listbox + option -> owns VERTICAL arrows.
    let vl_axes = owned_arrows_of(h.surface.store(), h.find("vl"));
    assert_eq!(vl_axes, ArrowAxes::VERTICAL);
    let vl_row_axes = owned_arrows_of(h.surface.store(), h.find("vl-row-0"));
    assert_eq!(vl_row_axes, ArrowAxes::VERTICAL);
    h.keydown("vl", "ArrowDown", false);
    assert_eq!(h.text_of("vl-out"), "1");
    assert!(owns_key(vl_axes, "ArrowDown"));

    // DropdownMenu open menu -> role=menu -> owns VERTICAL arrows.
    let dd_axes = owned_arrows_of(h.surface.store(), h.find("dd-menu"));
    assert_eq!(dd_axes, ArrowAxes::VERTICAL);
    assert!(owns_key(dd_axes, "ArrowDown"));
}

#[test]
fn select_combobox_conditional_ownership_date_picker_grid_and_spatial_nav_boundary() {
    let mut h = UiHarness::new(|| {
        let sel_val = Signal::new("a".to_owned());
        let opts = vec![ListOption::new("a", "Alpha"), ListOption::new("b", "Beta")];
        let today = CalendarDate {
            year: 2026,
            month: 5,
            day: 15,
        };
        let off_mod = table_fn(|tx, node| {
            let attrs = DataAttrList::from_pairs(vec![("nv-spatial-nav".into(), "off".into())]);
            tx.edit::<HtmlDataAttrs>(node).entries(Some(&attrs));
        });
        let on_mod = table_fn(|tx, node| {
            let attrs = DataAttrList::from_pairs(vec![("nv-spatial-nav".into(), "on".into())]);
            tx.edit::<HtmlDataAttrs>(node).entries(Some(&attrs));
        });

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    Select(
                        test_id: "sel",
                        label: "Pick",
                        options: opts.clone(),
                        value: move || Some(sel_val.get()),
                        on_change: move |v: String| sel_val.set(v),
                    )
                    Combobox(
                        test_id: "cb",
                        label: "Search",
                        options: opts,
                    )
                    DatePicker(
                        test_id: "dp",
                        label: "Date",
                        today: today,
                        value: today,
                        default_open: true,
                    )
                    Node(with: off_mod) {
                        Node(test_id: "in-spatial-off") { Text("Off") }
                        Node(with: on_mod) {
                            Node(test_id: "in-spatial-on") { Text("On") }
                        }
                    }
                }
            }
        }
    });

    // Collapsed Select / Combobox: role=combobox with aria-expanded=false -> owns NONE so a form
    // column never dead-ends the D-Pad.
    assert_eq!(
        owned_arrows_of(h.surface.store(), h.find("sel-trigger")),
        ArrowAxes::NONE,
        "collapsed Select must own ArrowAxes::NONE"
    );
    assert_eq!(
        owned_arrows_of(h.surface.store(), h.find("cb-input")),
        ArrowAxes::NONE,
        "collapsed Combobox must own ArrowAxes::NONE"
    );

    // Open Select -> aria-expanded=true -> owns VERTICAL arrows!
    h.press("sel-trigger");
    assert_eq!(
        owned_arrows_of(h.surface.store(), h.find("sel-trigger")),
        ArrowAxes::VERTICAL,
        "open Select must own ArrowAxes::VERTICAL"
    );

    // Open Combobox -> aria-expanded=true -> owns VERTICAL arrows!
    h.press("cb-input");
    assert_eq!(
        owned_arrows_of(h.surface.store(), h.find("cb-input")),
        ArrowAxes::VERTICAL,
        "open Combobox must own ArrowAxes::VERTICAL"
    );

    // DatePicker calendar grid -> role=grid -> owns BOTH axes!
    let dp_grid = h.find("dp-grid");
    assert_eq!(owned_arrows_of(h.surface.store(), dp_grid), ArrowAxes::BOTH);
    assert_eq!(
        owned_arrows_of(h.surface.store(), h.find("dp-cell-2026-05-15")),
        ArrowAxes::BOTH
    );

    // `data-nv-spatial-nav="off"` / `"on"` ancestor boundaries.
    assert_eq!(
        owned_arrows_of(h.surface.store(), h.find("in-spatial-off")),
        ArrowAxes::BOTH
    );
    assert_eq!(
        owned_arrows_of(h.surface.store(), h.find("in-spatial-on")),
        ArrowAxes::NONE
    );
}
