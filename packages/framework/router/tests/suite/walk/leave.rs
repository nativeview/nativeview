//! Unsaved work is only left after everyone concerned agreed, and then exactly where it was said.

use nativeview_abi::{EventBatchBuf, TimestampUs};
use nativeview_router::use_leave_guard;
use nativeview_store::NodeId;
use nativeview_view::table_fn;

use super::*;

/// `/`, then documents 1 to `last`, with unsaved work in the last one.
fn working(last: u32, setup: Setup) -> (Browser, Running) {
    let browser = Browser::new("/");
    let mut app = Running::open(&browser, &setup);
    for n in 1..=last {
        app.run(|nav| nav.push(doc(n)).unwrap());
    }
    app.work();
    (browser, app)
}

fn one_guard() -> Setup {
    Setup { guards: 1, ..Setup::default() }
}

#[test]
fn every_guard_of_what_is_left_is_asked() {
    for by_the_browser in [false, true] {
        let (browser, mut app) = working(2, Setup { guards: 3, ..Setup::default() });
        let before = (browser.entries(), browser.cursor());
        if by_the_browser {
            app.travel(&browser, -1);
        } else {
            assert_eq!(app.run(|nav| nav.pop().map(drop)), Err(NavigationError::Held));
        }
        for guard in [2, 1, 0] {
            assert_eq!(app.asked.borrow().last().unwrap().0, guard, "innermost first");
            assert_eq!(app.at(), "/doc/2");
            assert_eq!((browser.entries(), browser.cursor()), before);
            // Only the last one that agrees lets the navigation through.
            assert_eq!(app.discard(), guard == 0);
        }
        assert_eq!((app.at().as_str(), browser.cursor(), app.questions()), ("/doc/1", 1, 3));
    }
}

#[test]
fn deciding_at_once_leads_exactly_there() {
    // Nothing lies before "/", and three entries after it.
    for last in [1, 3] {
        for guards in [1, 2] {
            let (browser, mut app) = working(last, Setup { guards, at_once: true, ..Setup::default() });
            app.travel(&browser, -1);
            assert_eq!(browser.cursor(), last as usize - 1);
            app.check(&browser).unwrap();
            assert_eq!(app.questions(), guards);
        }
    }
    let (_, mut app) = working(1, Setup { guards: 2, at_once: true, ..Setup::default() });
    assert_eq!(app.run(|nav| nav.push(doc(9)).map(|done| done.route)), Ok(doc(9)), "the caller hears that it went");
}

#[test]
fn another_visit_of_the_same_path_is_another_view() {
    let browser = Browser::new("/doc/1");
    for jump in [false, true] {
        let mut app = Running::open(&browser, &one_guard());
        app.run(|nav| nav.push(App::Home).unwrap());
        app.run(|nav| nav.push(doc(1)).unwrap());
        app.work();
        if jump {
            app.travel(&browser, -2);
        } else {
            let _ = app.run(|nav| nav.go(-2));
        }
        assert_eq!((app.questions(), browser.cursor()), (1, 2), "jump: {jump}");
        assert!(app.discard());
        assert_eq!(browser.cursor(), 0);
        app.check(&browser).unwrap();
    }
}

#[test]
fn a_tab_with_the_same_path_is_another_view() {
    let asked: Rc<Cell<u32>> = Rc::default();
    let nav: Rc<RefCell<Option<TabNavigator<u8, App>>>> = Rc::default();
    let (a, n) = (Rc::clone(&asked), Rc::clone(&nav));
    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let (a, n) = (Rc::clone(&a), Rc::clone(&n));
        Tabs::new(vec![TabSpec::new(0u8, "a", doc(1)), TabSpec::new(1, "b", doc(1))], 0u8, move |_: &App| {
            n.borrow_mut().replace(use_tab_navigator::<u8, App>());
            let a = Rc::clone(&a);
            use_leave_guard(|| true, move |attempt| {
                a.set(a.get() + 1);
                attempt.proceed();
            });
            Text("x")
        })
        .retention(RetentionPolicy::Unmount)
    });
    let _ = surface.reconcile(FrameId(1));
    let nav = nav.borrow().unwrap();
    surface.runtime().run(|| nav.select_tab(1).unwrap());
    assert_eq!((asked.get(), surface.runtime().run(|| nav.active_tab_index_signal().get())), (1, 1));
}

