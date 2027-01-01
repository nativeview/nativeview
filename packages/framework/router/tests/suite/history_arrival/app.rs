//! Whose move it was: a stack and the three tab modes, driven through reloads, leave guards and steps
//! of the app and of the user that cross each other.

use std::cell::Cell;

use super::*;

const STACK_AND_TABS: [Option<TabHistoryMode>; 4] = [
    None,
    Some(TabHistoryMode::PushAll),
    Some(TabHistoryMode::Replace),
    Some(TabHistoryMode::PerTabStack),
];

/// The modes in which Back leads through entries from before a reload.
const ACROSS_RELOADS: [Option<TabHistoryMode>; 3] =
    [None, Some(TabHistoryMode::PushAll), Some(TabHistoryMode::Replace)];

fn doc(id: u32) -> HistRoute {
    HistRoute::Doc { id }
}

type Tabs2 = TabNavigator<HistTab, HistRoute>;

/// One page load over a browser that outlives it.
struct App {
    surface: ReactiveSurface,
    frame: u64,
    browser: Rc<RefCell<MemoryHistoryBackend>>,
    nav: Rc<RefCell<Option<Navigator<HistRoute>>>>,
    tabs: Rc<RefCell<Option<Tabs2>>>,
    arrivals: Arrivals,
    unsaved: Rc<Cell<bool>>,
    held: Rc<RefCell<Vec<LeaveAttempt>>>,
}

impl App {
    fn load(browser: &Rc<RefCell<MemoryHistoryBackend>>, mode: Option<TabHistoryMode>) -> Self {
        let (nav, tabs) = (Rc::new(RefCell::new(None)), Rc::new(RefCell::new(None)));
        let (arrivals, unsaved) = (Arrivals::default(), Rc::new(Cell::new(false)));
        let held = Rc::new(RefCell::new(Vec::new()));
        let adapter = WebHistoryAdapter::new("", SharedMem(Rc::clone(browser)));
        let (n, t, a) = (Rc::clone(&nav), Rc::clone(&tabs), Rc::clone(&arrivals));
        let (u, h) = (Rc::clone(&unsaved), Rc::clone(&held));
        let surface = ReactiveSurface::new(SurfaceId::new(5, 0), move || {
            let screen = move |route: &HistRoute| {
                *n.borrow_mut() = Some(use_router::<HistRoute>());
                if mode.is_some() {
                    *t.borrow_mut() = Some(use_tab_navigator::<HistTab, HistRoute>());
                }
                let (u, h) = (Rc::clone(&u), Rc::clone(&h));
                use_leave_guard(move || u.get(), move |attempt| h.borrow_mut().push(attempt));
                Node::new().child(Text(format!("{route:?}")))
            };
            let report = move |arrival: &HistoryArrival<HistRoute>| a.borrow_mut().push(arrival.clone());
            match mode {
                None => AnyView::new(
                    RouterProvider::new(HistRoute::Home, screen).with_history(adapter).on_history_arrival(report),
                ),
                Some(mode) => AnyView::new(
                    Tabs::new(
                        vec![
                            TabSpec::new(HistTab::Docs, "docs", HistRoute::Home),
                            TabSpec::new(HistTab::Settings, "settings", HistRoute::Settings),
                        ],
                        HistTab::Docs,
                        screen,
                    )
                    .with_history_mode(adapter, tab_for_route, mode)
                    .on_history_arrival(report),
                ),
            }
        });
        let browser = Rc::clone(browser);
        let mut app = Self { surface, frame: 0, browser, nav, tabs, arrivals, unsaved, held };
        app.render();
        app
    }

    /// Home, then `docs` documents.
    fn with_docs(docs: u32, mode: Option<TabHistoryMode>) -> Self {
        let mut app = Self::load(&Rc::new(RefCell::new(MemoryHistoryBackend::new("/"))), mode);
        for id in 1..=docs {
            app.run(|nav| nav.push(doc(id)).expect("push"));
        }
        app
    }

    fn reload(self, mode: Option<TabHistoryMode>) -> Self {
        let browser = Rc::clone(&self.browser);
        drop(self);
        Self::load(&browser, mode)
    }

    fn render(&mut self) {
        self.frame += 1;
        let _ = self.surface.reconcile(FrameId(self.frame));
    }

