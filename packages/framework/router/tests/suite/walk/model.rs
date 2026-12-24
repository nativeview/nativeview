//! Random walks against a plain model of a browser's history.
//!
//! `NV_ROUTER_WALKS` sets how many walks each test makes.

use super::*;

#[derive(Clone, Debug)]
enum Op {
    Push(App),
    Replace(App),
    Select(u32),
    PushSelection(u32),
    Travel(isize),
    Reload,
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }

    fn route(&mut self) -> App {
        match self.below(8) {
            0 => App::Home,
            1..=3 => App::Doc { n: self.below(2) as u32, sel: (self.below(2) == 0).then(|| self.below(3) as u32) },
            4 => App::Project { id: self.below(2) as u32, page: Page::Overview },
            5 | 6 => file(self.below(2) as u32, self.below(2) as u32),
            _ => App::NotFound { path: Some("no/where".into()) },
        }
    }

    fn ops(&mut self, kinds: &[u8]) -> Vec<Op> {
        (0..3 + self.below(22))
            .map(|_| match kinds[self.below(kinds.len())] {
                b'p' => Op::Push(self.route()),
                b'r' => Op::Replace(self.route()),
                b's' => Op::Select(self.below(4) as u32),
                b'S' => Op::PushSelection(self.below(4) as u32),
                b't' => Op::Travel([-1, 1, -2, 2, -3][self.below(5)]),
                b'R' => Op::Reload,
                kind => panic!("no such step: {kind}"),
            })
            .collect()
    }
}

/// The history as it should be.
struct Model {
    entries: Vec<App>,
    at: usize,
    redirect: fn(&App) -> Option<App>,
}

impl Model {
    fn resolve(&self, route: App) -> App {
        (self.redirect)(&route).unwrap_or(route)
    }
    fn push(&mut self, route: App) {
        let route = self.resolve(route);
        if self.entries[self.at] != route {
            self.entries.truncate(self.at + 1);
            self.entries.push(route);
            self.at += 1;
        }
    }
    fn go(&mut self, delta: isize) -> bool {
        let Some(at) = self.at.checked_add_signed(delta).filter(|&at| at < self.entries.len()) else { return false };
        self.at = at;
        self.entries[at] = self.resolve(self.entries[at].clone());
        true
    }
}

fn walk(ops: &[Op], setup: &Setup) -> Result<(), String> {
    let browser = Browser::new("/");
    let mut app = Running::open(&browser, setup);
    let mut model = Model { entries: vec![App::Home], at: 0, redirect: setup.redirect };
    for (step, op) in ops.iter().enumerate() {
        match op.clone() {
            Op::Push(route) => {
                app.run(|nav| nav.push(route.clone())).unwrap();
                model.push(route);
            }
            Op::Replace(route) => {
                app.run(|nav| nav.replace(route.clone())).unwrap();
                model.entries[model.at] = model.resolve(route);
            }
            Op::Select(value) | Op::PushSelection(value) => {
                let App::Doc { n, .. } = model.entries[model.at] else { continue };
                let (route, selection) = (App::Doc { n, sel: Some(value) }, app.selection());
                if matches!(op, Op::Select(_)) {
                    assert!(app.run(|_| selection.set(Some(value))), "{step} {op:?}");
                    model.entries[model.at] = model.resolve(route);
                } else {
                    assert!(app.run(|_| selection.push(Some(value))), "{step} {op:?}");
                    model.push(route);
                }
            }
            Op::Travel(delta) => {
                if model.go(delta) {
                    app.travel(&browser, delta);
                }
            }
            Op::Reload => {
                drop(app);
                app = Running::open(&browser, setup);
            }
        }
        let wanted: Vec<String> = model.entries.iter().map(App::to_path).collect();
        if (browser.entries(), browser.cursor()) != (wanted.clone(), model.at) {
            return Err(format!("{step} {op:?}: wanted {wanted:?} at {}, is {:?} at {}", model.at, browser.entries(), browser.cursor()));
        }
        app.check(&browser).map_err(|err| format!("{step} {op:?}: {err}"))?;
    }
    Ok(())
}

/// Walks with steps of the given `kinds`; panics with the shortest walk that goes wrong.
fn walks(kinds: &[u8], setup: &Setup) {
    let count: usize = std::env::var("NV_ROUTER_WALKS").ok().and_then(|n| n.parse().ok()).unwrap_or(150);
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ kinds.len() as u64);
    for _ in 0..count {
        let mut ops = rng.ops(kinds);
        let Err(mut err) = walk(&ops, setup) else { continue };
        let mut i = 0;
        while i < ops.len() {
            let mut fewer = ops.clone();
            fewer.remove(i);
            match walk(&fewer, setup) {
                Err(shorter) => (ops, err, i) = (fewer, shorter, 0),
                Ok(()) => i += 1,
            }
        }
        panic!("{ops:?}\n{err}");
    }
}

const KEPT: RetentionPolicy = RetentionPolicy::KeepStack { max_alive: 3 };
const EVERY_STEP: &[u8] = b"pprsStttR";

#[test]
fn every_way_through_history_ends_where_a_browser_would() {
    walks(EVERY_STEP, &Setup::default());
}

#[test]
fn kept_screens_follow_history_too() {
    walks(EVERY_STEP, &Setup { retention: KEPT, ..Setup::default() });
}

#[test]
fn redirects_never_show_one_page_under_the_address_of_another() {
    for retention in [RetentionPolicy::Unmount, KEPT] {
        let redirect: fn(&App) -> Option<App> = |to| match to {
            App::Doc { n: 1, sel: Some(_) } => Some(App::Login),
            App::Project { id: 1, page: Page::File { n } } => Some(file(0, *n)),
            _ => None,
        };
        walks(EVERY_STEP, &Setup { retention, redirect, ..Setup::default() });
    }
}