#[test]
fn a_redirect_that_leaves_asks_and_leads_to_where_it_redirects() {
    let redirect: fn(&App) -> Option<App> = |to| matches!(to, App::Doc { sel: Some(_), .. }).then_some(App::Login);
    let (browser, mut app) = working(1, Setup { redirect, ..one_guard() });
    let selection = app.selection();
    assert!(!app.run(|_| selection.set(Some(4))));
    assert_eq!((app.questions(), browser.href().as_str()), (1, "/doc/1"));
    assert!(app.discard());
    assert_eq!(browser.href(), "/login");
}

#[test]
fn an_answer_does_not_count_for_a_place_it_was_not_given_for() {
    let redirect: fn(&App) -> Option<App> = |to| (*to == App::Home).then_some(App::Login);
    let setup = Setup { redirect, ..one_guard() };
    setup.locked.store(false, Ordering::Relaxed);
    let (browser, mut app) = working(1, setup.clone());
    assert!(app.run(|nav| nav.push(App::Home)).is_err());
    // Home leads to the login by now: that is another question.
    setup.locked.store(true, Ordering::Relaxed);
    assert!(!app.discard());
    assert_eq!((app.questions(), browser.href().as_str()), (2, "/doc/1"));
    assert!(app.discard());
    assert_eq!(browser.href(), "/login");
}

#[test]
fn an_answer_counts_once_and_only_while_the_question_is_the_last_one() {
    let (browser, mut app) = working(3, one_guard());
    assert!(app.run(|nav| nav.pop()).is_err());
    assert!(app.discard());
    assert!(!app.discard(), "a second click on the same button");
    assert_eq!(browser.href(), "/doc/2");

    app.work();
    assert!(app.run(|nav| nav.push(doc(7))).is_err());
    let old = app.asked.borrow().last().unwrap().1.clone();
    assert!(app.run(|nav| nav.push(doc(8))).is_err());
    assert!(!app.run(|_| old.proceed()), "about document 7, but the user wants 8 now");
    assert!(app.discard());
    assert_eq!(browser.href(), "/doc/8");
    app.work();
    assert!(!app.run(|_| old.proceed()));
    assert_eq!(browser.href(), "/doc/8", "new work is not lost to an old answer");
}

#[test]
fn a_late_answer_still_leads_to_the_entry_it_was_about() {
    let (browser, mut app) = working(3, one_guard());
    app.travel(&browser, -1);
    // Neither a selection nor a new entry of the same view takes the question away.
    let selection = app.selection();
    assert!(app.run(|_| selection.set(Some(1))));
    assert!(app.run(|_| selection.push(Some(2))));
    assert!(app.discard());
    assert_eq!((browser.href().as_str(), browser.cursor()), ("/doc/2", 2));
    app.check(&browser).unwrap();
}

#[test]
fn staying_changes_nothing_at_all() {
    let (browser, mut app) = working(4, one_guard());
    app.discard_and_go_back_to(&browser, 2);
    app.work();
    let before = (browser.entries(), browser.cursor());
    let asked = app.questions();
    for (n, delta) in [-1, 1, -2, 2].into_iter().enumerate() {
        app.travel(&browser, delta);
        assert_eq!((browser.entries(), browser.cursor(), app.questions()), (before.0.clone(), before.1, asked + n + 1));
        app.check(&browser).unwrap();
    }
    assert!(app.discard());
    assert_eq!(browser.href(), "/doc/4");
}

