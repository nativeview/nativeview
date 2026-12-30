//! What a page keeps free for the notch and the home indicator, with something beside it.

use nativeview_interop::traits::{Locale, SafeAreaInsets, TraitOverrides};
use nativeview_tables::tables::{Layout, TextContent};
use nativeview_view::{IntoAnyView, TextView, TraitScope, use_safe_area_insets};

use super::*;

/// A phone that is held sideways, with other numbers for each edge, and what is left of them.
const EDGES: (f32, f32, f32, f32) = (1., 2., 3., 4.);

/// Says what is left for whatever is there.
fn left_over() -> TextView {
    Text(|| {
        let left = use_safe_area_insets();
        [(left.top, "top"), (left.right, "right"), (left.bottom, "bottom"), (left.left, "left")]
            .into_iter()
            .filter_map(|(inset, edge)| (inset > 0.).then_some(edge))
            .collect::<Vec<_>>()
            .join(" ")
    })
}

/// An app in a window with these edges, once `shell` knows how wide it is.
fn app(language: &'static str, shell: &str, width: f32, view: impl Fn() -> nativeview_view::AnyView + 'static) -> ReactiveSurface {
    let (top, right, bottom, left) = EDGES;
    let mut s = ReactiveSurface::new(SID, move || {
        let traits = TraitOverrides::new()
            .with::<Locale>(Locale::new(language))
            .with::<SafeAreaInsets>(SafeAreaInsets::new(top, right, bottom, left));
        TraitScope::new(traits, view())
    });
    s.reconcile(FrameId(1));
    layout(&mut s, shell, width);
    s.reconcile(FrameId(2));
    s
}

fn says(s: &ReactiveSurface, id: &str) -> String {
    s.store().row::<TextContent>(mounted_node(s, id)).text().to_owned()
}

/// The room at each edge that a part of the shell leaves.
fn padding(s: &ReactiveSurface, node: nativeview_store::NodeId) -> (f32, f32, f32, f32) {
    let row = s.store().row::<Layout>(node);
    (row.padding_top().value(), row.padding_right().value(), row.padding_bottom().value(), row.padding_left().value())
}

#[test]
fn a_page_leaves_the_edges_to_the_bar_that_is_there() {
    for (width, language, is_bottom, left) in [
        (400., "en", true, "top right left"),
        (400., "en", false, "right bottom left"),
        (900., "en", true, "top right bottom"),
        (900., "en", false, "top right bottom"),
        (900., "ar", true, "top bottom left"),
    ] {
        let s = app(language, "nv-tabs", width, move || {
            let tabs = vec![TabSpec::new(0, "feed", Page::Feed), TabSpec::new(1, "inbox", Page::Inbox)];
            let bar = TopTabNavigator::<i32, Page>::new()
                .adaptation(TabBarAdaptation::SidebarAdaptable { breakpoint_px: 700. });
            let bar = if is_bottom { bar.bottom() } else { bar };
            Tabs::new(tabs, 0, |_| left_over().test_id("page")).child(bar).into_any_view()
        });
        let case = format!("{width} {language} {is_bottom}");
        assert_eq!(says(&s, "page"), left, "{case}");
        // The bar itself only goes to the edges where it is, so a sidebar leaves nothing free towards the page.
        let strip = s.store().children(mounted_node(&s, "nv-tabs"))[0];
        let (top, right, bottom, left) = padding(&s, strip);
        let own = 8.;
        let expected = match (width > 700., is_bottom, language) {
            (true, _, "en") => (own + 1., own, own + 3., own + 4.),
            (true, ..) => (own + 1., own + 2., own + 3., own),
            (_, true, _) => (0., 2., 3., 4.),
            _ => (1., 2., 0., 4.),
        };
        assert_eq!((top, right, bottom, left), expected, "{case}");
    }
}

