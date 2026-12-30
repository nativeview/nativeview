//! Shared router subtree mounting, initial/hydrated route resolution, and `wasm32` popstate
//! drain-hook helpers backing [`super::RouterProvider`] and [`super::Tabs`].

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
use std::cell::Cell;
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
use std::rc::Rc;

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
use nativeview_reactive::{current_surface_waker, register_drain_hook, SurfaceWaker};
use nativeview_interop::traits::{use_trait, ReducedMotion};
use nativeview_reactive::{create_effect_in_scope, provide_context_in_scope, ScopeId};
use nativeview_view::{AnyView, ChildTarget, MountCx, View};

use crate::gesture::EdgeSwipeConfig;
use crate::route::{Routable, RouteTransition};
use crate::stack::{encode_navigation_path_with_limits, PathPersistence, RouterState};
use crate::web::{HistoryBackend, WebHistoryAdapter};

use super::back::{BackGestureState, SystemBackBridge};
use super::elements::{
    make_modal_context, make_outlet_context, wrap_outlet_devtools, ModalHost, Outlet,
};
use super::hero::HeroRegistry;
use super::retention::{
    RetentionPolicy, ScreenBoundaries, ScreenBuilder, TransitionResolver, DEFAULT_DETAIL_PCT,
};
use super::{Navigator, RouteRenderer};

pub(crate) struct SubtreeMount<R: Routable> {
    pub(crate) render: RouteRenderer<R>,
    pub(crate) render_modal: Option<RouteRenderer<R>>,
    pub(crate) render_forbidden: Option<RouteRenderer<R>>,
    pub(crate) retention: RetentionPolicy,
    pub(crate) boundaries: ScreenBoundaries,
    pub(crate) system_back: bool,
    pub(crate) edge_swipe: Option<EdgeSwipeConfig>,
    pub(crate) prefetch: Option<super::prefetch::PrefetchFn<R>>,
    pub(crate) default_transition: RouteTransition,
    pub(crate) transition_for: Option<TransitionResolver<R>>,
    pub(crate) detail_pct: u8,
    pub(crate) path_persistence: Option<PathPersistence>,
    pub(crate) child: Option<AnyView>,
}

impl<R: Routable> SubtreeMount<R> {
    pub(super) fn new<V: View + 'static>(
        render: impl Fn(&R) -> V + 'static,
        retention: RetentionPolicy,
    ) -> Self {
        Self {
            render: RouteRenderer::new(render),
            render_modal: None,
            render_forbidden: None,
            retention,
            boundaries: ScreenBoundaries::default(),
            system_back: true,
            edge_swipe: None,
            prefetch: None,
            default_transition: RouteTransition::Default,
            transition_for: None,
            detail_pct: DEFAULT_DETAIL_PCT,
            path_persistence: None,
            child: None,
        }
    }
}

/// Provides shared navigation contexts (`BackGestureState`, `HeroRegistry`, `Outlet`, optional
/// `ModalHost`) and mounts `SystemBackBridge` plus the router subtree.
pub(crate) fn mount_router_subtree<R: Routable>(
    router_scope: ScopeId,
    nav: Navigator<R>,
    subtree: SubtreeMount<R>,
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
) {
    let config = subtree.edge_swipe.unwrap_or_default();
    let gesture = BackGestureState::new_in_scope(
        router_scope,
        config,
        nav.action,
        nav.direction,
        subtree.edge_swipe.is_some(),
    );
    let hero = HeroRegistry::new_in_scope(router_scope);
    hero.attach_to_surface(cx);
    create_effect_in_scope(router_scope, move || {
        let reduced = config.reduced_motion || use_trait::<ReducedMotion>();
        let rtl = config.rtl || use_trait::<nativeview_interop::traits::Locale>().is_rtl();
        gesture.set_config(config.rtl(rtl).reduced_motion(reduced));
        hero.set_reduced_motion(reduced);
    });
    provide_context_in_scope(router_scope, gesture);
    let held = nativeview_reactive::Memo::new_in_scope(router_scope, move || nav.has_unsaved());
    provide_context_in_scope(router_scope, super::hero_transition::DismissGuard(held));
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    {
        // A paused screen cannot tear down its own beforeunload listener. The router
        // tracks which screens are shown and owns exactly one listener.
        let question = std::cell::RefCell::new(None);
        create_effect_in_scope(router_scope, move || {
            if held.get() {
                question.borrow_mut().get_or_insert_with(crate::web::CloseQuestion::new);
            } else {
                question.take();
            }
        });
    }
    provide_context_in_scope(router_scope, hero);
    let router_prefetch = super::prefetch::RouterPrefetch::new(router_scope, nav.rev, subtree.prefetch);
    nav.set_prefetch(router_prefetch.clone());
    provide_context_in_scope(router_scope, router_prefetch);
    provide_context_in_scope(
        router_scope,
        make_outlet_context(
            nav,
            ScreenBuilder {
                renderer: subtree.render,
                boundaries: subtree.boundaries,
                wrap_devtools: wrap_outlet_devtools::<R>,
            },
            subtree.retention,
            subtree.edge_swipe.is_some(),
            gesture,
            subtree.render_forbidden,
            subtree.default_transition,
            subtree.transition_for,
            subtree.detail_pct,
        ),
    );
    if let Some(persist) = subtree.path_persistence {
        create_effect_in_scope(router_scope, move || {
            let _ = nav.rev.get();
            let path = nav.to_navigation_path(persist.schema_version);
            if let Ok(bytes) = encode_navigation_path_with_limits(&path, persist.limits) {
                let _ = persist.storage.save(&persist.key, &bytes);
            }
        });
    }
    let has_modal = subtree.render_modal.is_some();
    if let Some(modal_renderer) = subtree.render_modal {
        provide_context_in_scope(
            router_scope,
            make_modal_context(nav, modal_renderer),
        );
    }

    super::closing::ask_before_window_closes(nav);
    if subtree.system_back {
        SystemBackBridge::new(router_scope, nav, gesture).mount(cx, target);
    }
    match subtree.child {
        Some(child) => child.mount(cx, target),
        None if has_modal => (Outlet::new(), ModalHost::new()).mount(cx, target),
        None => Outlet::new().mount(cx, target),
    }
}

