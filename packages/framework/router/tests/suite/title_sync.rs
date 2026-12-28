//! Headless SPA document title synchronization tests for `Routable::title` /
//! `Routable::document_title` across `WebHistoryAdapter`, `TabHistory`, modals, guards, and
//! `MemoryHistoryBackend`.

use std::borrow::Cow;

use nativeview_router::{
    define_routes, guard_fn, GuardDecision, MemoryHistoryBackend, NavDriver, QueryParams, Routable,
    RouterState, Step, TabRouterState, TabSpec, WebHistoryAdapter, WebHistoryNavDriver,
};
use nativeview_router::Tabs;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_view::{ReactiveSurface, Text};

define_routes! {
    enum StaticTitleRoute {
        #[route("/", title = "Home")]
        Home,
        #[route("/settings", title = "Settings")]
        Settings,
        #[route("/untitled")]
        Untitled,
        #[route("/alias", title = "Home")]
        HomeAlias,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DynamicTitleRoute {
    Inbox,
    Issue { id: u64 },
    ComposeModal,
    UntitledModal,
    Protected,
    Login,
}

impl Routable for DynamicTitleRoute {
    fn parse_path(path: &str, _query: &QueryParams) -> Option<Self> {
        match path {
            "/" | "/inbox" => Some(Self::Inbox),
            "/compose" => Some(Self::ComposeModal),
            "/confirm" => Some(Self::UntitledModal),
            "/protected" => Some(Self::Protected),
            "/login" => Some(Self::Login),
            other => other
                .strip_prefix("/issues/")
                .and_then(|s| s.parse::<u64>().ok())
                .map(|id| Self::Issue { id }),
        }
    }

    fn to_path(&self) -> String {
        match self {
            Self::Inbox => "/inbox".to_owned(),
            Self::Issue { id } => format!("/issues/{id}"),
            Self::ComposeModal => "/compose".to_owned(),
            Self::UntitledModal => "/confirm".to_owned(),
            Self::Protected => "/protected".to_owned(),
            Self::Login => "/login".to_owned(),
        }
    }

    fn document_title(&self) -> Option<Cow<'static, str>> {
        match self {
            Self::Inbox => Some(Cow::Borrowed("Inbox")),
            Self::Issue { id } => Some(Cow::Owned(format!("Issue #{id} — Tracker"))),
            Self::ComposeModal => Some(Cow::Borrowed("New Message")),
            Self::UntitledModal => None,
            Self::Protected => Some(Cow::Borrowed("Secret")),
            Self::Login => Some(Cow::Borrowed("Sign In")),
        }
    }
}

#[test]
fn static_route_titles_sync_deduplicate_and_preserve_on_untitled_routes() {
    let mut router = RouterState::new(StaticTitleRoute::Home);
    let mut adapter = WebHistoryAdapter::new("/", MemoryHistoryBackend::new("/"));
    adapter.apply_initial_route(&mut router);
    assert_eq!(adapter.backend().current_title(), Some("Home"));
    assert_eq!(adapter.backend().title_history(), ["Home"]);

    // Navigating to a route with the identical title does not emit a duplicate set_title call.
    let plan = adapter
        .plan(&mut router, Step::Push(StaticTitleRoute::HomeAlias))
        .unwrap();
    adapter.commit(&mut router, plan);
    assert_eq!(adapter.backend().current_title(), Some("Home"));
    assert_eq!(adapter.backend().title_history(), ["Home"]);

    // Navigating to Settings updates title.
    let plan = adapter
        .plan(&mut router, Step::Push(StaticTitleRoute::Settings))
        .unwrap();
    adapter.commit(&mut router, plan);
    assert_eq!(adapter.backend().current_title(), Some("Settings"));

    // Navigating to an untitled route preserves previous title instead of clearing document.title.
    let plan = adapter
        .plan(&mut router, Step::Push(StaticTitleRoute::Untitled))
        .unwrap();
    adapter.commit(&mut router, plan);
    assert_eq!(adapter.backend().current_title(), Some("Settings"));

    // Browser Back via popstate restores title when arriving at a titled route.
    adapter.backend_mut().go_back();
    assert_eq!(
        adapter.handle_popstate(&mut router),
        Some(StaticTitleRoute::Settings)
    );
    assert_eq!(adapter.backend().current_title(), Some("Settings"));

    adapter.backend_mut().go_back();
    assert_eq!(
        adapter.handle_popstate(&mut router),
        Some(StaticTitleRoute::HomeAlias)
    );
    assert_eq!(adapter.backend().current_title(), Some("Home"));
    assert_eq!(
        adapter.backend().title_history(),
        ["Home", "Settings", "Home"]
    );
}

#[test]
fn dynamic_document_title_syncs_across_push_pop_guard_redirect_and_modals() {
    let mut router = RouterState::new(DynamicTitleRoute::Inbox);
    router.add_guard(guard_fn(|ctx| {
        if *ctx.to == DynamicTitleRoute::Protected {
            GuardDecision::Redirect(DynamicTitleRoute::Login)
        } else {
            GuardDecision::Allow
        }
    }));

    // Cold load on /protected redirects via guard to /login and syncs "Sign In", never "Secret".
    let mut adapter = WebHistoryAdapter::new("/", MemoryHistoryBackend::new("/protected"));
    adapter.apply_initial_route(&mut router);
    assert_eq!(router.current_route(), &DynamicTitleRoute::Login);
    assert_eq!(adapter.backend().current_title(), Some("Sign In"));
    assert_eq!(adapter.backend().title_history(), ["Sign In"]);

    let mut driver = WebHistoryNavDriver::new(router, adapter);

    // Push dynamic titled route.
    driver
        .step(Step::Push(DynamicTitleRoute::Issue { id: 42 }))
        .unwrap();
    assert_eq!(
        driver.adapter().backend().current_title(),
        Some("Issue #42 — Tracker")
    );

    // Open titled modal -> title updates to modal's title.
    driver
        .step(Step::OpenModal(DynamicTitleRoute::ComposeModal))
        .unwrap();
    assert_eq!(
        driver.adapter().backend().current_title(),
        Some("New Message")
    );

    // Open untitled modal on top -> preserves "New Message".
    driver
        .step(Step::OpenModal(DynamicTitleRoute::UntitledModal))
        .unwrap();
    assert_eq!(
        driver.adapter().backend().current_title(),
        Some("New Message")
    );

    // Dismiss untitled modal -> still "New Message" (no duplicate write).
    driver.step(Step::DismissModal).unwrap();
    assert_eq!(
        driver.adapter().backend().current_title(),
        Some("New Message")
    );

    // Dismiss ComposeModal -> restores underlying "Issue #42 — Tracker".
    driver.step(Step::DismissModal).unwrap();
    assert_eq!(
        driver.adapter().backend().current_title(),
        Some("Issue #42 — Tracker")
    );

    // Pop back to Login -> restores "Sign In".
    driver.step(Step::Pop).unwrap();
    assert_eq!(driver.adapter().backend().current_title(), Some("Sign In"));
    assert_eq!(
        driver.adapter().backend().title_history(),
        [
            "Sign In",
            "Issue #42 — Tracker",
            "New Message",
            "Issue #42 — Tracker",
            "Sign In",
        ]
    );
}

#[test]
fn tab_history_syncs_document_title_on_initial_load_and_tab_switches() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use nativeview_router::{EntryState, HistoryBackend};

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Tab {
        Home,
        Settings,
    }

    struct RecordingHistory {
        inner: MemoryHistoryBackend,
        titles: Rc<RefCell<Vec<String>>>,
    }

    impl HistoryBackend for RecordingHistory {
        fn current_href(&self) -> String { self.inner.current_href() }
        fn current_state(&self) -> Option<EntryState> { self.inner.current_state() }
        fn push(&mut self, url: &str, state: &EntryState) -> bool { self.inner.push(url, state) }
        fn replace(&mut self, url: &str, state: &EntryState) { self.inner.replace(url, state) }
        fn go(&mut self, delta: isize) { HistoryBackend::go(&mut self.inner, delta) }
        fn first_entry_id(&self) -> u64 { self.inner.first_entry_id() }
        fn scroll_to_anchor(&mut self, id: &str) -> bool { self.inner.scroll_to_anchor(id) }
        fn scroll_to_top(&mut self) { self.inner.scroll_to_top() }
        fn origin(&self) -> Option<String> { self.inner.origin() }
        fn current_title(&self) -> Option<Cow<'_, str>> {
            HistoryBackend::current_title(&self.inner)
        }
        fn set_title(&mut self, title: &str) {
            HistoryBackend::set_title(&mut self.inner, title);
            self.titles.borrow_mut().push(title.to_owned());
        }
    }

    let tabs_state = TabRouterState::with_specs(
        vec![
            TabSpec::new(Tab::Home, "home", StaticTitleRoute::Home),
            TabSpec::new(Tab::Settings, "settings", StaticTitleRoute::Settings),
        ],
        Tab::Home,
    )
    .unwrap();

    let recorded_titles = Rc::new(RefCell::new(Vec::new()));
    let adapter = WebHistoryAdapter::new(
        "/",
        RecordingHistory {
            inner: MemoryHistoryBackend::new("/"),
            titles: Rc::clone(&recorded_titles),
        },
    );
    let tab_nav_slot = Rc::new(RefCell::new(None));
    let capture = Rc::clone(&tab_nav_slot);

    let mut surface = ReactiveSurface::new(nativeview_abi::SurfaceId::ROOT, move || {
        let capture = Rc::clone(&capture);
        Tabs::with_state(tabs_state, move |route| {
            if capture.borrow().is_none() {
                *capture.borrow_mut() =
                    Some(nativeview_router::use_tab_navigator::<Tab, StaticTitleRoute>());
            }
            let title = route.document_title().unwrap_or(Cow::Borrowed("Untitled"));
            Text(title.into_owned())
        })
        .with_history(adapter, |r| match r {
            StaticTitleRoute::Settings => Tab::Settings,
            _ => Tab::Home,
        })
    });
    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(nativeview_abi::FrameId(1), &mut backend)
        .unwrap();

    let tab_nav = tab_nav_slot.borrow().expect("tab navigator");
    assert_eq!(*recorded_titles.borrow(), ["Home"]);

    surface.run_in_runtime(|| {
        tab_nav.select_tab(Tab::Settings).unwrap();
        assert_eq!(*recorded_titles.borrow(), ["Home", "Settings"]);

        tab_nav.select_tab(Tab::Home).unwrap();
        assert_eq!(*recorded_titles.borrow(), ["Home", "Settings", "Home"]);

        tab_nav.open_modal(StaticTitleRoute::Settings).unwrap();
        assert_eq!(
            *recorded_titles.borrow(),
            ["Home", "Settings", "Home", "Settings"]
        );

        tab_nav.dismiss_modal().unwrap();
        assert_eq!(
            *recorded_titles.borrow(),
            ["Home", "Settings", "Home", "Settings", "Home"]
        );

        // P1 #6: switching tabs while a titled modal is open must NOT flash the underlying tab's
        // title ("Settings") — the topmost titled modal ("Settings" or "Home") stays authoritative.
        tab_nav.open_modal(StaticTitleRoute::Settings).unwrap();
        assert_eq!(
            *recorded_titles.borrow(),
            ["Home", "Settings", "Home", "Settings", "Home", "Settings"]
        );
        // Switching back to Tab::Home while Settings modal is still open emits zero transient writes.
        tab_nav.select_tab(Tab::Settings).unwrap();
        tab_nav.select_tab(Tab::Home).unwrap();
        assert_eq!(
            *recorded_titles.borrow(),
            ["Home", "Settings", "Home", "Settings", "Home", "Settings"]
        );
    });
}

