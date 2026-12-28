use super::*;

#[test]
fn search_fields_preserve_siblings_reject_invalid_edits_and_follow_history() {
    let handles = Rc::new(RefCell::new(None));
    let out = handles.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        RouterProvider::new(doc("one"), move |_| {
            out.borrow_mut().replace((
                use_router::<App>(),
                use_search_param::<App>("side"),
                use_search_param::<App>("selected"),
            ));
            Text("document")
        })
    });
    surface.reconcile(FrameId(1));
    let (nav, side, selected) = (*handles.borrow()).expect("captured handles");
    surface.run_in_runtime(|| {
        assert!(side.set(Some("left&右")));
        assert!(selected.set(Some("42")));
        assert!(!selected.set(Some("junk")));
    });
    surface.reconcile(FrameId(2));
    surface.run_in_runtime(|| {
        assert_eq!(side.get().as_deref(), Some("left&右"));
        assert_eq!(selected.get().as_deref(), Some("42"));
        assert!(side.push(None));
    });
    surface.reconcile(FrameId(3));
    surface.run_in_runtime(|| {
        assert_eq!(side.get(), None);
        assert_eq!(selected.get().as_deref(), Some("42"));
        nav.pop().unwrap();
    });
    surface.reconcile(FrameId(4));
    surface.run_in_runtime(|| assert_eq!(side.get().as_deref(), Some("left&右")));
}

#[test]
fn browser_back_and_forward_walk_tab_visits_without_replacing_the_inactive_stack() {
    let out = Rc::new(Cell::new(None));
    let handle = out.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        let adapter =
            WebHistoryAdapter::new("/app", MemoryHistoryBackend::new("/app/projects/7/documents/two"));
        Tabs::new(
            vec![
                TabSpec::new(false, "home", App::Home),
                TabSpec::new(true, "work", doc("one")),
            ],
            false,
            move |_| {
                handle.set(Some(use_tab_navigator::<bool, App>()));
                Text("content")
            },
        )
        .with_history(adapter, |r| matches!(r, App::Project { .. }))
    });
    surface.reconcile(FrameId(1));
    let nav = out.get().unwrap();
    surface.run_in_runtime(|| {
        assert!(nav.active_tab());
        assert_eq!(nav.current_route(), doc("two"));
        nav.push(doc("three")).unwrap();
        nav.select_tab(false).unwrap();
        assert_eq!(nav.current_route(), App::Home);
        assert!(nav.can_go_back());
        assert_eq!(nav.pop().unwrap().route, doc("three"));
        assert_eq!(nav.pop().unwrap().route, doc("two"));
        assert_eq!(nav.go(2).unwrap().route, App::Home);
        assert_eq!(nav.select_tab(true).unwrap().route, doc("two"));
        assert_eq!(nav.pop().unwrap().route, App::Home);
        assert_eq!(nav.go(1).unwrap().route, doc("two"));
        nav.push(doc("branch")).unwrap();
        assert!(!nav.can_go_forward());
        assert_eq!(nav.select_tab(true).unwrap().route, doc("two"));
        assert!(nav.can_go_forward());
        assert_eq!(nav.go(1).unwrap().route, doc("branch"));
    });
}

#[test]
fn window_restores_two_offsets_of_one_view_in_both_directions() {
    let mut history = WebHistoryAdapter::new("", MemoryHistoryBackend::new("/projects/7/documents/a"));
    let mut router = RouterState::new(App::Home);
    history.apply_initial_route(&mut router);
    history.backend_mut().scroll_window(13, 420);
    let next = App::parse_uri("/projects/7/documents/a?side=right").unwrap();
    let plan = history
        .plan(&mut router, nativeview_router::Step::Push(next.clone()))
        .unwrap();
    history.commit(&mut router, plan);
    history.backend_mut().scroll_window(0, 0);
    history.backend_mut().go_back();
    assert_eq!(history.handle_popstate(&mut router), Some(doc("a")));
    assert_eq!(history.backend().window_offset(), Some((13.0, 420.0)));
    history.backend_mut().go_forward();
    assert_eq!(history.handle_popstate(&mut router), Some(next));
    assert_eq!(history.backend().window_offset(), Some((0.0, 0.0)));
}

#[test]
fn external_http_links_go_to_the_host_without_changing_history() {
    let h = WebHistoryAdapter::<App, _>::new(
        "",
        MemoryHistoryBackend::new("/").with_origin("https://here.test"),
    );
    let host = nativeview_linking::MemoryLinking::default();
    for invalid in [
        "/",
        "//here.test:443/x",
        "javascript:void(0)",
        "http://a@b",
        "https://a\nb",
    ] {
        assert!(!h.open_cross_origin(invalid, &host));
    }
    assert!(h.open_cross_origin("//else.test/item", &host));
    assert_eq!(host.opened_urls(), ["https://else.test/item"]);
    assert_eq!(h.backend().len(), 1);
}

#[test]
fn pointer_intent_warms_data_once_without_navigating() {
    use nativeview_abi::{InteractionEvent, PointerEventInput};
    let starts = Rc::new(Cell::new(0));
    let capture = starts.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        RouterProvider::new(App::Home, move |_| {
            let capture = capture.clone();
            Link::new(doc("one"), Text("go"))
                .test_id("go")
                .prefetch(async move |to: App| {
                    assert_eq!(to, doc("one"));
                    capture.set(capture.get() + 1);
                    std::future::pending::<()>().await
                })
        })
    });
    surface.reconcile(FrameId(1));
    let link = surface.store().find_by_test_id("go").unwrap();
    let mut batch = EventBatchBuf::new();
    for kind in [InteractionEvent::PointerEnter, InteractionEvent::PointerDown] {
        batch.push_pointer(PointerEventInput::at(SID, link, TimestampUs(5), kind, 2.0, 3.0));
    }
    surface.dispatch_events(batch.as_validated());
    surface.reconcile(FrameId(2));
    let _ = surface.poll_work(std::task::Waker::noop());
    assert_eq!(starts.get(), 1);
    assert_eq!(surface.store().find_by_test_id("go"), Some(link));
}

define_routes! {
    pub enum Filters {
        #[route("/search")]
        Search {
            #[query(default)] enabled: bool,
            #[query("n", default)] number: u32,
            #[query(default)] text: String,
        },
    }
}

#[test]
fn query_edits_accept_canonical_numbers_and_omitted_defaults_but_reject_invalid_values() {
    let handles = Rc::new(Cell::new(None));
    let out = handles.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        RouterProvider::new(Filters::parse_uri("/search?enabled=true&n=9&text=a").unwrap(), move |_| {
            out.set(Some((use_router::<Filters>(), use_search_param::<Filters>("enabled"),
                use_search_param::<Filters>("n"), use_search_param::<Filters>("text"))));
            Text("filters")
        })
    });
    surface.reconcile(FrameId(1));
    let (nav, enabled, n, field) = handles.get().unwrap();
    surface.run_in_runtime(|| {
        assert!(!enabled.set(Some("nonsense")));
        assert!(enabled.set(Some("false")));
        assert!(n.set(Some("042")));
        assert_eq!(nav.current_route().to_path(), "/search?n=42&text=a");
        assert!(n.set(Some("0")));
        assert!(field.set(Some("")));
        assert_eq!(nav.current_route().to_path(), "/search");
    });
}
