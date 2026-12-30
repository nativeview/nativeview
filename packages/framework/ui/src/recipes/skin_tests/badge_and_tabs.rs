//! `Badge` with a leading element and the floating pill of `TabList`, mounted.

use crate::components::BadgeVariant;
use crate::theme::Theme;

#[test]
fn badge_leading_glass_and_tabs_on_reselect_floating_pill_behavior() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_abi::{EventBatchBuf, FrameId, KeyEventInput, SurfaceId, TimestampUs};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_tables::TestIdExt;
    use nativeview_tables::tables::{BoxShadows, CornerRadiusMode, Layout, Visual};
    use nativeview_view::{AnyView, Node, ReactiveSurface, view};

    use crate::{Badge, TabList, TabListVariant, TabTrigger, TabsRoot, ThemeProvider};

    let reselected: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let changed: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let reselected_cb = Rc::clone(&reselected);
    let changed_cb = Rc::clone(&changed);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let rcb = Rc::clone(&reselected_cb);
        let ccb = Rc::clone(&changed_cb);
        view! {
            ThemeProvider(theme: Theme::DARK) {
                Node {
                    Badge(test_id: "badge-plain", label: "Plain", variant: BadgeVariant::Neutral)
                    Badge(
                        test_id: "badge-glass",
                        label: "Live",
                        variant: BadgeVariant::Glass,
                        leading: AnyView::new(Node::new().test_id("badge-dot")),
                    )
                    TabsRoot(
                        default_value: "home",
                        id_prefix: "fp",
                        has_panels: false,
                        on_change: move |v: String| ccb.borrow_mut().push(v),
                        on_reselect: move |v: String| rcb.borrow_mut().push(v),
                    ) {
                        TabList(test_id: "fp-list", variant: TabListVariant::FloatingPill) {
                            TabTrigger(value: "home") { Text("Home") }
                            TabTrigger(value: "feed") { Text("Feed") }
                            TabTrigger(value: "locked", disabled: true) { Text("Locked") }
                        }
                    }
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("frame 1");

    // 1. Badge: leading=None adds zero extra nodes; leading=Some renders before label; Glass is translucent.
    let plain = surface
        .store()
        .find_by_test_id("badge-plain")
        .expect("badge-plain");
    assert_eq!(surface.store().children(plain).len(), 1);
    let glass = surface
        .store()
        .find_by_test_id("badge-glass")
        .expect("badge-glass");
    let glass_kids = surface.store().children(glass);
    assert_eq!(glass_kids.len(), 2);
    assert_eq!(
        glass_kids[0],
        surface
            .store()
            .find_by_test_id("badge-dot")
            .expect("badge-dot")
    );
    let glass_bg = surface
        .store()
        .try_row::<Visual>(glass)
        .expect("glass vis")
        .background();
    assert!(
        glass_bg.a() > 0 && glass_bg.a() < 255,
        "Glass badge background must be translucent"
    );

    // 2. FloatingPill TabList + concentric inner active pill TabTrigger.
    let list_id = surface.store().find_by_test_id("fp-list").expect("fp-list");
    let list_vis = surface
        .store()
        .try_row::<Visual>(list_id)
        .expect("list vis");
    let list_lay = surface
        .store()
        .try_row::<Layout>(list_id)
        .expect("list lay");
    assert!(
        list_vis.border_radius() >= 999.0,
        "FloatingPill list must be rounded-full"
    );
    assert!(
        (list_lay.padding_top().value() - 6.0).abs() < 0.5,
        "FloatingPill p-1.5 padding"
    );
    assert!(
        surface
            .store()
            .resource::<BoxShadows>(list_vis.box_shadows())
            .and_then(|s| s.get(0))
            .is_some_and(|sh| sh.inset),
        "FloatingPill list must carry subtle inset highlight"
    );

    let home_id = surface
        .store()
        .find_by_test_id("fp-tab-home")
        .expect("home");
    let feed_id = surface
        .store()
        .find_by_test_id("fp-tab-feed")
        .expect("feed");
    let home_vis = surface
        .store()
        .try_row::<Visual>(home_id)
        .expect("home vis");
    assert_eq!(home_vis.corner_radius_mode(), CornerRadiusMode::Concentric);
    assert!(
        home_vis.background().a() > 0,
        "selected FloatingPill trigger has translucent pill fill"
    );

    // 3. Re-activating the active tab (press, Enter, Space) fires `on_reselect` without `on_change`.
    let mut b1 = EventBatchBuf::new();
    b1.push_press(SurfaceId::ROOT, home_id, TimestampUs(10), 4.0, 4.0);
    b1.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        home_id,
        TimestampUs(20),
        "Enter",
    ));
    b1.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        home_id,
        TimestampUs(30),
        " ",
    ));
    assert!(surface.dispatch_events(b1.as_validated()));
    surface
        .commit_to(FrameId(2), &mut headless)
        .expect("frame 2");
    assert_eq!(*reselected.borrow(), vec!["home", "home", "home"]);
    assert!(changed.borrow().is_empty());

    // 4. `Home` while already on first tab must NOT fire `on_reselect`; `ArrowRight` changes tab without `on_reselect`.
    let mut b2 = EventBatchBuf::new();
    b2.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        home_id,
        TimestampUs(40),
        "Home",
    ));
    b2.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        home_id,
        TimestampUs(50),
        "ArrowRight",
    ));
    assert!(surface.dispatch_events(b2.as_validated()));
    surface
        .commit_to(FrameId(3), &mut headless)
        .expect("frame 3");
    assert_eq!(*reselected.borrow(), vec!["home", "home", "home"]);
    assert_eq!(*changed.borrow(), vec!["feed"]);

    // 5. Clicking newly-active "feed" fires `on_reselect("feed")`.
    let mut b3 = EventBatchBuf::new();
    b3.push_press(SurfaceId::ROOT, feed_id, TimestampUs(60), 4.0, 4.0);
    assert!(surface.dispatch_events(b3.as_validated()));
    surface
        .commit_to(FrameId(4), &mut headless)
        .expect("frame 4");
    assert_eq!(*reselected.borrow(), vec!["home", "home", "home", "feed"]);
    assert_eq!(*changed.borrow(), vec!["feed"]);
}