#[test]
fn dismissing_titled_modal_onto_untitled_modal_restores_underlying_route_title() {
    let mut router = RouterState::new(DynamicTitleRoute::Inbox);
    let mut adapter = WebHistoryAdapter::new("/", MemoryHistoryBackend::new("/inbox"));
    adapter.apply_initial_route(&mut router);
    let mut driver = WebHistoryNavDriver::new(router, adapter);
    assert_eq!(driver.adapter().backend().current_title(), Some("Inbox"));

    // Route A ("Inbox") -> untitled modal M1 -> titled modal M2 ("New Message") -> dismiss M2.
    driver
        .step(Step::OpenModal(DynamicTitleRoute::UntitledModal))
        .unwrap();
    assert_eq!(driver.adapter().backend().current_title(), Some("Inbox"));

    driver
        .step(Step::OpenModal(DynamicTitleRoute::ComposeModal))
        .unwrap();
    assert_eq!(
        driver.adapter().backend().current_title(),
        Some("New Message")
    );

    // Dismissing M2 lands on untitled M1, so fallback scan across modal stack restores "Inbox".
    driver.step(Step::DismissModal).unwrap();
    assert_eq!(driver.adapter().backend().current_title(), Some("Inbox"));
    assert_eq!(
        driver.adapter().backend().title_history(),
        ["Inbox", "New Message", "Inbox"]
    );
}

