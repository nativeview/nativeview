//! Wave 8E comprehensive TDD & adversarial edge-case test suite covering direction-aware route
//! transitions, per-route presets, complete stack actions, `get_id`, `NavigationPath` persistence,
//! offscreen `preload`, screen lifecycle & tab-reselect hooks, `TabHistoryMode`, synthetic
//! deep-link back-stack hydration, nested navigator bubbling, 3-column `NavigationSplitView` +
//! trailing `.inspector`, declarative `ScreenChrome` / `.searchable`, and perceived-speed `Link`
//! activation.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_router::{EntryState, HistoryBackend, MemoryHistoryBackend};

/// Shared `Rc<RefCell<MemoryHistoryBackend>>` test adapter reused across parity history tests.
#[derive(Clone)]
pub(super) struct SharedMem(pub(super) Rc<RefCell<MemoryHistoryBackend>>);

impl HistoryBackend for SharedMem {
    fn current_href(&self) -> String {
        self.0.borrow().current_href()
    }
    fn current_state(&self) -> Option<EntryState> {
        self.0.borrow().current_state()
    }
    fn push(&mut self, url: &str, state: &EntryState) -> bool {
        self.0.borrow_mut().push(url, state)
    }
    fn replace(&mut self, url: &str, state: &EntryState) {
        self.0.borrow_mut().replace(url, state)
    }
    fn go(&mut self, delta: isize) {
        self.0.borrow_mut().go(delta);
    }
    fn first_entry_id(&self) -> u64 {
        self.0.borrow().first_entry_id()
    }
    fn scroll_to_anchor(&mut self, id: &str) -> bool {
        self.0.borrow_mut().scroll_to_anchor(id)
    }
    fn scroll_to_top(&mut self) {
        self.0.borrow_mut().scroll_to_top()
    }
}

mod lifecycle_tabs_and_deeplink;
mod regressions;
mod split_chrome_and_link;
mod transitions_and_stack;
mod recipes;
mod swipe;
mod navigators;
mod raw;
