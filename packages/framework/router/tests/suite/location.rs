//! The address as state: which part of a route is the view (path) and which is its state (query,
//! fragment), nested routes, in-place edits, and history entries that share a view.

use nativeview_router::prelude::*;
use nativeview_router::{EntryState, HistoryMode, RouteEntry, Step};

define_routes! {
    pub enum App {
        #[route("/", title = "Home")]
        Home,
        #[route("/projects/:id/*page", title = "Project")]
        Project {
            id: u64,
            #[nest]
            page: Page,
        },
        #[route("/files/*path")]
        Files { path: Option<String> },
        #[route("/*path", title = "Not found")]
        NotFound { path: Option<String> },
    }
}

define_routes! {
    pub enum Page {
        #[route("/", title = "Overview")]
        Overview,
        #[route("/documents/:name", title = "Document")]
        Document {
            /// Fields can be documented.
            name: Segment,
            /// Also those with an attribute.
            #[query]
            side: Option<String>,
            #[query("sel")]
            selected: Vec<u32>,
            #[fragment]
            line: Option<u32>,
        },
        #[route("/*rest")]
        NotFound { rest: Option<String> },
    }
}

fn document(name: &str, side: Option<&str>, selected: &[u32]) -> App {
    App::Project {
        id: 7,
        page: Page::Document {
            name: name.parse().expect("valid test segment"),
            side: side.map(Into::into),
            selected: selected.to_vec(),
            line: None,
        },
    }
}

#[test]
fn nested_routes_round_trip_with_their_own_query_and_fragment() {
    for (uri, route) in [
        ("/projects/7", App::Project { id: 7, page: Page::Overview }),
        ("/projects/7/documents/a", document("a", None, &[])),
        ("/projects/7/documents/a?side=notes&sel=3&sel=5", document("a", Some("notes"), &[3, 5])),
        (
            "/projects/7/documents/a?sel=3#12",
            App::Project {
                id: 7,
                page: Page::Document { name: "a".parse().unwrap(), side: None, selected: vec![3], line: Some(12) },
            },
        ),
        ("/files", App::Files { path: None }),
        ("/files/a/b", App::Files { path: Some("a/b".into()) }),
        ("/projects/7/nope/x", App::Project { id: 7, page: Page::NotFound { rest: Some("nope/x".into()) } }),
        ("/nope", App::NotFound { path: Some("nope".into()) }),
        ("/projects/abc", App::NotFound { path: Some("projects/abc".into()) }),
    ] {
        assert_eq!(App::parse_uri(uri), Some(route.clone()), "parse {uri}");
        assert_eq!(route.to_path(), uri, "format {uri}");
    }
    assert_eq!(App::parse_uri("/projects/7/"), Some(App::Project { id: 7, page: Page::Overview }));
}

