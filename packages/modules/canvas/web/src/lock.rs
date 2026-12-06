//! CSS size locks of auto-sized canvases. When an auto axis would otherwise grow with its own
//! backing store, the painter pins it to the logical size. The lock lives here, in Rust, and
//! reaches the element's `style` through `WebTableSystem::write_inline_css`, so the core's single
//! inline-style write carries it and never drops it; the DOM is never used as storage or read
//! back ([INV:web-no-dom-readback]). The painter applies a new lock through CSSOM immediately.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;

use nativeview_store::NodeId;

/// The pinned CSS width / height in px (`None`: that axis is free).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct CssLock {
    pub(crate) w: Option<f64>,
    pub(crate) h: Option<f64>,
}

thread_local! {
    static LOCKS: RefCell<HashMap<(u64, NodeId), CssLock>> = RefCell::new(HashMap::new());
}

pub(crate) fn get(system: u64, node: NodeId) -> CssLock {
    LOCKS.with_borrow(|m| m.get(&(system, node)).copied().unwrap_or_default())
}

pub(crate) fn update(system: u64, node: NodeId, f: impl FnOnce(&mut CssLock)) {
    LOCKS.with_borrow_mut(|m| {
        let lock = m.entry((system, node)).or_default();
        f(lock);
        if *lock == CssLock::default() {
            m.remove(&(system, node));
        }
    });
}

pub(crate) fn forget(system: u64, node: NodeId) {
    LOCKS.with_borrow_mut(|m| m.remove(&(system, node)));
}

pub(crate) fn forget_system(system: u64) {
    LOCKS.with_borrow_mut(|m| m.retain(|&(s, _), _| s != system));
}

/// Appends the lock's declarations to the node's inline style.
pub(crate) fn write_css(system: u64, node: NodeId, out: &mut String) {
    let lock = get(system, node);
    if let Some(w) = lock.w {
        let _ = write!(out, "width:{w}px;");
    }
    if let Some(h) = lock.h {
        let _ = write!(out, "height:{h}px;");
    }
}
