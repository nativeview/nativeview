//! A whole app in a browser's history, driven like a person does: every screen says what it was
//! built for, so a screen (or its state) under the address of another one is noticed.

#![allow(clippy::unwrap_used, clippy::panic, reason = "test helpers")]

mod leave;
mod model;
mod places;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_router::prelude::*;
use nativeview_router::{EntryState, RetentionPolicy, ViewId};
use nativeview_test_support::text::live_texts;
use nativeview_view::{AnyView, Node, ReactiveSurface, Text};

define_routes! {
    pub enum App {
        #[route("/")]
        Home,
        #[route("/login")]
        Login,
        #[route("/doc/:n")]
        Doc { n: u32, #[query] sel: Option<u32> },
        #[route("/projects/:id/*page")]
        Project { id: u32, #[nest] page: Page },
        #[route("/*path")]
        NotFound { path: Option<String> },
    }
}

define_routes! {
    pub enum Page {
        #[route("/")]
        Overview,
        #[route("/files/:n")]
        File { n: u32 },
        #[route("/*rest")]
        NotFound { rest: Option<String> },
    }
}

fn doc(n: u32) -> App {
    App::Doc { n, sel: None }
}

fn file(id: u32, n: u32) -> App {
    App::Project { id, page: Page::File { n } }
}

/// A browser: outlives the page.
#[derive(Clone)]
struct Browser(Rc<RefCell<MemoryHistoryBackend>>);

impl Browser {
    fn new(href: &str) -> Self {
        Self(Rc::new(RefCell::new(MemoryHistoryBackend::new(href).with_origin("https://app.example"))))
    }
    fn href(&self) -> String {
        self.0.borrow().current_href()
    }
    fn cursor(&self) -> usize {
        self.0.borrow().cursor()
    }
    fn entries(&self) -> Vec<String> {
        self.0.borrow().entries().to_vec()
    }
    fn navigate(&self, href: String) {
        self.0.borrow_mut().navigate_browser(href);
    }
    fn go(&self, delta: isize) {
        HistoryBackend::go(&mut *self.0.borrow_mut(), delta);
    }
}

impl HistoryBackend for Browser {
    fn current_href(&self) -> String {
        self.href()
    }
    fn current_state(&self) -> Option<EntryState> {
        self.0.borrow().current_state()
    }
    fn push(&mut self, url: &str, state: &EntryState) -> bool {
        self.0.borrow_mut().push(url, state)
    }
    fn replace(&mut self, url: &str, state: &EntryState) {
        self.0.borrow_mut().replace(url, state);
    }
    fn go(&mut self, delta: isize) {
        Self::go(self, delta);
    }
    fn first_entry_id(&self) -> u64 {
        self.0.borrow().first_entry_id()
    }
    fn scroll_to_anchor(&mut self, id: &str) -> bool {
        self.0.borrow_mut().scroll_to_anchor(id)
    }
    fn scroll_to_top(&mut self) {
        self.0.borrow_mut().scroll_to_top();
    }
    fn origin(&self) -> Option<String> {
        self.0.borrow().origin()
    }
}

type Selection = UrlState<App, Option<u32>>;

/// What the app of a test does beside showing its screens.
#[derive(Clone)]
struct Setup {
    retention: RetentionPolicy,
    /// Where a guard sends a route instead, while `locked`.
    redirect: fn(&App) -> Option<App>,
    locked: Arc<AtomicBool>,
    /// Leave guards of every screen, all while it has unsaved work.
    guards: usize,
    /// Whether a guard lets go as soon as it is asked, like `if confirm(..) { attempt.proceed() }`.
    at_once: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Self { retention: RetentionPolicy::Unmount, redirect: |_| None, locked: Arc::new(AtomicBool::new(true)), guards: 0, at_once: false }
    }
}

/// The running page.
struct Running {
    surface: ReactiveSurface,
    nav: Navigator<App>,
    selections: Rc<RefCell<HashMap<ViewId, Selection>>>,
    unsaved: Rc<RefCell<HashMap<ViewId, LocalSignal<bool>>>>,
    /// Every question so far, with the number of the guard that asked.
    asked: Rc<RefCell<Vec<(usize, LeaveAttempt)>>>,
    frame: Cell<u32>,
}

/// What a screen was built for, as a number its saved state can hold.
fn built_for(route: &App) -> u32 {
    match route {
        App::Home => 1,
        App::Login => 2,
        App::NotFound { .. } => 3,
        App::Doc { n, .. } => 10 + n,
        App::Project { id, .. } => 100 + id,
    }
}

fn page_built_for(page: &Page) -> u32 {
    match page {
        Page::Overview => 1001,
        Page::NotFound { .. } => 1002,
        Page::File { n } => 1010 + n,
    }
}

impl Running {
    fn open(browser: &Browser, setup: &Setup) -> Self {
        let nav: Rc<RefCell<Option<Navigator<App>>>> = Rc::default();
        let selections: Rc<RefCell<HashMap<ViewId, Selection>>> = Rc::default();
        let unsaved: Rc<RefCell<HashMap<ViewId, LocalSignal<bool>>>> = Rc::default();
        let asked: Rc<RefCell<Vec<(usize, LeaveAttempt)>>> = Rc::default();
        let (n, s, b, setup) = (Rc::clone(&nav), Rc::clone(&selections), browser.clone(), setup.clone());
        let (u, a) = (Rc::clone(&unsaved), Rc::clone(&asked));
        let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
            let (n, s, u, a) = (Rc::clone(&n), Rc::clone(&s), Rc::clone(&u), Rc::clone(&a));
            let (redirect, locked) = (setup.redirect, Arc::clone(&setup.locked));
            RouterProvider::new(App::Home, move |route: &App| {
                let nav = use_router::<App>();
                n.borrow_mut().replace(nav);
                // Like the text of a field: state of the screen, saved and restored with it.
                let built = Signal::new(built_for(route));
                let selection = use_url_state(|route: &mut App| match route {
                    App::Doc { sel, .. } => Some(sel),
                    _ => None,
                });
                let view = nav.current_entry().views[0];
                s.borrow_mut().insert(view, selection);
                let dirty = LocalSignal::new(false);
                u.borrow_mut().insert(view, dirty);
                for guard in 0..setup.guards {
                    let a = Rc::clone(&a);
                    use_leave_guard(move || dirty.get(), move |attempt| {
                        a.borrow_mut().push((guard, attempt.clone()));
                        if setup.at_once {
                            assert!(attempt.proceed());
                        }
                    });
                }
                let route_now = use_route::<App>();
                let head = Text(move || format!("{} at {}", built.get(), route_now.get().to_path()));
                if !matches!(route, App::Project { .. }) {
                    return AnyView::new(head);
                }
                AnyView::new(Node::new().child(head).child(
                    Outlet::nested(
                        |route: &mut App| match route {
                            App::Project { page, .. } => Some(page),
                            _ => None,
                        },
                        |page: &Page| {
                            let built = Signal::new(page_built_for(page));
                            let page_now = use_route::<Page>();
                            Text(move || format!("{} inside {}", built.get(), page_now.get().to_path()))
                        },
                    )
                    .retention(setup.retention),
                ))
            })
            .with_guard_fn(move |cx: &NavigationContext<'_, App>| {
                redirect(cx.to)
                    .filter(|to| locked.load(Ordering::Relaxed) && to != cx.to)
                    .map_or(GuardDecision::Allow, GuardDecision::Redirect)
            })
            .with_history(WebHistoryAdapter::new("", b.clone()))
            .retention(setup.retention)
        });
        let _ = surface.reconcile(FrameId(1));
        let nav = nav.borrow().unwrap();
        Self { surface, nav, selections, unsaved, asked, frame: Cell::new(1) }
    }

    fn run<T>(&mut self, f: impl FnOnce(Navigator<App>) -> T) -> T {
        let nav = self.nav;
        let out = self.surface.runtime().run(|| f(nav));
        self.frame.set(self.frame.get() + 1);
        let _ = self.surface.reconcile(FrameId(self.frame.get().into()));
        out
    }

    fn at(&mut self) -> String {
        self.run(|nav| nav.current_route().to_path())
    }

    /// The selection as the screen shown now has it.
    fn selection(&mut self) -> Selection {
        let view = self.run(|nav| nav.current_entry().views[0]);
        self.selections.borrow()[&view]
    }

    /// The screen shown now has work that is not saved.
    fn work(&mut self) {
        let view = self.run(|nav| nav.current_entry().views[0]);
        let unsaved = self.unsaved.borrow()[&view];
        self.run(|_| unsaved.set(true));
    }

    /// Leaves the last screen for document `n`, `n` being its place in history as well.
    fn discard_and_go_back_to(&mut self, browser: &Browser, n: u32) {
        let delta = n as isize - browser.cursor() as isize;
        self.travel(browser, delta);
        assert!(self.discard());
        assert_eq!(browser.href(), format!("/doc/{n}"));
    }

    fn questions(&self) -> usize {
        self.asked.borrow().len()
    }

    /// Answers the last question with "discard" and lets the browser follow.
    fn discard(&mut self) -> bool {
        let attempt = self.asked.borrow().last().expect("asked").1.clone();
        let left = self.run(|_| attempt.proceed());
        self.run(|nav| nav.handle_popstate());
        left
    }

    /// The user goes back or forward, and the page hears of it. The second event is that of a step
    /// the router made itself meanwhile.
    fn travel(&mut self, browser: &Browser, delta: isize) {
        browser.go(delta);
        self.run(|nav| nav.handle_popstate());
        self.run(|nav| nav.handle_popstate());
    }

    /// Whether address, route and every screen shown belong together.
    fn check(&mut self, browser: &Browser) -> Result<(), String> {
        let route = self.run(|nav| nav.current_route());
        let shown: Vec<String> = live_texts(self.surface.store()).into_iter().map(|t| t.to_string()).collect();
        let mut wanted = vec![format!("{} at {}", built_for(&route), route.to_path())];
        if let App::Project { page, .. } = &route {
            wanted.push(format!("{} inside {}", page_built_for(page), page.to_path()));
        }
        let href = browser.href();
        if wanted.iter().any(|w| !shown.contains(w)) || href.split('#').next() != Some(&route.to_path()) {
            return Err(format!("address {href}: wanted {wanted:?}, shown {shown:?}"));
        }
        Ok(())
    }
}