define_routes! {
    enum Defaults {
        #[route("/list")]
        List { #[query(default)] page: u32, #[query("s", default)] sort: String },
    }
}

#[test]
fn a_value_with_a_default_is_in_the_address_only_when_it_differs() {
    for (uri, page, sort, canonical) in [
        ("/list", 0, "", "/list"),
        ("/list?page=2&s=name", 2, "name", "/list?page=2&s=name"),
        ("/list?page=0", 0, "", "/list"),
        ("/list?page=x&s=a", 0, "a", "/list?s=a"),
    ] {
        let route = Defaults::List { page, sort: sort.into() };
        assert_eq!(Defaults::parse_uri(uri), Some(route.clone()), "{uri}");
        assert_eq!(route.to_path(), canonical);
    }
}

#[test]
fn special_characters_survive_every_part_of_a_nested_address() {
    for name in ["a/b", "ä ö", "100%", "?&=#", "+plus+", "日本 🚀", "%2F", "...", "\"<>'"] {
        let route = App::Project {
            id: 1,
            page: Page::Document {
                name: name.parse().expect("valid test segment"),
                side: Some(name.into()),
                selected: vec![],
                line: Some(4),
            },
        };
        let uri = route.to_path();
        assert!(uri.is_ascii(), "{uri}");
        assert_eq!(App::parse_uri(&uri), Some(route), "{uri}");
    }
}

#[test]
fn an_unreadable_optional_state_value_does_not_lose_the_page() {
    assert_eq!(
        App::parse_uri("/projects/7/documents/a?side=notes&sel=x&sel=4#nope"),
        Some(document("a", Some("notes"), &[4])),
    );
}

#[test]
fn the_path_is_the_view_and_query_and_fragment_are_its_state() {
    let base = document("a", None, &[]);
    assert_eq!(base.view_paths(), ["/projects/7", "/projects/7/documents/a"]);
    assert_eq!(document("a", Some("notes"), &[1, 2]).view_paths(), base.view_paths());
    assert_eq!(App::Project { id: 7, page: Page::Overview }.view_paths(), ["/projects/7", "/projects/7/"]);
    assert_eq!(App::Home.view_paths(), ["/"]);
}

#[test]
fn a_hand_written_route_uses_the_same_rule() {
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Raw(String);
    impl Routable for Raw {
        fn parse_path(path: &str, _query: &QueryParams) -> Option<Self> {
            Some(Self(path.into()))
        }
        fn to_path(&self) -> String {
            self.0.clone()
        }
    }
    assert_eq!(Raw("/a?x=1#z".into()).view_paths(), ["/a"]);
}

#[test]
fn entries_share_a_view_exactly_while_its_path_stays_the_same() {
    let mut r = RouterState::new(App::Home);
    let views = |e: &RouteEntry<App>| e.views.clone();
    let home = views(r.current());
    r.push(document("a", None, &[])).unwrap();
    let a = views(r.current());
    assert_eq!(a.len(), 2);
    assert_ne!(a[0], home[0]);

    // Selection as its own entry: a new entry of the same two views.
    let before = r.current().entry_id;
    r.push(document("a", None, &[3])).unwrap();
    assert_ne!(r.current().entry_id, before);
    assert_eq!(views(r.current()), a);

    // Another document: the project frame stays, the page is new.
    r.push(document("b", None, &[])).unwrap();
    let b = views(r.current());
    assert_eq!(b[0], a[0]);
    assert_ne!(b[1], a[1]);

    // Another project: everything is new.
    r.push(App::Project { id: 8, page: Page::Overview }).unwrap();
    assert_ne!(views(r.current())[0], a[0]);

    // Back finds the very same views.
    r.go(-2).unwrap();
    assert_eq!(views(r.current()), a);
}

#[test]
fn replacing_state_keeps_the_entry_and_replacing_the_view_makes_a_new_one() {
    let mut r = RouterState::new(document("a", None, &[]));
    let first = r.current().clone();
    r.replace(document("a", Some("notes"), &[1])).unwrap();
    assert_eq!(r.current().entry_id, first.entry_id);
    assert_eq!(r.current().views, first.views);
    r.replace(document("b", None, &[])).unwrap();
    assert_ne!(r.current().entry_id, first.entry_id);
    assert_eq!(r.current().views[0], first.views[0]);
    assert_ne!(r.current().views[1], first.views[1]);
    assert_eq!(r.history_len(), 1);
}

fn driver(href: &str, initial: App) -> WebHistoryNavDriver<App, MemoryHistoryBackend> {
    let mut router = RouterState::new(initial);
    let mut adapter = WebHistoryAdapter::new("", MemoryHistoryBackend::new(href));
    adapter.apply_initial_route(&mut router);
    WebHistoryNavDriver::new(router, adapter)
}

/// The browser went somewhere by itself, and the page hears of it.
fn arrive(d: &mut WebHistoryNavDriver<App, MemoryHistoryBackend>) -> Option<App> {
    let plan = d.plan_arrival()?.ok()?;
    Some(d.commit(plan).route)
}

#[test]
fn five_hundred_selections_are_one_browser_entry() {
    let mut d = driver("/projects/7/documents/a", App::Home);
    for n in 0..500 {
        d.step(Step::Replace(document("a", None, &[n]))).unwrap();
    }
    assert_eq!(d.adapter().backend().len(), 1);
    assert_eq!(d.adapter().backend().push_count(), 0);
    assert_eq!(d.adapter().backend().current_href(), "/projects/7/documents/a?sel=499");
    assert_eq!(d.router().history_len(), 1);
}

#[test]
fn changing_state_in_place_never_moves_the_viewport() {
    let mut d = driver("/projects/7/documents/a", App::Home);
    d.adapter_mut().backend_mut().clear_scroll_events();
    d.step(Step::Replace(document("a", None, &[1]))).unwrap();
    d.step(Step::Push(document("a", None, &[2]))).unwrap();
    assert!(d.adapter().backend().scroll_events().is_empty());
    d.step(Step::Push(document("b", None, &[]))).unwrap();
    assert_eq!(d.adapter().backend().scroll_events(), &[ScrollTarget::Top]);
}

#[test]
fn pop_goes_back_in_the_browser_instead_of_rewriting_the_entry() {
    let mut d = driver("/", App::Home);
    d.step(Step::Push(document("a", None, &[]))).unwrap();
    d.step(Step::Push(document("b", None, &[]))).unwrap();
    d.step(Step::Pop).unwrap();
    let b = d.adapter().backend();
    assert_eq!((b.cursor(), b.len(), b.replace_count()), (1, 3, 1));
    assert_eq!(b.current_href(), "/projects/7/documents/a");
    d.step(Step::PopToRoot).unwrap();
    assert_eq!(d.adapter().backend().cursor(), 0);
    // The browser reports each of our own steps; they change nothing.
    arrive(&mut d);
    assert_eq!(d.router().current_route(), &App::Home);
    // The entry `pop` left ahead in the browser is still reachable with Forward.
    d.adapter_mut().backend_mut().go_forward();
    assert_eq!(arrive(&mut d), Some(document("a", None, &[])));
    assert_eq!((d.router().cursor(), d.router().history_len()), (1, 3), "as many as the browser has");
}

#[test]
fn a_blocked_back_returns_to_the_entry_and_leaves_history_untouched() {
    let mut d = driver("/", App::Home);
    d.step(Step::Push(document("a", None, &[]))).unwrap();
    d.add_guard_boxed(Box::new(guard_fn(|ctx: &NavigationContext<'_, App>| {
        if *ctx.to == App::Home { GuardDecision::Block } else { GuardDecision::Allow }
    })));
    d.adapter_mut().backend_mut().go_back();
    assert_eq!(arrive(&mut d), None);
    let b = d.adapter().backend();
    assert_eq!(b.entries(), &["/".to_owned(), "/projects/7/documents/a".to_owned()]);
    assert_eq!(b.cursor(), 1);
    assert_eq!(d.router().current_route(), &document("a", None, &[]));
}