/// Evaluates initial/restored routing on a plain [`RouterState`] AFTER all guards are attached.
/// Returns `Some(route)` when a guard denied the initial route with 403 Forbidden.
pub(crate) fn apply_initial_or_restored<R: Routable>(
    router: &mut RouterState<R>,
    hydrated_uri: Option<&str>,
) -> Option<R> {
    if let Some(uri) = hydrated_uri
        && let Some(restored) = R::parse_uri(uri)
    {
        if (!router.guards().is_empty() || &restored != router.current_route())
            && matches!(
                router.replace(restored.clone()),
                Err(crate::stack::NavigationError::Forbidden)
            )
        {
            return Some(restored);
        }
        return None;
    }
    if !router.guards().is_empty() {
        let initial = router.current_route().clone();
        if matches!(
            router.replace(initial.clone()),
            Err(crate::stack::NavigationError::Forbidden)
        ) {
            return Some(initial);
        }
    }
    None
}

/// Evaluates initial/restored routing on a history-backed [`RouterState`] AFTER all guards are
/// attached, preserving `#anchor` fragments and scroll-to-anchor on cold loads while honoring
/// `StateSlab` snapshot rehydration. Returns `Some(route)` if a guard denied with 403 Forbidden.
pub(crate) fn apply_history_initial_or_restored<R: Routable, H: HistoryBackend>(
    router: &mut RouterState<R>,
    adapter: &mut WebHistoryAdapter<R, H>,
    hydrated_uri: Option<&str>,
) -> Option<R> {
    if let Some(uri) = hydrated_uri
        && let Some(restored) = R::parse_uri(uri)
    {
        let mut forbidden = None;
        if (!router.guards().is_empty() || &restored != router.current_route())
            && matches!(
                router.replace(restored.clone()),
                Err(crate::stack::NavigationError::Forbidden)
            )
        {
            forbidden = Some(restored);
        }
        adapter.resume(router);
        adapter.write_current(router);
        adapter.sync_effective_head(router.modals(), router.current_route());
        return forbidden;
    }

    if adapter.initial_route().is_none() && !router.guards().is_empty() {
        let initial = router.current_route().clone();
        let forbidden = matches!(
            router.replace(initial.clone()),
            Err(crate::stack::NavigationError::Forbidden)
        )
        .then_some(initial);
        adapter.resume(router);
        adapter.write_current(router);
        adapter.sync_effective_head(router.modals(), router.current_route());
        forbidden
    } else {
        match adapter.apply_initial_route_checked(router) {
            Err((target, crate::stack::NavigationError::Forbidden)) => Some(target),
            _ => None,
        }
    }
}

/// Installs a pre-poll drain hook bound to `scope` so external `popstate` callbacks defer
/// `nav.handle_popstate()` safely into the entered runtime on the next `poll_work` cycle.
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub(crate) fn install_popstate_drain_hook<R: Routable>(
    scope: ScopeId,
    nav: Navigator<R>,
) -> (Rc<Cell<bool>>, SurfaceWaker) {
    let pending = Rc::new(Cell::new(false));
    let pending_for_hook = Rc::clone(&pending);
    let waker = current_surface_waker();
    let _ = register_drain_hook(scope, move || {
        if pending_for_hook.replace(false) {
            let _ = nav.handle_popstate();
        }
    });
    (pending, waker)
}

/// Keeps the scroll offsets of every entry while the page is away (a reload, a visit to another
/// site), and brings back those of an earlier document of this tab.
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub(crate) fn keep_scroll_in_session(scroll: super::nav::ScrollHistory) {
    const KEY: &str = "nv.router.scroll";
    let storage = || web_sys::window().and_then(|w| w.session_storage().ok().flatten());
    if let Some(saved) = storage().and_then(|s| s.get_item(KEY).ok().flatten()) {
        scroll.decode(&saved);
    }
    let listener = crate::web::on_page_hide(move || {
        if let Some(storage) = storage() {
            // A full or forbidden storage only costs the offsets.
            let _ = storage.set_item(KEY, &scroll.encode());
        }
    });
    nativeview_reactive::on_cleanup(move || drop(listener));
}