#[test]
fn an_address_typed_by_hand_is_reached_after_the_question() {
    let (browser, mut app) = working(1, one_guard());
    browser.navigate("/doc/5?sel=2".into());
    app.run(|nav| nav.handle_popstate());
    assert_eq!((app.at().as_str(), browser.cursor()), ("/doc/1", 1));
    assert!(app.discard());
    assert_eq!((browser.href().as_str(), browser.cursor(), browser.entries().len()), ("/doc/5?sel=2", 2, 3));
}

#[test]
fn a_modal_with_unsaved_work_asks_before_it_closes() {
    let asked: Rc<RefCell<Vec<LeaveAttempt>>> = Rc::default();
    let nav: Rc<RefCell<Option<Navigator<App>>>> = Rc::default();
    let (a, n) = (Rc::clone(&asked), Rc::clone(&nav));
    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let (a, n) = (Rc::clone(&a), Rc::clone(&n));
        RouterProvider::new(App::Home, move |_: &App| {
            n.borrow_mut().replace(use_router::<App>());
            Text("home")
        })
        .with_modal(move |route: &App| {
            if *route == doc(1) {
                let a = Rc::clone(&a);
                use_leave_guard(|| true, move |attempt| a.borrow_mut().push(attempt));
            }
            Text("form")
        })
    });
    let nav = {
        let _ = surface.reconcile(FrameId(1));
        nav.borrow().unwrap()
    };
    let mut frame = 1;
    let mut run = |f: &dyn Fn() -> bool| {
        let out = surface.runtime().run(f);
        frame += 1;
        let _ = surface.reconcile(FrameId(frame));
        out
    };
    let ways: [&dyn Fn() -> bool; 3] =
        [&|| nav.dismiss_modal().is_ok(), &|| nav.pop_or_dismiss().is_ok(), &|| nav.dismiss_all_modals() > 0];
    for (n, close) in ways.into_iter().enumerate() {
        assert!(run(&|| nav.open_modal(doc(1)).is_ok()));
        // Neither a modal above nor another page below ends the form.
        assert!(run(&|| nav.open_modal(doc(2)).is_ok() && nav.dismiss_modal().is_ok()));
        assert!(run(&|| nav.push(doc(5)).is_ok() && nav.pop().is_ok()));
        assert_eq!(asked.borrow().len(), n);
        assert!(!run(close));
        assert!(run(&|| nav.has_modal()));
        let attempt = asked.borrow()[n].clone();
        assert!(run(&|| attempt.proceed()));
        assert!(!run(&|| nav.has_modal()));
    }
}

/// An app as a host runs it: it hears keys and presses, and says whether it consumed them.
struct Hosted {
    runtime: nv_runtime::SurfaceRuntime,
    asked: Rc<RefCell<Vec<LeaveAttempt>>>,
    write: Rc<Cell<Option<NodeId>>>,
    save: Rc<Cell<Option<NodeId>>>,
    discard: Rc<Cell<Option<NodeId>>>,
}

