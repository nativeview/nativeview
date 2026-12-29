//! Router-level deduplicated route prefetching (`RouterPrefetch`, `PrefetchFn`) shared by
//! [`super::RouterProvider`], [`super::Tabs`], [`super::Navigator::prefetch`], and [`super::Link`].

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_reactive::{on_cleanup_in_scope, spawn_in_scope, ScopeId, Signal, Task};

use crate::route::Routable;

/// Maximum canonical URIs tracked per navigation revision before evicting oldest entries.
const MAX_SEEN_URIS: usize = 64;

/// Router-level prefetch handler invoked with the router's owning scope and target route.
pub(crate) type PrefetchFn<R> = Rc<dyn Fn(ScopeId, R)>;

struct SeenState {
    rev: u64,
    uris: Vec<String>,
}

/// Context provided by [`super::RouterProvider`] and [`super::Tabs`] to deduplicate route
/// prefetches across sibling [`super::Link`]s and imperative [`super::Navigator::prefetch`] calls.
pub(crate) struct RouterPrefetch<R: Routable> {
    scope: ScopeId,
    rev: Signal<u64>,
    handler: Option<PrefetchFn<R>>,
    seen: Rc<RefCell<SeenState>>,
}

impl<R: Routable> Clone for RouterPrefetch<R> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            scope: self.scope,
            rev: self.rev,
            handler: self.handler.as_ref().map(Rc::clone),
            seen: Rc::clone(&self.seen),
        }
    }
}

impl<R: Routable> RouterPrefetch<R> {
    pub(crate) fn new(scope: ScopeId, rev: Signal<u64>, handler: Option<PrefetchFn<R>>) -> Self {
        let initial_rev = rev.peek();
        Self {
            scope,
            rev,
            handler,
            seen: Rc::new(RefCell::new(SeenState {
                rev: initial_rev,
                uris: Vec::new(),
            })),
        }
    }

    #[inline]
    pub(crate) fn has_handler(&self) -> bool {
        self.handler.is_some()
    }

    /// Prefetches any split chunk declared on `route` and invokes the router's registered
    /// `on_prefetch` / `on_prefetch_async` handler at most once per canonical route URI within the
    /// current navigation revision.
    pub(crate) fn prefetch(&self, route: &R) {
        if let Some(chunk_id) = route.split_chunk_id() {
            nativeview_view::prefetch_split_chunk(chunk_id);
        }
        let Some(handler) = &self.handler else {
            return;
        };
        let uri = route.to_path();
        let Ok(cur_rev) = self.rev.try_peek() else {
            return;
        };
        {
            let mut seen = self.seen.borrow_mut();
            if seen.rev != cur_rev {
                seen.rev = cur_rev;
                seen.uris.clear();
            }
            if seen.uris.iter().any(|u| u == &uri) {
                return;
            }
            if seen.uris.len() >= MAX_SEEN_URIS {
                seen.uris.remove(0);
            }
            seen.uris.push(uri);
        }
        handler(self.scope, route.clone());
    }
}

/// Wraps a synchronous prefetch callback into a [`PrefetchFn<R>`].
pub(crate) fn sync_prefetch<R: Routable>(load: impl Fn(&R) + 'static) -> PrefetchFn<R> {
    Rc::new(move |_scope, route| load(&route))
}

/// Wraps an async prefetch callback into a cancel-safe, in-flight-deduplicated [`PrefetchFn<R>`]
/// whose tasks are owned by the router's scope and cancelled on dispose.
pub(crate) fn async_prefetch<R: Routable>(load: impl AsyncFn(R) + 'static) -> PrefetchFn<R> {
    let load = Rc::new(load);
    let tasks: Rc<RefCell<Vec<(String, Task)>>> = Rc::new(RefCell::new(Vec::new()));
    let cleanup_registered = std::cell::Cell::new(false);
    Rc::new(move |scope, route| {
        if !cleanup_registered.replace(true) {
            let cleanup_tasks = Rc::clone(&tasks);
            on_cleanup_in_scope(scope, move || {
                for (_, task) in cleanup_tasks.borrow_mut().drain(..) {
                    task.cancel();
                }
            });
        }
        let uri = route.to_path();
        {
            let mut active = tasks.borrow_mut();
            active.retain(|(_, t)| t.is_alive());
            if active.iter().any(|(u, _)| u == &uri) {
                return;
            }
        }
        let load_fn = Rc::clone(&load);
        if let Some(task) = spawn_in_scope(scope, async move { load_fn(route).await }) {
            let mut active = tasks.borrow_mut();
            if active.len() >= MAX_SEEN_URIS {
                let (_, evicted) = active.remove(0);
                evicted.cancel();
            }
            active.push((uri, task));
        }
    })
}

/// Shared `on_prefetch` / `on_prefetch_async` builder methods for [`super::RouterProvider`] and
/// [`super::Tabs`].
macro_rules! prefetch_builders {
    () => {
        /// Registers a router-level synchronous prefetch handler invoked when [`Link`] triggers
        /// prefetch intent or [`Navigator::prefetch`] is called (deduplicated per route).
        pub fn on_prefetch(mut self, load: impl Fn(&R) + 'static) -> Self {
            self.subtree.prefetch = Some($crate::view_ui::prefetch::sync_prefetch(load));
            self
        }

        /// Registers a router-level async prefetch handler spawned in the router's scope and
        /// deduplicated per route across sibling [`Link`]s.
        pub fn on_prefetch_async(mut self, load: impl AsyncFn(R) + 'static) -> Self {
            self.subtree.prefetch = Some($crate::view_ui::prefetch::async_prefetch(load));
            self
        }
    };
}
pub(crate) use prefetch_builders;
