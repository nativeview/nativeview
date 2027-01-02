//! Headers, tabs, spines, their labels for screen readers, and where the focus goes.

use std::borrow::Cow;

use nativeview_backend_web::WebBackend;

use super::*;

pub(super) fn html(d: &Dock) -> String {
    WebBackend::new().render_html(d.h.surface.store())
}

#[test]
fn tabs_panels_and_dividers_say_what_they_are() {
    let mut tree = two();
    tree.set_split_ratio(DockSplitId(1), 0.3);
    let mut d = Dock::new(tree);
    let page = html(&d);
    for part in [
        "aria-controls=\"d-panel-2-0\"",
        "aria-labelledby=\"d-tab-2-0\"",
        "aria-label=\"Dock group 2 panels\"",
        "aria-label=\"Resize horizontal dock split\"",
        "aria-controls=\"d-group-1\"",
        "aria-valuetext=\"30%\"",
        "aria-label=\"Close B\"",
    ] {
        assert!(page.contains(part), "{part} is missing");
    }
    let (tab, close) = (d.h.find("d-tab-2-0"), d.h.find("d-close-2-0"));
    let store = d.h.surface.store();
    assert_ne!(store.parent(close), Some(tab), "a button in a tab cannot be reached");
    assert!(store.try_row::<Interaction>(d.h.find("d-tablist-2")).is_some_and(|i| i.roving_focus_group()));

    let tab_index = |d: &Dock, tid: &str| {
        d.h.surface.store().try_row::<Interaction>(d.h.find(tid)).and_then(|i| i.tab_index())
    };
    assert!(d.key("d-tab-2-0", "ArrowRight"));
    assert_eq!((tab_index(&d, "d-tab-2-0"), tab_index(&d, "d-tab-2-1")), (Some(-1), Some(0)));
    assert!(d.wants_focus("d-tab-2-1"));
    assert_eq!(d.take_actions(), [DockAction::Activated { group: DockGroupId(2), panel: id("c") }]);
    assert!(d.key("d-tab-2-1", "ArrowRight"), "round to the first");
    assert_eq!(d.run(|dock| dock.active_panel(DockGroupId(2))), Some(id("b")));
    assert!(d.key("d-tab-2-0", "End"));
    assert!(d.key("d-tab-2-1", "Home"));
    assert_eq!(d.run(|dock| dock.active_panel(DockGroupId(2))), Some(id("b")));

    let mut rtl = Dock::with(
        split(LEFT, 0.5, group(&["a"]), group(&["b", "c", "e"])),
        Options { rtl: true, ..Options::default() },
    );
    assert!(rtl.key("d-tab-2-0", "ArrowLeft"));
    assert_eq!(rtl.run(|dock| dock.active_panel(DockGroupId(2))), Some(id("c")));
}

#[test]
fn shift_with_an_arrow_moves_a_tab_within_its_row() {
    let mut d = Dock::new(group(&["a", "b", "c"]));
    assert!(d.key_with("d-tab-1-0", "ArrowRight", SHIFT));
    assert!(d.wants_focus("d-tab-1-1"));
    let order = |d: &mut Dock| {
        d.run(|dock| ["a", "b", "c"].map(|panel| dock.find_panel(&id(panel)).expect("docked").1))
    };
    assert_eq!(order(&mut d), [1, 0, 2]);
    assert_eq!(d.take_actions(), [DockAction::Reordered { group: DockGroupId(1), from: 0, to: 1 }]);
    assert!(d.key_with("d-tab-1-1", "ArrowRight", SHIFT));
    assert!(d.key_with("d-tab-1-2", "ArrowRight", SHIFT));
    assert_eq!(order(&mut d), [2, 0, 1], "the end is the end");
    assert_eq!(d.run(|dock| dock.active_panel(DockGroupId(1))), Some(id("a")));
}

