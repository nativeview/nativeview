//! Offscreen route preloading queue ([`PreloadQueue`]) connecting [`super::Navigator::preload`]
//! to [`crate::view_ui::retention::RetainedOutlet`].
//!
//! Preloaded routes mount offscreen in `SlotDisplayMode::Suspended`, strictly bounded by the
//! outlet's [`crate::RetentionPolicy`] LRU budget and OS memory-pressure eviction, and promote
//! instantaneously with zero remounts when pushed.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_hash::xxh64;
use nativeview_reactive::{ScopeId, Signal};

use crate::route::Routable;
use crate::stack::ViewId;

const MAX_PENDING_PRELOADS: usize = 32;

/// Computes the deterministic canonical preload key for `(route, instance_id)` using `xxh64`.
#[inline]
pub(crate) fn route_preload_key<R: Routable>(route: &R, instance_id: Option<&str>) -> u64 {
    let path = route.to_path();
    let mut key = xxh64(path.as_bytes(), 0x5052_454C_4F41_4401);
    if let Some(id) = instance_id {
        key = xxh64(id.as_bytes(), key ^ 0x9E37_79B9_7F4A_7C15);
    }
    key
}

/// One queued offscreen preload request.
#[derive(Clone)]
pub(crate) struct PreloadRequest<R: Routable> {
    pub(crate) key: u64,
    pub(crate) route: R,
    pub(crate) instance_id: Option<String>,
}

struct PreloadInner<R: Routable> {
    pending: RefCell<Vec<PreloadRequest<R>>>,
    warm: RefCell<Vec<(u64, ViewId)>>,
}

/// Router-scoped offscreen preload coordination queue.
pub(crate) struct PreloadQueue<R: Routable> {
    rev: Signal<u64>,
    inner: Rc<PreloadInner<R>>,
}

impl<R: Routable> Clone for PreloadQueue<R> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            rev: self.rev,
            inner: Rc::clone(&self.inner),
        }
    }
}

impl<R: Routable> PreloadQueue<R> {
    pub(crate) fn new_in_scope(scope: ScopeId) -> Self {
        Self {
            rev: Signal::new_in_scope(scope, 0),
            inner: Rc::new(PreloadInner {
                pending: RefCell::new(Vec::new()),
                warm: RefCell::new(Vec::new()),
            }),
        }
    }

    /// Subscribes the calling reactive effect to new preload requests.
    #[inline]
    pub(crate) fn track(&self) {
        let _ = self.rev.get();
    }

    fn bump(&self) {
        if let Ok(cur) = self.rev.try_peek() {
            let _ = self.rev.try_set(cur.wrapping_add(1));
        }
    }

    /// Queues `route` (with optional `instance_id`) for offscreen pre-mounting unless already
    /// warm or already queued.
    pub(crate) fn enqueue(&self, route: R, instance_id: Option<String>) -> bool {
        let key = route_preload_key(&route, instance_id.as_deref());
        if self.inner.warm.borrow().iter().any(|(k, _)| *k == key) {
            return false;
        }
        let mut pending = self.inner.pending.borrow_mut();
        if pending.iter().any(|req| req.key == key) {
            return false;
        }
        if pending.len() >= MAX_PENDING_PRELOADS {
            pending.remove(0);
        }
        pending.push(PreloadRequest {
            key,
            route,
            instance_id,
        });
        drop(pending);
        self.bump();
        true
    }

    /// Drains all queued preload requests for the outlet to process.
    pub(crate) fn drain_pending(&self) -> Vec<PreloadRequest<R>> {
        std::mem::take(&mut *self.inner.pending.borrow_mut())
    }

    /// Records that `key` is mounted warm offscreen under `view`.
    pub(crate) fn record_warm(&self, key: u64, view: ViewId) {
        let mut warm = self.inner.warm.borrow_mut();
        warm.retain(|(k, v)| *k != key && *v != view);
        warm.push((key, view));
    }

    /// Claims and removes a warm offscreen `ViewId` matching `key` for instant promotion.
    pub(crate) fn take_warm(&self, key: u64) -> Option<ViewId> {
        let mut warm = self.inner.warm.borrow_mut();
        let pos = warm.iter().position(|(k, _)| *k == key)?;
        Some(warm.remove(pos).1)
    }

    /// Returns `true` when `view` is currently tracked as a warm offscreen preloaded slot.
    pub(crate) fn contains_warm(&self, view: &ViewId) -> bool {
        self.inner.warm.borrow().iter().any(|(_, v)| v == view)
    }

    /// Drops any recorded warm entries that were evicted from the outlet's `RetainSet`.
    pub(crate) fn retain_warm(&self, mut is_still_hidden: impl FnMut(&ViewId) -> bool) {
        self.inner.warm.borrow_mut().retain(|(_, v)| is_still_hidden(v));
    }

    /// Returns `true` when `route` (with optional `instance_id`) is currently mounted warm
    /// offscreen or queued for immediate pre-mount.
    pub(crate) fn is_preloaded(&self, route: &R, instance_id: Option<&str>) -> bool {
        let key = route_preload_key(route, instance_id);
        self.inner.warm.borrow().iter().any(|(k, _)| *k == key)
            || self.inner.pending.borrow().iter().any(|req| req.key == key)
    }

    /// Returns the number of currently mounted warm offscreen slots.
    pub(crate) fn warm_count(&self) -> usize {
        self.inner.warm.borrow().len()
    }

    /// Clears queued preload requests (already-mounted slots remain governed by `RetentionPolicy`).
    pub(crate) fn clear_pending(&self) {
        self.inner.pending.borrow_mut().clear();
    }
}