#[test]
fn after_a_reload_back_and_forward_find_the_entries_of_the_earlier_document() {
    let mut first = driver("/", App::Home);
    first.step(Step::Push(document("a", None, &[]))).unwrap();
    first.step(Step::Push(document("a", None, &[9]))).unwrap();
    let shared = first.router().current().views.clone();
    // The page reloads: the browser keeps its entries, the router starts from nothing.
    let mut router = RouterState::new(App::Home);
    let mut adapter = WebHistoryAdapter::new("", first.adapter().backend().clone());
    adapter.apply_initial_route(&mut router);
    let mut d = WebHistoryNavDriver::new(router, adapter);
    assert_eq!(d.router().current_route(), &document("a", None, &[9]));
    assert_eq!(d.router().current().views, shared);
    assert!(NavDriver::can_go_back(&d), "earlier entries exist in the browser");

    d.adapter_mut().backend_mut().go_back();
    assert_eq!(arrive(&mut d), Some(document("a", None, &[])));
    assert_eq!(d.router().current().views, shared, "still the same view");
    d.adapter_mut().backend_mut().go_back();
    assert_eq!(arrive(&mut d), Some(App::Home));
    d.adapter_mut().backend_mut().go(2);
    assert_eq!(arrive(&mut d), Some(document("a", None, &[9])));
    assert_eq!((d.router().cursor(), d.router().history_len()), (2, 3));

    // New ids never collide with those of the earlier document.
    let ids: Vec<u64> = d.router().entries().iter().map(|e| e.entry_id).collect();
    d.step(Step::Push(App::Home)).unwrap();
    assert!(!ids.contains(&d.router().current().entry_id));
}