#[test]
fn a_closed_tab_gives_the_focus_to_the_next_one() {
    let mut fixed = panel("a");
    fixed.closable = false;
    let mut d = Dock::new(split(LEFT, 0.5, DockTreeState::single(vec![fixed]), group(&["b", "c"])));
    assert!(d.h.maybe_find("d-close-1-0").is_none());
    assert!(d.key("d-tab-1-0", "Delete"));
    assert_eq!(d.run(|dock| dock.panel_count()), 3, "it stays");
    let ratio_rev = d.run(|dock| dock.ratio_rev_signal().peek());
    d.press("d-close-2-1", 1);
    assert_eq!(d.take_actions(), [DockAction::Closed { panel: id("c") }]);
    assert_eq!(d.run(|dock| dock.ratio_rev_signal().peek()), ratio_rev);
    assert!(d.wants_focus("d-tab-2-0"));
    assert!(d.key_with("d-tab-2-0", "w", EventFlags::from_modifiers(false, true, false, false, false)));
    assert!(d.wants_focus("d-tab-1-0"));
    d.assert_rect("d-panel-1-0", [0.0, d.header(), WIDTH, HEIGHT - d.header()]);
    for part in ["d-maximize-1", "d-collapse-1", "d-divider-1"] {
        assert!(d.h.maybe_find(part).is_none(), "{part} has no use for one group");
    }
}

#[test]
fn a_group_folds_to_a_spine_and_opens_again_from_it() {
    let mut d = Dock::new(split(DOWN, 0.5, group(&["a", "b"]), group(&["c"])));
    d.press("d-collapse-1", 1);
    assert!(d.wants_focus("d-spine-1"));
    assert!(!d.visible_text().contains("BODY:a"));
    assert!(d.visible_text().contains("A · B"), "{}", d.visible_text());
    assert!(html(&d).contains("aria-label=\"Expand dock group: A · B\""));
    d.assert_rect("d-group-1", [0.0, 0.0, WIDTH, SPINE]);
    assert!(d.key("d-spine-1", "Enter"));
    assert!(d.wants_focus("d-tab-1-0"));
    d.assert_rect("d-panel-1-0", [0.0, d.header(), WIDTH, 300.0 - d.header()]);
    let fold = |collapsed| DockAction::Collapsed { group: DockGroupId(1), collapsed };
    assert_eq!(d.take_actions(), [fold(true), fold(false)]);
    assert!(d.mounts.borrow().values().all(|&mounts| mounts == 1));
}

#[test]
fn a_maximized_group_hides_the_others_without_unmounting_them() {
    let mut d = Dock::new(two());
    d.press("d-maximize-2", 1);
    assert_eq!(d.take_actions(), [DockAction::Maximized { group: Some(DockGroupId(2)) }]);
    d.assert_rect("d-panel-2-0", [0.0, d.header(), WIDTH, HEIGHT - d.header()]);
    assert_eq!((d.rect("d-panel-1-0"), d.rect("d-group-1"), d.rect("d-divider-1")), (None, None, None));
    assert!(html(&d).contains("aria-label=\"Restore dock group\""));
    assert!(d.h.maybe_find("d-collapse-2").is_none());
    d.press("d-maximize-2", 1);
    assert!(d.rect("d-panel-1-0").is_some());
    assert!(d.mounts.borrow().values().all(|&mounts| mounts == 1));
}