/// While the keyboard is there, the bar can be away. Then the page reaches the edge.
#[test]
fn a_page_gets_the_edge_back_when_the_bar_goes_away() {
    use nativeview_interop::traits::KeyboardInsets;
    use nativeview_reactive::LocalSignal;
    let is_typing = Rc::new(Cell::new(None));
    let out = is_typing.clone();
    let mut s = app("en", "nv-tabs", 400., move || {
        let typing = LocalSignal::new(false);
        out.set(Some(typing));
        let tabs = vec![TabSpec::new(0, "feed", Page::Feed), TabSpec::new(1, "inbox", Page::Inbox)];
        let bar = TopTabNavigator::<i32, Page>::new().bottom().tab_bar_hide_on_keyboard(true);
        let traits = move || {
            let height = if typing.get() { 300. } else { 0. };
            TraitOverrides::new().with::<KeyboardInsets>(KeyboardInsets { height, ..KeyboardInsets::default() })
        };
        let tabs = Tabs::new(tabs, 0, |_| left_over().test_id("page")).child(bar);
        TraitScope::new(traits, tabs.into_any_view()).into_any_view()
    });
    let typing = is_typing.get().expect("a signal");
    for (frame, (is_typing, left)) in
        [(true, "top right bottom left"), (false, "top right left")].into_iter().enumerate()
    {
        s.run_in_runtime(|| typing.set(is_typing));
        s.reconcile(FrameId(3 + frame as u64));
        assert_eq!(says(&s, "page"), left);
    }
}

#[test]
fn a_page_leaves_one_side_to_the_drawer_that_stays_open() {
    for (kind, edge, language, left, room) in [
        (DrawerType::Permanent, DrawerEdge::Leading, "en", "top right bottom", (1., 0., 3., 4.)),
        (DrawerType::Permanent, DrawerEdge::Trailing, "en", "top bottom left", (1., 2., 3., 0.)),
        (DrawerType::Permanent, DrawerEdge::Leading, "ar", "top bottom left", (1., 2., 3., 0.)),
        (DrawerType::Front, DrawerEdge::Leading, "en", "top right bottom left", (1., 0., 3., 4.)),
        (DrawerType::Front, DrawerEdge::Trailing, "en", "top right bottom left", (1., 2., 3., 0.)),
    ] {
        let s = app(language, "nv-drawer", 920., move || {
            DrawerNavigator::new(Text("Panel"), left_over().test_id("page"))
                .edge(edge)
                .drawer_type(kind)
                .drawer_width_px(260.)
                .into_any_view()
        });
        assert_eq!(says(&s, "page"), left, "{kind:?} {edge:?} {language}");
        let panel = s.store().children(mounted_node(&s, "nv-drawer-panel"))[0];
        assert_eq!(padding(&s, panel), room, "{kind:?} {edge:?} {language}");
    }
}

/// Every column reaches the edges where nothing else stands.
#[test]
fn columns_share_the_edges_of_the_window() {
    let all = "top right bottom left";
    for (width, language, is_open, expected) in [
        (1400., "en", true, ["top bottom left", "top bottom", "top bottom", "top right bottom"]),
        (1400., "ar", true, ["top right bottom", "top bottom", "top bottom", "top bottom left"]),
        (1400., "en", false, ["top bottom left", "top bottom", "top right bottom", ""]),
        // The list and the details are beside each other, and the inspector lies over them.
        (800., "en", true, ["", "top bottom left", "top right bottom", "top right bottom"]),
        // One column at a time.
        (390., "en", false, ["", "", all, ""]),
    ] {
        let mut s = app(language, "columns", width, move || {
            NavigationSplitView::three_column(
                left_over().test_id("sidebar"),
                left_over().test_id("content"),
                LazyChildren::new(|| {
                    use_split_view().select_compact_column(SplitColumn::Detail);
                    left_over().test_id("detail")
                }),
            )
            .inspector(left_over().test_id("inspector"))
            .inspector_open(is_open)
            .test_id("columns")
            .into_any_view()
        });
        s.reconcile(FrameId(3));
        for (id, expected) in ["sidebar", "content", "detail", "inspector"].into_iter().zip(expected) {
            // What is not shown does not matter.
            if !expected.is_empty() {
                assert_eq!(says(&s, id), expected, "{width} {language} {is_open} {id}");
            }
        }
    }
}