    fn run<T>(&mut self, f: impl FnOnce(Navigator<HistRoute>) -> T) -> T {
        let nav = self.nav.borrow().expect("nav");
        let out = self.surface.runtime().run(|| f(nav));
        self.render();
        out
    }

    /// The user goes `delta` entries; the browser has not told the app yet.
    fn user_goes(&self, delta: isize) {
        self.browser.borrow_mut().go(delta);
    }

    fn popstate(&mut self) -> Option<HistRoute> {
        self.run(|nav| nav.handle_popstate())
    }

    #[track_caller]
    fn assert_at(&mut self, route: &HistRoute) {
        assert_eq!(self.run(|nav| nav.current_route()), *route);
        assert_eq!(self.browser.borrow().current_href(), route.to_path());
    }

    /// Takes the reported `(delta, from_position, position)`.
    fn reported(&self) -> Vec<(isize, u32, u32)> {
        self.arrivals.borrow_mut().drain(..).map(|a| (a.delta, a.from_position, a.position)).collect()
    }
}

#[test]
fn after_a_reload_the_steps_of_the_app_are_not_arrivals() {
    for mode in ACROSS_RELOADS {
        let mut app = App::with_docs(3, mode).reload(mode);
        app.run(|nav| nav.pop().expect("pop"));
        assert_eq!(app.popstate(), Some(doc(2)), "{mode:?}: the app still hears where it is");
        app.assert_at(&doc(2));
        app.run(|nav| nav.go(-2).expect("go"));
        app.popstate();
        app.assert_at(&HistRoute::Home);
        assert_eq!(app.reported(), [], "{mode:?}");

        // The next step of the user counts again, and so does one to the same entry.
        app.user_goes(1);
        app.popstate();
        app.assert_at(&doc(1));
        assert_eq!(app.reported(), [(1, 0, 1)], "{mode:?}");
    }
}

#[test]
fn two_steps_of_the_app_before_the_browser_answers_are_none_either() {
    for mode in ACROSS_RELOADS {
        let mut app = App::with_docs(3, mode).reload(mode);
        app.run(|nav| nav.pop().expect("pop"));
        app.run(|nav| nav.pop().expect("pop"));
        app.popstate();
        app.assert_at(&doc(1));
        assert_eq!(app.reported(), [], "{mode:?}");
    }
}

#[test]
fn a_step_of_the_user_during_one_of_the_app_is_an_arrival() {
    for mode in ACROSS_RELOADS {
        // The app hears of both at once: it goes where the user wanted, two entries from where it was.
        let mut app = App::with_docs(3, mode).reload(mode);
        app.run(|nav| nav.pop().expect("pop"));
        app.user_goes(-1);
        app.popstate();
        app.assert_at(&doc(1));
        assert_eq!(app.reported(), [(-2, 3, 1)], "{mode:?}");
        app.popstate();
        assert_eq!(app.reported(), [], "{mode:?}: the second popstate of the same place");

        // It hears of each.
        let mut app = App::with_docs(3, mode).reload(mode);
        app.run(|nav| nav.pop().expect("pop"));
        app.popstate();
        app.user_goes(-1);
        app.popstate();
        app.assert_at(&doc(1));
        assert_eq!(app.reported(), [(-1, 2, 1)], "{mode:?}");

        // The user goes forward again: nothing happened, and the next Back is of the user.
        let mut app = App::with_docs(3, mode).reload(mode);
        app.run(|nav| nav.pop().expect("pop"));
        app.user_goes(1);
        assert_eq!(app.popstate(), None);
        app.user_goes(-1);
        app.popstate();
        app.assert_at(&doc(2));
        assert_eq!(app.reported(), [(-1, 3, 2)], "{mode:?}");
    }
}

#[test]
fn a_step_of_the_app_that_a_leave_guard_held_is_no_arrival_after_proceed() {
    for mode in ACROSS_RELOADS {
        let mut app = App::with_docs(2, mode).reload(mode);
        app.unsaved.set(true);
        app.run(|nav| drop(nav.pop()));
        assert_eq!(app.popstate(), None);
        app.assert_at(&doc(2));
        let attempt = app.held.borrow_mut().pop().expect("held");
        app.run(|_| assert!(attempt.proceed()));
        app.popstate();
        app.assert_at(&doc(1));
        assert_eq!(app.reported(), [], "{mode:?}");
    }
}