#[test]
fn header_modes_and_labels_of_the_app() {
    let labels = DockLabels {
        group_label_prefix: Cow::Borrowed("Bereich"),
        group_label_suffix: Cow::Borrowed(""),
        close_panel_prefix: Cow::Borrowed("Schließen:"),
        maximize_aria_label: Cow::Borrowed("Bereich vergrößern"),
        restore_aria_label: Cow::Borrowed("Bereich verkleinern"),
        collapse_aria_label: Cow::Borrowed("Bereich einklappen"),
        expand_aria_label: Cow::Borrowed("Bereich ausklappen"),
        collapsed_value_prefix: Cow::Borrowed("Eingeklappt"),
        resize_horizontal_label: Cow::Borrowed("Breite ändern"),
        resize_vertical_label: Cow::Borrowed("Höhe ändern"),
        drop_left_label: Cow::Borrowed("Links"),
        drop_right_label: Cow::Borrowed("Rechts"),
        drop_top_label: Cow::Borrowed("Oben"),
        drop_bottom_label: Cow::Borrowed("Unten"),
        drop_center_label: Cow::Borrowed("Als Tab"),
        drop_swap_label: Cow::Borrowed("Tauschen"),
        drop_left_edge_label: Cow::Borrowed("Ganz links"),
        drop_right_edge_label: Cow::Borrowed("Ganz rechts"),
        drop_top_edge_label: Cow::Borrowed("Ganz oben"),
        drop_bottom_edge_label: Cow::Borrowed("Ganz unten"),
    };
    let options = |header_mode| Options { header_mode, labels: labels.clone(), ..Options::default() };
    let tree = || split(LEFT, 0.5, group(&["a"]), split(DOWN, 0.5, group(&["b", "c"]), group(&["e"])));

    let mut d = Dock::with(tree(), options(DockHeaderMode::Tabs));
    let mut page = html(&d);
    d.press("d-collapse-1", 1);
    page += &html(&d);
    d.press("d-maximize-2", 1);
    page += &html(&d);
    d.press("d-maximize-2", 1);
    d.press("d-spine-1", 1);
    for zone in ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Tab"] {
        d.key("d-tab-2-0", " ");
        // As far as it goes: to the edge of the dock.
        for _ in 0..8 {
            d.key("d-tab-2-0", zone);
            page += &html(&d);
        }
        d.key("d-tab-2-0", "Escape");
    }
    for word in [
        "\"Bereich 2\"", "Schließen: B", "Bereich vergrößern", "Bereich verkleinern", "Bereich einklappen",
        "Bereich ausklappen: A", "Eingeklappt: A", "Breite ändern", "Höhe ändern", "Links", "Rechts", "Oben", "Unten",
        "Als Tab", "Tauschen", "Ganz links", "Ganz rechts", "Ganz oben", "Ganz unten",
    ] {
        assert!(page.contains(word), "{word} is missing");
    }
    for word in ["Dock ", "Resize", "Close", "Collapse", "Expand", "Maximize", "Restore"] {
        assert!(!page.contains(word), "{word} is not translated");
    }

    let mut d = Dock::with(tree(), options(DockHeaderMode::SingleTitle));
    assert!(d.h.maybe_find("d-tablist-2").is_none());
    assert!(html(&d).contains("role=\"region\""));
    assert!(d.run(|dock| dock.select_tab(DockGroupId(2), 1)));
    assert!(subtree_text(d.h.surface.store(), d.h.find("d-title-2"), TextScope::Visible).contains('C'));
    assert!(d.key("d-title-2", " "), "a title is lifted like a tab");
    assert!(d.key("d-title-2", "Enter"));
    assert_eq!(d.run(|dock| dock.find_panel(&id("c"))), Some((DockGroupId(1), 1)));

    let d = Dock::with(tree(), options(DockHeaderMode::Hidden));
    assert_eq!(d.rect("d-group-1"), None);
    d.assert_rect("d-panel-1-0", [0.0, 0.0, 500.0, HEIGHT]);
}

#[test]
fn keys_that_are_not_for_the_dock_go_on() {
    let mut d = Dock::new(two());
    for flags in [EventFlags::COMPOSING, EventFlags::from_modifiers(true, false, false, false, false)] {
        assert!(!d.key_with("d-tab-2-0", "ArrowRight", flags));
        assert!(!d.key_with("d-tab-2-0", " ", flags));
    }
    assert!(!d.key("d-tab-2-0", "x"));
    assert!(!d.key("d-tab-2-0", "Tab"));
    assert_eq!(d.take_actions(), []);
}

#[test]
fn unmeasured_zero_area_dock_hides_parts_until_first_layout() {
    let h = UiHarness::new(|| {
        let dock = use_dock_state(two());
        let layout = DockLayout::builder()
            .dock(dock)
            .test_id("d")
            .render_panel(|panel: String| AnyView::new(Node::new().child(Text(panel))))
            .build();
        ThemeProvider::builder().children(AnyView::new(layout)).build()
    });
    for tid in ["d-group-1", "d-group-2", "d-divider-1", "d-panel-1-0", "d-panel-2-0"] {
        let layout = h.surface.store().try_row::<Layout>(h.find(tid)).expect("layout");
        assert_eq!(layout.display(), Display::None, "{tid} should be Display::None before layout");
    }
}
