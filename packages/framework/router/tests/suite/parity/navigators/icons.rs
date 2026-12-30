//! Icons of tabs, in a bar and in a sidebar.

use nativeview_abi::ColorRgba;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::StyleRules;
use nativeview_tables::tables::{Display, FlexDirection::{Column, Row}, Layout, Responsive, Visual};
use nativeview_test_support::text::{TextScope, subtree_text};

use super::*;

/// Three tabs in a window of this width, with an icon each if they have some.
fn with_icons(width: f32, bottom: bool, has_icons: bool) -> ReactiveSurface {
    let mut s = ReactiveSurface::new(SID, move || {
        let tabs = vec![
            TabSpec::new(0, "feed", Page::Feed),
            TabSpec::new(1, "inbox", Page::Inbox).badge(3),
            TabSpec::new(2, "detail", Page::Detail),
        ];
        let mut bar = TopTabNavigator::<i32, Page>::new()
            .adaptation(TabBarAdaptation::SidebarAdaptable { breakpoint_px: 700. });
        if bottom {
            bar = bar.bottom();
        }
        if has_icons {
            bar = bar.icon(|tab| Node::new().test_id(format!("icon-{tab}")));
        }
        Tabs::new(tabs, 0, |_| Node::new()).child(bar)
    });
    s.reconcile(FrameId(1));
    layout(&mut s, "nv-tabs", width);
    s.reconcile(FrameId(2));
    s
}

#[test]
fn an_icon_stands_beside_the_name_and_above_it_at_the_bottom() {
    for (width, bottom, has_icons, direction, has_indicator) in [
        (400., false, false, Row, true),
        (400., false, true, Row, true),
        (400., true, false, Row, true),
        (400., true, true, Column, false),
        (900., true, true, Row, false),
        (900., false, false, Row, false),
    ] {
        let case = format!("{width} {bottom} {has_icons}");
        let s = with_icons(width, bottom, has_icons);
        let (store, tab) = (s.store(), mounted_node(&s, "nv-tab-1"));
        assert_eq!(store.row::<Layout>(tab).flex_direction(), direction, "{case}");
        let indicator = store.row::<Layout>(mounted_node(&s, "nv-tab-indicator"));
        assert_eq!(indicator.display() != Display::None, has_indicator, "{case}");
        // The icon belongs to its own tab, stands before the name, and says nothing.
        let icon = store.find_by_test_id("icon-1");
        assert_eq!(icon.is_some(), has_icons, "{case}");
        if let Some(icon) = icon {
            let around = store.parent(icon).expect("a place in the tab");
            assert_eq!(store.children(tab).first(), Some(&around), "{case}");
            assert!(store.row::<Accessibility>(around).hidden(), "{case}");
        }
        assert_eq!(store.row::<Accessibility>(tab).label(), "Inbox, 3", "{case}");
    }
}

/// The background that a tab gets below a pointer.
fn hovered(s: &ReactiveSurface, tab: &str) -> Option<ColorRgba> {
    let store = s.store();
    let rules = store.resource::<StyleRules>(store.try_row::<Responsive>(mounted_node(s, tab))?.style_rules())?;
    let hover = rules.iter().find(|rule| rule.predicate.self_mask == InteractionState::HOVER)?;
    hover.patch.get_prop(Visual::BACKGROUND).map(ColorRgba::from)
}

/// In a sidebar, the open tab is filled. A pointer on it does not take that away.
#[test]
fn the_open_tab_keeps_its_color_below_a_pointer() {
    let s = with_icons(900., false, true);
    let ground = |tab: &str| s.store().try_row::<Visual>(mounted_node(&s, tab)).map_or(0, |row| ColorRgba::from(row.background()).a);
    assert!(ground("nv-tab-0") > 0 && hovered(&s, "nv-tab-0").is_none());
    let other = hovered(&s, "nv-tab-1").expect("another one shows that it can be opened");
    assert!(ground("nv-tab-1") == 0 && other.a > 0 && other.a < 0x40, "a bar of any color shines through: {other:?}");
    // In a bar at the top, a line shows which one is open, and all of them answer to a pointer.
    let s = with_icons(400., false, true);
    assert!(hovered(&s, "nv-tab-0").is_some());
}

/// Above a name, there is no room for a count at its end. It is at the icon, and all tabs stay as high as each other.
#[test]
fn a_count_stands_at_the_icon_above_a_name() {
    for (width, bottom, has_icons) in [(400., true, true), (400., true, false), (400., false, true), (900., true, true)] {
        let s = with_icons(width, bottom, has_icons);
        let store = s.store();
        let tab = mounted_node(&s, "nv-tab-1");
        let inside = |node| subtree_text(store, node, TextScope::All);
        let parts = store.children(tab).iter().map(|part| inside(*part)).collect::<Vec<_>>();
        let expected: &[&str] = match (width < 700. && bottom, has_icons) {
            (true, true) => &["3", "inbox"],
            (_, true) => &["", "inbox", "3"],
            (_, false) => &["inbox", "3"],
        };
        let parts = parts.iter().map(|part| part.trim().to_lowercase()).collect::<Vec<_>>();
        assert_eq!(parts, expected, "{width} {bottom} {has_icons}");
        assert_eq!(store.row::<Accessibility>(tab).label(), "Inbox, 3");
    }
}