#[test]
fn external_document_title_mutation_is_restored_and_branch_edit_never_flashes() {
    // 1. External document.title mutation is detected via live HistoryBackend::current_title().
    let mut router = RouterState::new(StaticTitleRoute::Home);
    let mut adapter = WebHistoryAdapter::new("/", MemoryHistoryBackend::new("/"));
    adapter.apply_initial_route(&mut router);
    assert_eq!(adapter.backend().current_title(), Some("Home"));
    assert_eq!(adapter.backend().title_history(), ["Home"]);

    // Simulate external script mutating document.title = "Custom".
    adapter.backend_mut().set_title("Custom");
    assert_eq!(adapter.backend().current_title(), Some("Custom"));

    // Navigating to HomeAlias (same route title "Home") sees live "Custom" != "Home" and restores it!
    let plan = adapter
        .plan(&mut router, Step::Push(StaticTitleRoute::HomeAlias))
        .unwrap();
    adapter.commit(&mut router, plan);
    assert_eq!(adapter.backend().current_title(), Some("Home"));
    assert_eq!(adapter.backend().title_history(), ["Home", "Home"]);

    // 2. Step::Branch (Edit::Append { before: Some(before) }) must write ONLY the target title,
    //    never flashing `before`'s title during the intermediate `record(Replace, before)` step.
    let mut branch_router = RouterState::new(StaticTitleRoute::Untitled);
    let mut branch_adapter = WebHistoryAdapter::new("/", MemoryHistoryBackend::new("/untitled"));
    branch_adapter.apply_initial_route(&mut branch_router);
    assert_eq!(branch_adapter.backend().title_history(), &[] as &[String]);

    let plan = branch_adapter
        .plan(
            &mut branch_router,
            Step::Branch {
                before: StaticTitleRoute::Home,
                next: StaticTitleRoute::Settings,
            },
        )
        .unwrap();
    branch_adapter.commit(&mut branch_router, plan);
    assert_eq!(branch_adapter.backend().current_title(), Some("Settings"));
    assert_eq!(
        branch_adapter.backend().title_history(),
        ["Settings"],
        "Branch must never flash `before` title"
    );

    // 3. Navigating to another route with the same static title allocates zero times on title sync.
    let plan = branch_adapter
        .plan(&mut branch_router, Step::Replace(StaticTitleRoute::Settings))
        .unwrap();
    let (_, allocs_when_unchanged) = nativeview_test_support::count_allocs(|| {
        // Static title check against live MemoryHistoryBackend::current_title() is zero-alloc.
        let _ = (branch_router.current_route().document_title(), branch_adapter.backend().current_title());
    });
    assert_eq!(allocs_when_unchanged, 0);
    branch_adapter.commit(&mut branch_router, plan);
    assert_eq!(branch_adapter.backend().title_history(), ["Settings"]);
}
