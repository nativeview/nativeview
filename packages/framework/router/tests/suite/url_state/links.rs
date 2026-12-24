//! Links as anchors, and links to and from other apps.

use super::*;

#[test]
fn a_link_is_an_anchor_with_the_whole_address_and_knows_the_current_page() {
    let nav: Slot<Navigator<App>> = Rc::default();
    let n = Rc::clone(&nav);
    let mut surface = ReactiveSurface::new(SID, move || {
        let n = Rc::clone(&n);
        let adapter = WebHistoryAdapter::new("/base", MemoryHistoryBackend::new("/base/projects/7"));
        RouterProvider::new(App::Home, |route: &App| match route {
            App::Project { .. } => AnyView::new(Outlet::nested(nested, |_page: &Page| {
                Node::new()
                    .child(Link::new(Page::Document { name: "a b".parse().unwrap(), side: Some("x&y".into()), selected: None }, Text("in")).test_id("inner"))
                    .child(Link::new(Page::Overview, Text("here")).test_id("here"))
            })),
            other => AnyView::new(Text(format!("{other:?}"))),
        })
        .with_history(adapter)
        .child(nativeview_view::LazyChildren::new(move || {
            n.borrow_mut().replace(use_router::<App>());
            Node::new()
                .child(Link::new(App::Home, Text("Home")).test_id("home"))
                .child(Link::new(doc("a b"), Text("Doc")).test_id("doc"))
                .child(Outlet::new())
        }))
    });
    let _ = surface.reconcile(FrameId(1));
    let href = |s: &ReactiveSurface, id: &str| {
        let node = s.store().find_by_test_id(id).unwrap();
        s.store().try_row::<nativeview_linking::Link>(node).unwrap().href().to_owned()
    };
    let current = |s: &ReactiveSurface, id: &str| {
        let node = s.store().find_by_test_id(id).unwrap();
        let row = s.store().try_row::<Accessibility>(node).unwrap();
        assert_eq!(row.label(), "", "the content of a link is its name");
        row.current()
    };
    assert_eq!(href(&surface, "home"), "/base/");
    assert_eq!(href(&surface, "inner"), "/base/projects/7/documents/a%20b?side=x%26y");
    assert_eq!(current(&surface, "here"), Some(AriaCurrent::Page));
    assert_eq!(current(&surface, "home"), None);
    // A link to a page stays current whatever is selected there.
    let nav = nav.borrow().unwrap();
    surface.runtime().run(|| nav.open_link("/base/projects/7/documents/a%20b?selected=4").unwrap());
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(current(&surface, "doc"), Some(AriaCurrent::Page));
}

#[test]
fn links_lead_to_the_place_they_were_taken_from_on_every_host() {
    let route = App::Project { id: 7, page: Page::Document { name: "ä/?&=#%".parse().unwrap(), side: Some("日本 %2F".into()), selected: Some(2) } };
    let configs = [
        None,
        Some(DeepLinkConfig::new().with_scheme("tool").with_scheme_host("app")),
        Some(DeepLinkConfig::new().with_scheme("tool")),
        Some(DeepLinkConfig::new().with_universal_host("tool.example.com").with_base_prefix("/w")),
    ];
    let expected_start = ["/projects/7/", "tool://app/projects/7/", "tool:///projects/7/", "https://tool.example.com/w/projects/7/"];
    for (config, start) in configs.into_iter().zip(expected_start) {
        let nav: Slot<Navigator<App>> = Rc::default();
        let (n, first) = (Rc::clone(&nav), route.clone());
        let mut surface = ReactiveSurface::new(SID, move || {
            let n = Rc::clone(&n);
            let provider = RouterProvider::new(first.clone(), move |_: &App| {
                n.borrow_mut().replace(use_router::<App>());
                Text("x")
            });
            match &config {
                Some(config) => provider.with_deep_links(config.clone()),
                None => provider,
            }
        });
        let _ = surface.reconcile(FrameId(1));
        let nav = nav.borrow().unwrap();
        surface.runtime().run(|| {
            let link = nav.current_link();
            assert!(link.starts_with(start), "{link}");
            nav.push(App::Home).unwrap();
            assert_eq!(nav.open_link(&link).unwrap().route, route, "{link}");
            assert!(matches!(nav.open_link("https://elsewhere.example/projects/1"), Err(OpenLinkError::Link(_))));
            assert_eq!(nav.current_route(), route);
        });
    }
}

