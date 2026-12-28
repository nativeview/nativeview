//! The history of visited pages, which the host ties to the browser's.

use nativeview_router::RouterState;

use crate::route::DocsRoute;
use crate::scroll_spy::PageScroll;

use super::DocsAppState;

impl DocsAppState {
    /// Builder that applies an initial heading anchor slug (e.g. from `--route /docs/foo#bar`
    /// or `nv://open?route=...#bar`) before Frame 1 reconciliation.
    #[must_use]
    pub fn with_initial_anchor(mut self, anchor: Option<String>) -> Self {
        self.jump_to(anchor);
        self
    }

    /// Key of the active history entry (`nativeview_router::RouteEntry::entry_id`).
    #[inline]
    pub fn history_entry(&self) -> u64 {
        self.router.current().entry_id
    }

    /// The history of visited pages.
    #[inline]
    pub fn history(&self) -> &RouterState<DocsRoute> {
        &self.router
    }

    /// Mutable access to [`Self::history`], for the host to tie it to the browser's.
    #[inline]
    pub fn history_mut(&mut self) -> &mut RouterState<DocsRoute> {
        &mut self.router
    }

    /// Back / Forward to history entry `entry` showing `route` (and optional `#anchor`): moves
    /// `self.router` to the matching `entry_id` so `DocsShell`'s scoped `StateSlab` boundary
    /// restores the entry's `ScrollProps` offset and state automatically.
    pub fn restore_history_entry(
        &mut self,
        route: DocsRoute,
        entry: Option<u64>,
        anchor: Option<String>,
    ) {
        let matched = entry.and_then(|key| {
            self.router
                .entries()
                .iter()
                .position(|e| e.entry_id == key)
        });
        if let Some(idx) = matched {
            let delta = idx as isize - self.router.cursor() as isize;
            if delta != 0 {
                let _ = self.router.go(delta);
            }
            let target = self.router.current_route().clone();
            if target != self.active_route {
                self.navigate_inner(target, PageScroll::Keep);
            }
            return;
        }
        // Unstamped / external entry (e.g. native `#fragment` navigation): open a fresh entry.
        let _ = self.router.push(route.clone());
        let scroll = if anchor.is_some() {
            PageScroll::Keep
        } else {
            PageScroll::Top
        };
        if route != self.active_route {
            self.navigate_inner(route, scroll);
        } else if anchor.is_none() {
            self.scroll_spy.request_scroll(0.0);
            self.refresh_scroll_spy_anchor();
        }
        self.jump_to(anchor);
    }
}
