//! Context lookup and router-synchronized navigation helpers for [`DocsState`].

use nativeview_reactive::try_use_context;
use nativeview_router::view_ui::try_use_router;

use crate::route::DocsRoute;

use super::DocsState;

/// Fallible lookup of the enclosing [`DocsState`].
#[inline]
pub fn try_use_docs_state() -> Option<DocsState> {
    try_use_context::<DocsState>()
}

/// Consume the shared reactive [`DocsState`] inside any `nativeview-docs` component.
#[cfg_attr(
    not(test),
    expect(
        clippy::expect_used,
        reason = "panicking context hook mirroring try_use_docs_state() for callers guaranteed inside DocsApp"
    )
)]
pub fn use_docs_state() -> DocsState {
    try_use_context::<DocsState>().expect("use_docs_state called outside DocsApp")
}

/// Navigate both [`DocsState`] and the surrounding `nativeview-router` [`Navigator`](nativeview_router::view_ui::Navigator).
pub fn navigate_to(state: DocsState, route: DocsRoute) {
    let nav_route = route.clone();
    state.update(|s| s.navigate(route));
    if let Some(nav) = try_use_router::<DocsRoute>()
        && nav.current_route() != nav_route
    {
        let _ = nav.push(nav_route);
    }
}

/// Navigate to a route and optional heading anchor across state and router.
pub fn navigate_to_target(
    state: DocsState,
    route: Option<DocsRoute>,
    anchor: Option<String>,
) {
    let nav_route = route.clone();
    state.update(|s| s.navigate_with_anchor(route, anchor));
    if let Some(target) = nav_route
        && let Some(nav) = try_use_router::<DocsRoute>()
        && nav.current_route() != target
    {
        let _ = nav.push(target);
    }
}

/// Sync `DocsAppState::active_route` when `nativeview-router` drives navigation externally (e.g. Back/Forward).
pub fn sync_route_from_router(state: DocsState, route: &DocsRoute) {
    let changed = state.with_untracked(|s| s.active_route != *route);
    if changed {
        state.update(|s| s.navigate(route.clone()));
    }
}
