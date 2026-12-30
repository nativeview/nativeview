//! A bar and its pages, for people who read from right to left.

use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_interop::traits::{Locale, TraitOverrides};
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{Direction, FlexDirection, Layout};
use nativeview_view::{IntoAnyView, TraitScope};

use super::*;

/// Tabs in a window of this width. The app can say the direction itself, too.
fn tabs(width: f32, language: &'static str, own: Option<LayoutDirection>) -> ReactiveSurface {
    let mut s = ReactiveSurface::new(SID, move || {
        let tabs = vec![TabSpec::new(0, "feed", Page::Feed), TabSpec::new(1, "inbox", Page::Inbox).badge(3)];
        let bar = TopTabNavigator::<i32, Page>::new()
            .icon(|_| Node::new())
            .adaptation(TabBarAdaptation::SidebarAdaptable { breakpoint_px: 700. });
        let style = move || own.map_or_else(TypedStyle::new, |own| TypedStyle::new().direction(own));
        let app = Node::new().test_id("app").style(style).child(Tabs::new(tabs, 0, |_| Node::new()).child(bar));
        TraitScope::new(TraitOverrides::new().with::<Locale>(Locale::new(language)), app.into_any_view())
    });
    s.reconcile(FrameId(1));
    layout(&mut s, "nv-tabs", width);
    s.reconcile(FrameId(2));
    s
}

/// The order of all parts comes from one direction, and nothing turns it round a second time.
#[test]
fn the_direction_of_the_language_holds_for_the_bar_and_its_pages() {
    for width in [400., 900.] {
        for (language, own, expected) in [
            ("en", None, Direction::Ltr),
            ("ar", None, Direction::Rtl),
            ("ar", Some(LayoutDirection::Rtl), Direction::Rtl),
            // What is around it says something else, as when an app shows a sample in another language.
            ("en", Some(LayoutDirection::Rtl), Direction::Ltr),
            ("ar", Some(LayoutDirection::Ltr), Direction::Rtl),
        ] {
            let case = format!("{width} {language} {own:?}");
            let s = tabs(width, language, own);
            let row = |id: &str| {
                let row = s.store().row::<Layout>(mounted_node(&s, id));
                (row.direction(), row.flex_direction())
            };
            let (is_sidebar, (direction, order)) = (width > 700., row("nv-tabs"));
            assert_eq!(direction, expected, "{case}");
            assert_eq!(order, if is_sidebar { FlexDirection::Row } else { FlexDirection::Column }, "{case}");
            for id in ["nv-tab-list", "nv-tab-1"] {
                let (direction, order) = row(id);
                assert_eq!(direction, Direction::Inherit, "{case} {id}");
                assert_ne!(order, FlexDirection::RowReverse, "{case} {id}");
            }
        }
    }
}

/// A drawer that stays open and its page share the window, on every side and in every direction.
#[test]
fn a_page_stands_beside_the_drawer_that_stays_open() {
    for (edge, language, own, is_at_the_right) in [
        (DrawerEdge::Leading, "en", None, false),
        (DrawerEdge::Trailing, "en", None, true),
        (DrawerEdge::Leading, "ar", None, true),
        (DrawerEdge::Trailing, "ar", None, false),
        (DrawerEdge::Leading, "ar", Some(LayoutDirection::Rtl), true),
        (DrawerEdge::Trailing, "ar", Some(LayoutDirection::Rtl), false),
        (DrawerEdge::Leading, "en", Some(LayoutDirection::Rtl), false),
        (DrawerEdge::Trailing, "en", Some(LayoutDirection::Rtl), true),
        (DrawerEdge::Leading, "ar", Some(LayoutDirection::Ltr), true),
    ] {
        let mut s = ReactiveSurface::new(SID, move || {
            let style = TypedStyle::new().width_pct(100.).height_pct(100.);
            let drawer = DrawerNavigator::new(Text("Panel"), Text("Page"))
                .edge(edge)
                .drawer_type(DrawerType::Permanent)
                .drawer_width_px(260.);
            let app = Node::new().style(own.map_or(style.clone(), |own| style.direction(own))).child(drawer);
            TraitScope::new(TraitOverrides::new().with::<Locale>(Locale::new(language)), app.into_any_view())
        });
        let mut screen = HeadlessBackend::new();
        screen.set_viewport(SID, Viewport { width: 920., height: 600., scale_factor: 1. });
        s.commit_to(FrameId(1), &mut screen).expect("a frame");
        layout(&mut s, "nv-drawer", 920.);
        s.commit_to(FrameId(2), &mut screen).expect("a frame");
        let place = |id: &str| {
            let rect = screen.layout_of(mounted_node(&s, id)).expect("a place on the screen");
            (rect.x, rect.width)
        };
        let expected = if is_at_the_right { ((660., 260.), (0., 660.)) } else { ((0., 260.), (260., 660.)) };
        let places = (place("nv-drawer-panel"), place("nv-drawer-content"));
        assert_eq!(places, expected, "{edge:?} {language} {own:?}");
    }
}