#[test]
fn an_entry_the_browser_made_itself_becomes_an_entry_of_the_router() {
    let mut d = driver("/projects/7/documents/a", App::Home);
    d.adapter_mut().backend_mut().navigate_browser("/projects/7/documents/a#12");
    arrive(&mut d);
    assert_eq!(d.router().history_len(), 2);
    let state: EntryState = d.adapter().backend().current_state().expect("stamped");
    assert_eq!(state.entry_id, d.router().current().entry_id);
    assert_eq!(state.position, 1);
    d.step(Step::Pop).unwrap();
    assert_eq!(d.adapter().backend().cursor(), 0);
}

#[test]
fn an_anchor_the_route_does_not_hold_keeps_history_in_step() {
    let mut d = driver("/", App::Home);
    d.step(Step::Push(App::Project { id: 7, page: Page::Overview })).unwrap();
    // `<a href="#team">`: the browser adds an entry, the route is the same.
    d.adapter_mut().backend_mut().navigate_browser("/projects/7#team");
    arrive(&mut d);
    assert_eq!(d.adapter().backend().current_href(), "/projects/7#team");
    d.adapter_mut().backend_mut().go_back();
    assert_eq!(arrive(&mut d), Some(App::Project { id: 7, page: Page::Overview }));
    d.step(Step::Push(document("a", None, &[]))).unwrap();
    assert_eq!(d.adapter().backend().cursor(), 2);
    d.step(Step::Pop).unwrap();
    assert_eq!(d.adapter().backend().current_href(), "/projects/7");
    d.step(Step::Pop).unwrap();
    assert_eq!((d.adapter().backend().cursor(), d.adapter().backend().current_href()), (0, "/".into()));
}

#[test]
fn damaged_escapes_in_an_address_are_read_literally() {
    for (href, path) in [("/50%", "50%"), ("/%ZZ", "%ZZ"), ("/%FF", "%FF"), ("/a%20b%", "a b%")] {
        let d = driver(href, App::Home);
        assert_eq!(d.router().current_route(), &App::NotFound { path: Some(path.into()) }, "{href}");
    }
}

#[test]
fn entry_state_survives_its_text_form() {
    let s = EntryState { entry_id: 1_766_000_000_123_004, position: 12, last: 14, serials: vec![5, 1_766_000_000_123_004] };
    assert_eq!(EntryState::decode(&s.encode()), Some(s));
    for bad in ["", "1", "1.x", "a.b.c.d", "1.2.3", "1.2.3.", "0.0.0.1"] {
        assert_eq!(EntryState::decode(bad), None, "{bad:?}");
    }
    let _ = HistoryMode::Replace;
}

#[test]
fn what_no_address_can_hold_is_no_segment() {
    for text in ["", ".", ".."] {
        assert_eq!(Segment::new(text), None);
        assert!(text.parse::<Segment>().is_err());
    }
    // So the first part of a path is never empty, and the address never that of another site.
    assert_eq!(App::parse_uri("//evil.example"), None);
    assert_eq!(App::parse_uri("/projects/7/documents/"), App::parse_uri("/projects/7/documents"));
}
