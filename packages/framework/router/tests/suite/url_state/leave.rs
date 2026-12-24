//! Guards that end with their view.

use super::*;

/// A page with unsaved text, as `use_leave_guard` sees it.
struct Editor {
    surface: ReactiveSurface,
    nav: Navigator<App>,
    dirty: Signal<bool>,
    asked: Rc<RefCell<Vec<LeaveAttempt>>>,
    frame: u32,
}

fn editor() -> Editor {
    type Parts = (Navigator<App>, Signal<bool>);
    let parts: Slot<Parts> = Rc::default();
    let asked: Rc<RefCell<Vec<LeaveAttempt>>> = Rc::default();
    let (p, a) = (Rc::clone(&parts), Rc::clone(&asked));
    let mut surface = ReactiveSurface::new(SID, move || {
        let (p, a) = (Rc::clone(&p), Rc::clone(&a));
        let adapter = WebHistoryAdapter::new("", MemoryHistoryBackend::new("/"));
        RouterProvider::new(App::Home, move |route: &App| {
            if matches!(route, App::Project { .. }) {
                let dirty = Signal::new(false);
                p.borrow_mut().replace((use_router::<App>(), dirty));
                let a = Rc::clone(&a);
                use_leave_guard(move || dirty.get(), move |attempt| a.borrow_mut().push(attempt));
            } else {
                p.borrow_mut().get_or_insert_with(|| (use_router::<App>(), Signal::new(false))).0 = use_router::<App>();
            }
            Text(route.to_path())
        })
        .with_history(adapter)
        .retention(RetentionPolicy::Unmount)
    });
    let _ = surface.reconcile(FrameId(1));
    let nav = parts.borrow().unwrap().0;
    surface.runtime().run(|| nav.push(doc("a")).unwrap());
    let _ = surface.reconcile(FrameId(2));
    let dirty = parts.borrow().unwrap().1;
    Editor { surface, nav, dirty, asked, frame: 2 }
}

impl Editor {
    fn run<T>(&mut self, f: impl FnOnce(Navigator<App>, Signal<bool>) -> T) -> T {
        let (nav, dirty) = (self.nav, self.dirty);
        let out = self.surface.runtime().run(|| f(nav, dirty));
        self.frame += 1;
        let _ = self.surface.reconcile(FrameId(self.frame.into()));
        out
    }
}

#[test]
fn unsaved_work_holds_up_every_way_out_until_the_user_decides() {
    type Way = fn(Navigator<App>) -> bool;
    let ways: [(&str, Way, &str); 6] = [
        ("push", |n| n.push(App::Project { id: 8, page: Page::Overview }).is_ok(), "/projects/8"),
        ("replace", |n| n.replace(App::Home).is_ok(), "/"),
        ("pop", |n| n.pop().is_ok(), "/"),
        ("pop to root", |n| n.pop_to_root().is_ok(), "/"),
        ("go", |n| n.go(-1).is_ok(), "/"),
        ("link", |n| n.open_link("/projects/9").is_ok(), "/projects/9"),
    ];
    for (name, way, end) in ways {
        let mut e = editor();
        e.run(|_, dirty| dirty.set(true));
        assert!(!e.run(|nav, _| way(nav)), "{name} must wait");
        assert_eq!(e.run(|nav, _| nav.current_route()), doc("a"), "{name}");
        assert_eq!(e.asked.borrow().len(), 1, "{name} asks once");
        // Neither the state of the view nor a page inside of its frame leave it.
        assert!(e.run(|nav, _| nav.push(doc("b")).is_ok() && nav.pop().is_ok()));
        assert!(e.run(|nav, _| nav.replace(App::Project { id: 7, page: Page::Document { name: "a".parse().unwrap(), side: None, selected: Some(1) } }).is_ok()));
        assert_eq!(e.asked.borrow().len(), 1);
        let attempt = e.asked.borrow()[0].clone();
        e.run(|_, _| attempt.proceed());
        assert_eq!(e.run(|nav, _| nav.current_route().to_path()), end, "{name} continues");
        // The guard ended with its view.
        e.run(|nav, _| drop(nav.push(App::Project { id: 3, page: Page::Overview })));
        assert_eq!(e.asked.borrow().len(), 1);
    }
}

