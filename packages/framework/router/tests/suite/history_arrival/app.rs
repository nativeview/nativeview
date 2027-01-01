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

#[test]
fn a_double_back_stops_at_the_first_entry() {
    for mode in ACROSS_RELOADS {
        let mut app = App::with_docs(1, mode).reload(mode);
        app.run(|nav| nav.pop().expect("pop"));
        assert_eq!(app.run(|nav| nav.pop()).err(), Some(NavigationError::CannotPopRoot), "{mode:?}");
        app.popstate();
        app.assert_at(&HistRoute::Home);
        assert_eq!((app.reported(), app.browser.borrow().cursor()), (vec![], 0), "{mode:?}");
    }
    let mut app = App::with_docs(1, Some(TabHistoryMode::PerTabStack)).reload(Some(TabHistoryMode::PerTabStack));
    for _ in 0..2 {
        assert_eq!(app.run(|nav| nav.pop()).err(), Some(NavigationError::CannotPopRoot));
    }
    app.popstate();
    app.assert_at(&doc(1));
}

#[test]
fn steps_past_either_end_are_refused_wherever_the_browser_is_going() {
    for mode in ACROSS_RELOADS {
        let mut app = App::with_docs(2, mode).reload(mode);
        // The stack has an entry of its own below, which the second step must not take for the first.
        app.run(|nav| nav.push(doc(3)).expect("push"));
        app.run(|nav| nav.go(-3).expect("go"));
        assert!(app.run(|nav| nav.pop()).is_err(), "{mode:?}");
        assert!(app.run(|nav| nav.go(4)).is_err(), "{mode:?}");
        app.popstate();
        app.assert_at(&HistRoute::Home);
        assert_eq!(app.reported(), [], "{mode:?}");
    }
}

#[test]
fn back_and_forward_before_the_browser_answers_end_where_they_began() {
    for mode in ACROSS_RELOADS {
        let mut app = App::with_docs(2, mode).reload(mode);
        app.run(|nav| nav.push(doc(3)).expect("push"));
        app.run(|nav| nav.pop().expect("pop"));
        app.popstate();
        app.run(|nav| nav.pop().expect("pop"));
        app.run(|nav| nav.go(1).expect("go"));
        app.popstate();
        app.assert_at(&doc(2));
        app.run(|nav| nav.go(1).expect("go"));
        app.popstate();
        app.assert_at(&doc(3));
        assert_eq!(app.reported(), [], "{mode:?}");
    }
}

#[test]
fn what_the_app_does_where_it_is_ends_a_step_the_browser_has_not_answered() {
    for mode in ACROSS_RELOADS {
        let mut app = App::with_docs(2, mode).reload(mode);
        app.run(|nav| nav.pop().expect("pop"));
        app.run(|nav| nav.push(doc(7)).expect("push"));
        app.popstate();
        app.assert_at(&doc(7));
        assert_eq!(app.browser.borrow().entries(), ["/", "/doc/1", "/doc/2", "/doc/7"], "{mode:?}");

        let mut app = App::with_docs(2, mode).reload(mode);
        app.run(|nav| nav.pop().expect("pop"));
        app.run(|nav| nav.replace(doc(7)).expect("replace"));
        app.popstate();
        app.assert_at(&doc(7));
        assert_eq!(app.browser.borrow().entries(), ["/", "/doc/1", "/doc/7"], "{mode:?}");
        assert_eq!(app.reported(), [], "{mode:?}");
    }
}

#[test]
fn several_steps_back_are_counted_from_where_the_browser_is_going() {
    for mode in ACROSS_RELOADS {
        for (count, to) in [(1, doc(1)), (2, HistRoute::Home), (9, HistRoute::Home)] {
            let mut app = App::with_docs(3, mode).reload(mode);
            app.run(|nav| nav.pop().expect("pop"));
            app.run(|nav| nav.pop_n(count).expect("pop_n"));
            app.popstate();
            app.assert_at(&to);
            assert_eq!(app.reported(), [], "{mode:?}");
        }
        let mut app = App::with_docs(1, mode).reload(mode);
        app.run(|nav| nav.pop().expect("pop"));
        assert_eq!(app.run(|nav| nav.pop_n(2)).err(), Some(NavigationError::CannotPopRoot), "{mode:?}");
        app.popstate();
        app.assert_at(&HistRoute::Home);
    }
    let mut app = App::with_docs(3, None).reload(None);
    app.run(|nav| nav.pop().expect("pop"));
    app.run(|nav| nav.pop_to_root().expect("pop_to_root"));
    app.run(|nav| nav.pop_to_root().expect("pop_to_root"));
    app.popstate();
    app.assert_at(&HistRoute::Home);
    assert_eq!(app.reported(), []);
}

/// Any steps of the app, answered by the browser late or at once, and moves of the user between them.
#[test]
fn the_app_and_the_browser_always_end_at_the_same_entry() {
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut below = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 9) % n
    };
    for round in 0..400 {
        let mode = STACK_AND_TABS[round % 4];
        let mut app = App::with_docs(3, mode);
        let mut log = Vec::new();
        for id in 10..30 {
            let step = below(12);
            log.push(step);
            match step {
                0 | 1 => drop(app.run(|nav| nav.pop())),
                2 => drop(app.run(|nav| nav.go(1))),
                3 => drop(app.run(|nav| nav.go(-2))),
                4 => drop(app.run(|nav| nav.push(doc(id)))),
                5 => drop(app.run(|nav| nav.replace(doc(id)))),
                6 => {
                    app.popstate();
                    assert_eq!(app.reported(), [], "{mode:?} {log:?}: only the app moved");
                    let (from, step) = (app.browser.borrow().cursor(), [-2, -1, 1][below(3) as usize]);
                    app.user_goes(step);
                    let moved = app.browser.borrow().cursor() != from;
                    app.popstate();
                    assert_eq!(app.reported().len(), usize::from(moved), "{mode:?} {log:?}");
                }
                7 => drop(app.run(|nav| nav.pop_n(2))),
                8 => drop(app.run(|nav| nav.pop_to_root())),
                9 => drop(app.run(|nav| nav.push(nav.current_route()))),
                10 => drop(app.run(|nav| nav.replace(nav.current_route()))),
                _ => {
                    app.popstate();
                    app = app.reload(mode);
                }
            }
            if below(2) == 0 {
                app.popstate();
                let shown = app.run(|nav| nav.current_route()).to_path();
                let browser = app.browser.borrow();
                assert_eq!(browser.current_href(), shown, "{mode:?} {log:?}");
                let position = browser.current_state().expect("an entry of the app").position;
                assert_eq!(position as usize, browser.cursor(), "{mode:?} {log:?}");
            }
        }
        app.popstate();
        assert_eq!(app.reported(), [], "{mode:?} {log:?}");
    }
}