/// Beside a page, a sidebar takes what it needs, and in a small window less than that.
#[test]
fn a_sidebar_leaves_room_for_the_page() {
    for (width, expected) in [(700., 210.), (744., 223.2), (900., 260.), (1600., 260.)] {
        let mut s = tabs(width, "en", None);
        let mut screen = HeadlessBackend::new();
        screen.set_viewport(SID, Viewport { width, height: 600., scale_factor: 1. });
        s.commit_to(FrameId(3), &mut screen).expect("a frame");
        let page = screen.layout_of(mounted_node(&s, "nv-tab-panel")).expect("a place on the screen");
        assert!((page.x - expected).abs() < 1. && (page.width - (width - expected)).abs() < 1., "{width}: {page:?}");
    }
}

/// The viewport reported to a child is its resting rectangle. The transform
/// accounts only for the part of the trip that remains.
#[test]
fn the_drawer_layout_anchor_and_slide_agree_on_every_frame() {
    use nativeview_tables::tables::Transform;
    for edge in [DrawerEdge::Leading, DrawerEdge::Trailing] {
        for rtl in [false, true] {
            for kind in [DrawerType::Front, DrawerType::Back, DrawerType::Slide] {
                let slot = Rc::new(Cell::new(None));
                let out = slot.clone();
                let mut s = ReactiveSurface::new(SID, move || {
                    DrawerNavigator::new(LazyChildren::new(move || {
                        out.set(try_use_drawer());
                        Text("Panel")
                    }), Text("Content"))
                        .drawer_width_px(300.)
                        .drawer_type(kind)
                        .edge(edge)
                        .rtl(rtl)
                });
                let mut screen = HeadlessBackend::new();
                screen.set_viewport(SID, Viewport { width: 400., height: 640., scale_factor: 1. });
                s.commit_to(FrameId(1), &mut screen).expect("mount");
                layout(&mut s, "nv-drawer", 400.);
                s.commit_to(FrameId(2), &mut screen).expect("measure");
                let drawer = slot.get().expect("drawer");
                let panel = mounted_node(&s, "nv-drawer-panel");
                let right = (edge == DrawerEdge::Trailing) ^ rtl;
                let anchor = if right { 100. } else { 0. };
                let mut frames = [0; 2];
                for frame in 3..123 {
                    if frame == 3 { assert!(s.run_in_runtime(|| drawer.open())); }
                    if frame == 63 { assert!(s.run_in_runtime(|| drawer.close())); }
                    s.tick(frame * 16);
                    s.commit_to(FrameId(frame), &mut screen).expect("frame");
                    let fraction = s.run_in_runtime(|| drawer.progress());
                    if fraction == 0. { continue }
                    if fraction < 1. { frames[usize::from(frame >= 63)] += 1; }
                    let rect = screen.layout_of(panel).expect("visible panel");
                    let dx = s.store().try_row::<Transform>(panel).map_or(0., |r| r.translate_x());
                    let expected = match kind {
                        DrawerType::Back => anchor,
                        _ if right => 400. - 300. * fraction,
                        _ => 300. * (fraction - 1.),
                    };
                    assert!((rect.x + dx - expected).abs() < 0.001, "{edge:?} rtl={rtl} {kind:?}");
                    assert_eq!(rect.x, anchor, "{edge:?} rtl={rtl} {kind:?}");
                    if fraction == 1. { assert_eq!(dx, 0.); }
                }
                assert!(frames.iter().all(|n| *n > 1), "{frames:?}");
                assert!(!s.run_in_runtime(|| drawer.is_open()));
            }
        }
    }
}