#[test]
fn a_guard_of_a_panel_holds_up_the_change_that_hides_it() {
    let asked: Rc<RefCell<Vec<LeaveAttempt>>> = Rc::default();
    let handles: Slot<Handles> = Rc::default();
    let (a, h) = (Rc::clone(&asked), Rc::clone(&handles));
    let mut surface = ReactiveSurface::new(SID, move || {
        let (a, h) = (Rc::clone(&a), Rc::clone(&h));
        RouterProvider::new(doc("a"), move |_: &App| {
            let (a, h) = (Rc::clone(&a), Rc::clone(&h));
            Outlet::nested(nested, move |_: &Page| {
                let (selected, side) = (use_url_state(selected), use_url_state(side));
                h.borrow_mut().replace(Handles { nav: use_router::<App>(), selected, side });
                let a = Rc::clone(&a);
                Match::new(move || side.get(), move |side: &Option<String>| {
                    if side.is_some() {
                        let a = Rc::clone(&a);
                        use_leave_guard_while(
                            |page: &Page| matches!(page, Page::Document { side: Some(_), .. }),
                            || true,
                            move |attempt| a.borrow_mut().push(attempt),
                        );
                    }
                    Text("panel")
                })
            })
        })
    });
    let mut frame = 0;
    let mut turn = |f: &dyn Fn(&Handles) -> bool| {
        frame += 1;
        let _ = surface.reconcile(FrameId(frame));
        let done = surface.runtime().run(|| f(handles.borrow().as_ref().unwrap()));
        frame += 1;
        let _ = surface.reconcile(FrameId(frame));
        done
    };
    assert!(turn(&|h| h.side.push(Some("notes".into()))));
    assert!(turn(&|h| h.selected.set(Some(4))), "the panel stays for another selection");
    assert!(!turn(&|h| h.side.push(None)));
    assert!(!turn(&|h| h.nav.push(App::Home).is_ok()));
    assert!(!turn(&|h| h.nav.pop().is_ok()), "Back would hide it as well");
    assert_eq!(asked.borrow().len(), 3);
    let attempt = asked.borrow()[2].clone();
    turn(&|_| {
        attempt.proceed();
        true
    });
    assert!(turn(&|h| h.side.get().is_none() && h.nav.push(App::Home).is_ok()), "the guard is gone");
}

#[test]
fn saved_work_leaves_without_a_question_and_system_back_stays_available() {
    let mut e = editor();
    assert!(e.run(|nav, _| nav.can_pop_sync()));
    e.run(|_, dirty| dirty.set(true));
    assert!(e.run(|nav, _| nav.can_pop_sync()), "the guard wants to hear about Back");
    e.run(|_, dirty| dirty.set(false));
    assert!(e.run(|nav, _| nav.pop().is_ok()));
    assert!(e.asked.borrow().is_empty());
}

#[test]
fn use_guard_ends_with_its_view() {
    let checks = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let nav: Slot<Navigator<App>> = Rc::default();
    let (c, n) = (checks.clone(), Rc::clone(&nav));
    let mut surface = ReactiveSurface::new(SID, move || {
        let (c, n) = (c.clone(), Rc::clone(&n));
        RouterProvider::new(App::Home, move |route: &App| {
            n.borrow_mut().replace(use_router::<App>());
            if *route == App::Home {
                let c = c.clone();
                use_guard::<App>(guard_fn(move |ctx| {
                    if ctx.action == NavigationAction::Push {
                        c.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                    GuardDecision::Allow
                }));
            }
            Text("x")
        })
        .retention(RetentionPolicy::Unmount)
    });
    let count = || checks.load(std::sync::atomic::Ordering::Relaxed);
    for frame in 1..4 {
        let _ = surface.reconcile(FrameId(frame));
        surface.runtime().run(|| nav.borrow().unwrap().push(doc(&frame.to_string())).unwrap());
        assert_eq!(count(), 1, "only the first push had the guard");
    }
}