impl Hosted {
    fn new(entries: &[App]) -> Self {
        let asked: Rc<RefCell<Vec<LeaveAttempt>>> = Rc::default();
        let [write, save, discard] = std::array::from_fn(|_| Rc::new(Cell::new(None)));
        let mut state = RouterState::new(entries[0].clone());
        for route in &entries[1..] {
            state.push(route.clone()).unwrap();
        }
        let (a, w, s, d) = (Rc::clone(&asked), Rc::clone(&write), Rc::clone(&save), Rc::clone(&discard));
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let (a, w, s, d) = (Rc::clone(&a), Rc::clone(&w), Rc::clone(&s), Rc::clone(&d));
            RouterProvider::with_state(state.clone(), move |_: &App| {
                let (unsaved, question) = (LocalSignal::new(false), Signal::new(0));
                let (asked, answers) = (Rc::clone(&a), Rc::clone(&a));
                use_leave_guard(move || unsaved.get(), move |attempt| {
                    asked.borrow_mut().push(attempt);
                    question.set(question.peek() + 1);
                });
                let button = |id: &Rc<Cell<Option<NodeId>>>, press: Box<dyn Fn()>| {
                    let id = Rc::clone(id);
                    Node::new().with(table_fn(move |_, node| id.set(Some(node)))).on_press(move |_| press())
                };
                Node::new()
                    .child(Text(move || format!("asked {}", question.get())))
                    .child(button(&w, Box::new(move || unsaved.set(true))))
                    .child(button(&s, Box::new(move || unsaved.set(false))))
                    .child(button(&d, Box::new(move || {
                        let attempt = answers.borrow().last().cloned().expect("asked");
                        assert!(attempt.proceed());
                    })))
            })
        });
        let runtime = nv_runtime::RuntimeBuilder::new()
            .viewport(nativeview_engine::Viewport { width: 390.0, height: 844.0, scale_factor: 1.0 })
            .app(Box::new(nativeview_app::ReactiveRuntimeApp::new(surface)))
            .build();
        let mut this = Self { runtime, asked, write, save, discard };
        let _ = this.runtime.tick(0.0).unwrap();
        this
    }

    /// Whether the host sends system Back here instead of ending the app.
    fn hears_back(&self) -> bool {
        let scene = self.runtime.acquire_scene().unwrap();
        let bytes = scene.facts().unwrap().bytes(nativeview_abi::SceneFact::BackHandler);
        u32::from_le_bytes(bytes.try_into().unwrap()) != 0
    }

    fn send(&mut self, events: &EventBatchBuf) -> bool {
        let outcome = self.runtime.dispatch_events_with_outcome(events.as_validated()).unwrap();
        let _ = self.runtime.tick(0.0).unwrap();
        outcome.disposition != nativeview_engine::ext::input::Disposition::PassThrough
    }

    fn press(&mut self, node: &Rc<Cell<Option<NodeId>>>) {
        let node = nativeview_abi::NodeId::from_raw_or_null(node.get().unwrap().raw());
        let mut events = EventBatchBuf::new();
        events.push_press(SurfaceId::ROOT, node, TimestampUs(1), 1.0, 1.0);
        self.send(&events);
    }

    /// Whether system Back was consumed. A host ends the app otherwise.
    fn back(&mut self) -> bool {
        let mut events = EventBatchBuf::new();
        events.push_key_down(nativeview_abi::KeyEventInput {
            surface: SurfaceId::ROOT,
            node: nativeview_abi::NodeId::ROOT,
            timestamp: TimestampUs(5),
            key: nativeview_abi::CLOSE_KEY_GO_BACK,
            code: "BrowserBack",
            flags: nativeview_abi::EventFlags::EMPTY,
            key_code: 0,
        });
        self.send(&events)
    }
}

#[test]
fn system_back_that_asks_is_consumed() {
    let mut app = Hosted::new(&[App::Home, doc(1)]);
    app.press(&app.write.clone());
    for questions in [1, 2] {
        assert!(app.hears_back() && app.back());
        assert_eq!(app.asked.borrow().len(), questions);
    }
    app.press(&app.discard.clone());
    assert!(!app.hears_back(), "at the first entry, with nothing to lose");
}

#[test]
fn system_back_at_the_first_entry_asks_only_while_work_is_unsaved() {
    let mut app = Hosted::new(&[App::Home]);
    assert!(!app.hears_back(), "Back leads home, with the animation of the system");
    app.press(&app.write.clone());
    app.press(&app.save.clone());
    assert!(!app.hears_back());
    app.press(&app.write.clone());
    assert!(app.hears_back() && app.back());
    assert_eq!(app.asked.borrow().len(), 1);
    // This host cannot end the app itself: the next Back does.
    app.press(&app.discard.clone());
    assert!(!app.hears_back());
}