#[test]
fn the_style_of_a_link_follows_its_signals() {
    let wide: Slot<Signal<bool>> = Rc::default();
    let w = Rc::clone(&wide);
    let mut surface = ReactiveSurface::new(SID, move || {
        let on = Signal::new(false);
        w.borrow_mut().replace(on);
        RouterProvider::new(App::Home, |_: &App| Text("home")).child(nativeview_view::LazyChildren::new(move || {
            Link::new(App::Home, Text("Home"))
                .test_id("home")
                .style(move || nativeview_style::TypedStyle::new().opacity(if on.get() { 1.0 } else { 0.5 }))
        }))
    });
    let opacity = |s: &ReactiveSurface| {
        let node = s.store().find_by_test_id("home").unwrap();
        s.store().try_row::<nativeview_tables::tables::Visual>(node).unwrap().opacity()
    };
    let _ = surface.reconcile(FrameId(1));
    assert_eq!(opacity(&surface), 0.5);
    let wide = wide.borrow().unwrap();
    surface.runtime().run(|| wide.set(true));
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(opacity(&surface), 1.0);
}

#[test]
fn a_link_inside_of_a_frame_follows_the_state_of_the_frame() {
    define_routes! {
        enum Outer {
            #[route("/list/*page")]
            List { #[query] filter: Option<u32>, #[nest] page: Inner },
        }
    }
    define_routes! {
        enum Inner {
            #[route("/")]
            All,
            #[route("/item")]
            Item,
        }
    }
    let nav: Slot<Navigator<Outer>> = Rc::default();
    let n = Rc::clone(&nav);
    let mut surface = ReactiveSurface::new(SID, move || {
        let n = Rc::clone(&n);
        RouterProvider::new(Outer::List { filter: Some(1), page: Inner::All }, move |_: &Outer| {
            n.borrow_mut().replace(use_router::<Outer>());
            Outlet::nested(
                |route: &mut Outer| match route {
                    Outer::List { page, .. } => Some(page),
                },
                |_: &Inner| Link::new(Inner::Item, Text("item")).test_id("item"),
            )
        })
    });
    let nav = {
        let _ = surface.reconcile(FrameId(1));
        nav.borrow().unwrap()
    };
    for (frame, filter) in [(2, 1), (4, 2)] {
        surface.runtime().run(|| nav.replace(Outer::List { filter: Some(filter), page: Inner::All }).unwrap());
        let _ = surface.reconcile(FrameId(frame));
        let node = surface.store().find_by_test_id("item").unwrap();
        let href = surface.store().try_row::<nativeview_linking::Link>(node).unwrap().href().to_owned();
        assert_eq!(href, format!("/list/item?filter={filter}"), "the address a click leads to");
    }
}

#[test]
fn links_that_are_tabs_say_which_one_is_open() {
    let mut surface = ReactiveSurface::new(SID, || {
        let open = App::Project { id: 7, page: Page::Document { name: "a".parse().unwrap(), side: Some("notes".into()), selected: None } };
        let tab = open.clone();
        let other = App::Project { id: 7, page: Page::Document { name: "a".parse().unwrap(), side: Some("search".into()), selected: None } };
        RouterProvider::new(open, |_: &App| Text("x")).child(nativeview_view::LazyChildren::new(move || {
            Node::new()
                .child(Link::new(doc("a"), Text("page")).test_id("page"))
                .child(Link::new(doc("a"), Text("details")).exact(true).test_id("details"))
                .child(Link::new(tab.clone(), Text("notes")).exact(true).test_id("notes"))
                .child(Link::new(other.clone(), Text("other")).test_id("other"))
        }))
    });
    let _ = surface.reconcile(FrameId(1));
    let current = |id| {
        let node = surface.store().find_by_test_id(id).unwrap();
        surface.store().try_row::<Accessibility>(node).unwrap().current().is_some()
    };
    assert_eq!((current("page"), current("details"), current("notes")), (true, false, true));
    assert!(!current("other"), "what the link says is not in the address");
}
