//! Icons of tabs, in a bar and in a sidebar.

use nativeview_tables::tables::{Display, FlexDirection::{Column, Row}, Layout};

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