#[test]
fn a_held_back_goes_to_its_entry_and_keeps_the_others() {
    for mode in STACK_AND_TABS {
        let mut app = App::with_docs(3, mode);
        let entries = app.browser.borrow().entries().to_vec();
        app.unsaved.set(true);
        // The user presses Back again while the question is open.
        for _ in 0..2 {
            app.user_goes(-2);
            assert_eq!(app.popstate(), None, "{mode:?}");
            app.assert_at(&doc(3));
        }
        let held = app.held.take();
        app.run(|_| assert!(!held[0].proceed(), "{mode:?}: a newer question took its place"));
        app.run(|_| assert!(held[1].proceed()));
        app.popstate();
        app.assert_at(&doc(1));
        assert_eq!(app.reported(), [(-2, 3, 1)], "{mode:?}");
        assert_eq!(app.browser.borrow().entries(), entries, "{mode:?}: no entry is overwritten");

        app.unsaved.set(false);
        app.user_goes(2);
        app.popstate();
        app.assert_at(&doc(3));
        assert_eq!(app.reported(), [(2, 1, 3)], "{mode:?}");
    }
}

#[test]
fn a_cancelled_back_changes_nothing_in_any_mode() {
    for mode in STACK_AND_TABS {
        let mut app = App::with_docs(3, mode);
        let entries = app.browser.borrow().entries().to_vec();
        app.unsaved.set(true);
        app.user_goes(-2);
        app.popstate();
        drop(app.held.take());
        app.popstate();
        app.assert_at(&doc(3));
        assert_eq!(app.reported(), [], "{mode:?}");
        assert_eq!(app.browser.borrow().entries(), entries, "{mode:?}");
    }
}

#[test]
fn with_a_stack_per_tab_a_held_back_does_not_reach_into_another_tab() {
    let mut app = App::with_docs(2, Some(TabHistoryMode::PerTabStack));
    app.unsaved.set(true);
    app.user_goes(-1);
    app.popstate();
    let attempt = app.held.borrow_mut().pop().expect("held");
    app.unsaved.set(false);
    let tabs = app.tabs.borrow().expect("tabs");
    app.run(|_| tabs.select_tab(HistTab::Settings).expect("switch"));
    app.run(|_| attempt.proceed());
    app.popstate();
    app.assert_at(&HistRoute::Settings);
    assert_eq!(app.reported(), []);
}

#[test]
fn a_part_link_is_an_entry_the_browser_made() {
    let mut app = App::with_docs(1, None);
    app.browser.borrow_mut().navigate_browser("/doc/1#part");
    assert_eq!(app.popstate(), Some(doc(1)));
    assert_eq!(app.reported(), [(1, 1, 2)]);
}

#[test]
fn the_adapter_alone_tells_the_steps_apart_too() {
    let load = |backend| {
        let mut router = RouterState::new(HistRoute::Home);
        let mut adapter: WebHistoryAdapter<HistRoute, _> = WebHistoryAdapter::new("", backend);
        adapter.apply_initial_route(&mut router);
        (router, adapter)
    };
    let step = |router: &mut _, adapter: &mut WebHistoryAdapter<HistRoute, MemoryHistoryBackend>, step| {
        let plan = adapter.plan(router, step).expect("plan");
        let _ = adapter.commit(router, plan);
    };
    let (mut router, mut adapter) = load(MemoryHistoryBackend::new("/"));
    for id in 1..=3 {
        step(&mut router, &mut adapter, Step::Push(doc(id)));
    }
    let (mut router, mut adapter) = load(adapter.into_backend());
    step(&mut router, &mut adapter, Step::Pop);
    assert_eq!(adapter.handle_popstate_arrival(&mut router), None);
    assert_eq!((router.current_route(), adapter.position()), (&doc(2), 2));
    step(&mut router, &mut adapter, Step::Go(-1));
    assert_eq!(adapter.handle_popstate(&mut router), Some(doc(1)));
    adapter.backend_mut().go_back();
    let arrival = adapter.handle_popstate_arrival(&mut router).expect("the user's Back");
    assert_eq!((arrival.delta, arrival.position), (-1, 0));
}
