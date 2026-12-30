//! [`RouteScope`]: the route a view belongs to, and reading and changing its parts.

use std::any::Any;
use std::rc::Rc;

use nativeview_reactive::{try_use_context, untrack, LocalSignal, Memo, ScopeId};

use crate::route::{Routable, RoutePresentation};
use crate::stack::{HistoryMode, NavigationError, RouteEntry};

use super::Navigator;

/// Where [`RouteOps::navigate`] takes a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Destination {
    History(HistoryMode),
    Modal,
}

/// What a view can do with routes of type `R`, at the level it is mounted.
pub(crate) trait RouteOps<R: Routable> {
    /// Address of `route` for the `href` of a link. Tracks the reader: the address of a page inside
    /// of a frame has the state of the frame as well.
    fn href(&self, route: &R) -> String;
    /// The entry so many steps back, within the frame that owns this screen.
    fn below(&self, _steps: isize) -> Option<RouteEntry<R>> { None }
    /// Pops the enclosing navigation stack by one entry.
    fn pop(&self) -> Result<(), NavigationError> { Err(NavigationError::CannotPopRoot) }
    /// Synchronously predicts whether a Back pop is permitted by guards.
    fn can_pop_sync(&self) -> bool { false }
    /// Whether a modal overlay is currently active above this router.
    fn has_modal(&self) -> bool { false }
    fn navigate(&self, route: R, to: Destination) -> Result<(), NavigationError>;
    /// Warms `route` offscreen via the enclosing navigator's preload queue when supported.
    fn preload(&self, _route: R) {}
    /// Changes the current route in place. Refused when the view it is for is not shown.
    fn edit(&self, mode: HistoryMode, f: &mut dyn FnMut(&mut R)) -> Result<(), NavigationError>;
    /// The part of type `R` of a route of the outermost type.
    fn part_of(&self, outermost: &dyn Any) -> Option<R>;
}

/// The entry that stays beside a [`RoutePresentation::Split`] detail: the closest one `below` that is no detail itself.
pub(crate) fn primary_of<R: Routable>(below: impl Fn(isize) -> Option<RouteEntry<R>>) -> Option<RouteEntry<R>> {
    (1..).map_while(below).find(|entry| entry.route.presentation() != RoutePresentation::Split)
}

impl<R: Routable> Navigator<R> {
    /// Returns the route that stays beside the active one, or comes back beside the next, if the active one is a
    /// [`RoutePresentation::Split`] detail. People who came from outside have none.
    pub fn primary_route(&self) -> Option<R> {
        let is_detail = self.current_route().presentation() == RoutePresentation::Split;
        is_detail.then(|| self.primary_entry()).flatten().map(|entry| entry.route)
    }

    /// The entry that stays beside the active one if that is a detail, see [`primary_of`].
    pub(crate) fn primary_entry(&self) -> Option<RouteEntry<R>> {
        self.with_driver(|d| primary_of(|steps| d.entry_at(-steps)))
    }
}

/// The route of type `R` at the current place in the tree.
///
/// Inside an outlet this is the route of the screen itself, not of whatever is shown now: a screen
/// kept alive in the background keeps its own route, and can no longer change the address.
pub(crate) struct RouteScope<R: Routable> {
    pub(crate) entry: LocalSignal<RouteEntry<R>>,
    pub(crate) ops: LocalSignal<Rc<dyn RouteOps<R>>>,
}

impl<R: Routable> Copy for RouteScope<R> {}

impl<R: Routable> Clone for RouteScope<R> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: Routable> RouteScope<R> {
    pub(crate) fn new_in_scope(
        scope: ScopeId,
        entry: RouteEntry<R>,
        ops: Rc<dyn RouteOps<R>>,
    ) -> Self {
        Self {
            entry: LocalSignal::new_in_scope(scope, entry),
            ops: LocalSignal::new_in_scope(scope, ops),
        }
    }

    /// Updates the entry, notifying readers only if it changed.
    pub(crate) fn show(&self, entry: &RouteEntry<R>) {
        if self.entry.with_untracked(|e| e != entry) {
            self.entry.set(entry.clone());
        }
    }

    /// `None` once the view it belongs to has ended.
    pub(crate) fn ops(&self) -> Option<Rc<dyn RouteOps<R>>> {
        self.ops.try_with_untracked(Rc::clone).ok()
    }
}

pub(crate) fn try_use_route_scope<R: Routable>() -> Option<RouteScope<R>> {
    try_use_context::<RouteScope<R>>()
}

pub(super) fn use_route_scope<R: Routable>() -> RouteScope<R> {
    try_use_route_scope::<R>()
        .expect("no router of this route type above (RouterProvider, Tabs or a nested Outlet)")
}

/// Returns a reactive [`Memo<R>`] of the route this view belongs to: its own screen's route inside
/// an outlet, the active route outside of one.
///
/// It changes with every part of the address. Read a single part with [`use_params`] or
/// [`use_url_state`] so that only changes of that part reach the view.
pub fn use_route<R: Routable>() -> Memo<R> {
    use_params::<R, R>(R::clone)
}

/// Returns a reactive [`Memo<Option<String>>`] of this screen entry's per-instance identity key
/// (`get_id` / [`crate::RouteEntry::instance_id`]).
pub fn use_route_instance_id<R: Routable>() -> Memo<Option<String>> {
    let entry = use_route_scope::<R>().entry;
    Memo::new(move || entry.with(|e| e.instance_id.clone()))
}

/// Returns a reactive [`Memo<P>`] of a part of the route this view belongs to. Its readers update
/// only when `extract` returns something else.
pub fn use_params<R: Routable, P: PartialEq + Clone + 'static>(
    extract: impl Fn(&R) -> P + 'static,
) -> Memo<P> {
    let entry = use_route_scope::<R>().entry;
    Memo::new(move || entry.with(|e| extract(&e.route)))
}

/// Selects a part of a route, or `None` for routes that do not have it.
pub type RoutePart<R, T> = fn(&mut R) -> Option<&mut T>;

/// One part of the address as readable and writable state. Created by [`use_url_state`].
pub struct UrlState<R: Routable, T: 'static> {
    scope: RouteScope<R>,
    part: RoutePart<R, T>,
    value: Memo<Option<T>>,
}

impl<R: Routable, T> Copy for UrlState<R, T> {}

impl<R: Routable, T> Clone for UrlState<R, T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: Routable, T: PartialEq + Clone + 'static> UrlState<R, T> {
    /// The value, or `None` while the route does not have this part. Tracks the reader.
    #[inline]
    pub fn try_get(self) -> Option<T> {
        self.value.get()
    }

    /// The value, or `T::default()` while the route does not have this part. Tracks the reader.
    #[inline]
    pub fn get(self) -> T
    where
        T: Default,
    {
        self.try_get().unwrap_or_default()
    }

    #[inline]
    fn write_value(self, mode: HistoryMode, value: T) -> bool {
        if self.scope.ops().is_none() {
            return false;
        }
        if untrack(|| self.value.try_with(|cur| cur.as_ref() == Some(&value)).unwrap_or(false)) {
            return true;
        }
        self.update(mode, |v| *v = value.clone())
    }

    /// Changes the value in the current history entry: Back leaves the view. For a selection, a
    /// filter, a sort order. Zero allocations when `value` already matches the current state.
    ///
    /// Returns whether the address has the value now. It has not when the route lacks this part,
    /// a guard refused, or this view is no longer the one shown (or has ended).
    #[inline]
    pub fn set(self, value: T) -> bool {
        self.write_value(HistoryMode::Replace, value)
    }

    /// Changes the value in a new history entry: Back returns to the old one. For switching a tab
    /// or a panel. Changes made before the next update of the view make one entry together.
    /// Zero allocations when `value` already matches the current state.
    #[inline]
    pub fn push(self, value: T) -> bool {
        self.write_value(HistoryMode::Push, value)
    }

    /// Changes the value in place with `f`.
    pub fn update(self, mode: HistoryMode, f: impl Fn(&mut T)) -> bool {
        let mut found = false;
        let Some(ops) = self.scope.ops() else { return false };
        let done = ops.edit(mode, &mut |route| {
            if let Some(value) = (self.part)(route) {
                found = true;
                f(value);
            }
        });
        done.is_ok() && found
    }
}

/// One part of the address as state: a query parameter, or the fragment.
///
/// Only readers of this part update when it changes; no view is rebuilt, so inputs, focus and
/// scroll offsets stay.
///
/// ```rust
/// use nativeview_router::{define_routes, use_url_state};
///
/// define_routes! {
///     pub enum AppRoute {
///         #[route("/documents")]
///         Documents { #[query] selected: Option<u64> },
///     }
/// }
///
/// fn row_pressed(id: u64) {
///     let selected = use_url_state(|route: &mut AppRoute| match route {
///         AppRoute::Documents { selected } => Some(selected),
///     });
///     selected.set(Some(id));
/// }
/// ```
pub fn use_url_state<R: Routable, T: PartialEq + Clone + 'static>(
    part: RoutePart<R, T>,
) -> UrlState<R, T> {
    let scope = use_route_scope::<R>();
    let value = Memo::new(move || {
        // `part` selects mutably so that one function serves reading and writing.
        let mut route = scope.entry.with(|e| e.route.clone());
        part(&mut route).cloned()
    });
    UrlState { scope, part, value }
}

/// A single-valued query field in the current route's canonical address.
/// Edits use the route parser, preserving unrelated fields and fragments.
pub struct SearchParam<R: Routable> {
    scope: RouteScope<R>,
    key: &'static str,
    value: Memo<Option<String>>,
}

impl<R: Routable> Copy for SearchParam<R> {}
impl<R: Routable> Clone for SearchParam<R> {
    fn clone(&self) -> Self { *self }
}

/// Select a query field by its public URL name. Use [`use_url_state`] for typed fields.
pub fn use_search_param<R: Routable>(key: &'static str) -> SearchParam<R> {
    let scope = use_route_scope::<R>();
    let value = use_params::<R, _>(move |route| {
        let path = route.to_path();
        crate::QueryParams::from_uri(&path).ok()?.1.get(key).map(str::to_owned)
    });
    SearchParam { scope, key, value }
}

impl<R: Routable> SearchParam<R> {
    /// Tracks the decoded field. An absent value differs from an empty string.
    pub fn get(&self) -> Option<String> { self.value.get() }

    /// Replace the current value, removing the field for `None`.
    pub fn set(&self, value: Option<&str>) -> bool { self.write(HistoryMode::Replace, value) }

    /// Push a new entry so Back restores the previous value.
    pub fn push(&self, value: Option<&str>) -> bool { self.write(HistoryMode::Push, value) }

    fn write(&self, mode: HistoryMode, value: Option<&str>) -> bool {
        let Some(ops) = self.scope.ops() else { return false };
        if untrack(|| self.value.try_with(|cur| cur.as_deref() == value).unwrap_or(false)) {
            return true;
        }
        let mut accepted = false;
        let done = ops.edit(mode, &mut |route| {
            let url = route.to_path();
            let Ok((path, mut params)) = crate::QueryParams::from_uri(&url) else { return };
            params.remove(self.key);
            if let Some(value) = value { params.push(self.key, value); }
            let Some(next) = R::parse_path(path, &params) else { return };
            let canonical = next.to_path();
            let Ok((next_path, fields)) = crate::QueryParams::from_uri(&canonical) else { return };
            // The route parser can normalize input (042 -> 42) or omit defaults.
            // A malformed optional value also vanishes, but must not clear a selection.
            let valid = match value {
                Some(raw) => fields.contains_key(self.key) || next.is_query_default(self.key, raw),
                None => !fields.contains_key(self.key),
            };
            if valid && next_path == path && route.view_paths() == next.view_paths() {
                *route = next;
                accepted = true;
            }
        });
        done.is_ok() && accepted
    }
}

/// Typed optional query parameter (`Option<T>`) synced to the current route's URL by key.
///
/// Built on [`SearchParam<R>`] so unchanged writes perform zero heap allocations and invalid URL
/// values parse safely to `None` without losing the active page.
pub struct UrlParam<R: Routable, T: 'static> {
    param: SearchParam<R>,
    value: Memo<Option<T>>,
}

impl<R: Routable, T> Copy for UrlParam<R, T> {}
impl<R: Routable, T> Clone for UrlParam<R, T> {
    #[inline]
    fn clone(&self) -> Self { *self }
}

/// Binds an optional typed URL query parameter by `key` (`FromStr` / `Display`).
pub fn use_url_param<R, T>(key: &'static str) -> UrlParam<R, T>
where
    R: Routable,
    T: std::str::FromStr + std::fmt::Display + PartialEq + Clone + 'static,
{
    let param = use_search_param::<R>(key);
    let value = Memo::new(move || param.value.with(|raw| raw.as_deref().and_then(|s| s.parse::<T>().ok())));
    UrlParam { param, value }
}

impl<R, T> UrlParam<R, T>
where
    R: Routable,
    T: std::str::FromStr + std::fmt::Display + PartialEq + Clone + 'static,
{
    /// Reads and tracks the parsed parameter value (`None` when absent or unparseable).
    #[inline]
    pub fn get(&self) -> Option<T> {
        self.value.get()
    }

    /// Replaces the parameter in the current history entry (`None` removes it). Zero allocations
    /// when `value` already equals the current value.
    pub fn set(&self, value: Option<T>) -> bool {
        self.write(HistoryMode::Replace, value)
    }

    /// Pushes a new history entry with `value` so Back restores the prior value. Zero allocations
    /// when `value` already equals the current value.
    pub fn push(&self, value: Option<T>) -> bool {
        self.write(HistoryMode::Push, value)
    }

    /// Removes the parameter from the current history entry.
    #[inline]
    pub fn clear(&self) -> bool {
        self.set(None)
    }

    fn write(&self, mode: HistoryMode, value: Option<T>) -> bool {
        if self.param.scope.ops().is_none() {
            return false;
        }
        let unchanged = untrack(|| {
            self.value.try_with(|cur| cur == &value).unwrap_or(false)
                && (value.is_some()
                    || self.param.value.try_with(Option::is_none).unwrap_or(false))
        });
        if unchanged {
            return true;
        }
        match value {
            Some(v) => {
                let encoded = v.to_string();
                self.param.write(mode, Some(encoded.as_str()))
            }
            None => self.param.write(mode, None),
        }
    }
}

/// Default-backed typed filter/tab state synced to a URL query parameter by `key`.
///
/// Setting the state back to `default` omits the query parameter from the URL so addresses stay
/// clean, human-readable, and shareable. Setting an unchanged value performs zero allocations.
pub struct QueryState<R: Routable, T: 'static> {
    param: SearchParam<R>,
    default: LocalSignal<T>,
    value: Memo<T>,
}

impl<R: Routable, T> Copy for QueryState<R, T> {}
impl<R: Routable, T> Clone for QueryState<R, T> {
    #[inline]
    fn clone(&self) -> Self { *self }
}

/// Binds default-backed typed filter/tab state to URL query parameter `key`.
pub fn use_query_state<R, T>(key: &'static str, default: T) -> QueryState<R, T>
where
    R: Routable,
    T: std::str::FromStr + std::fmt::Display + PartialEq + Clone + 'static,
{
    let param = use_search_param::<R>(key);
    let default_sig = LocalSignal::new(default);
    let value = Memo::new(move || {
        param
            .value
            .with(|raw| raw.as_deref().and_then(|s| s.parse::<T>().ok()))
            .unwrap_or_else(|| default_sig.with_untracked(Clone::clone))
    });
    QueryState {
        param,
        default: default_sig,
        value,
    }
}

impl<R, T> QueryState<R, T>
where
    R: Routable,
    T: std::str::FromStr + std::fmt::Display + PartialEq + Clone + 'static,
{
    /// Reads and tracks the current typed value (falling back to `default` when absent/invalid).
    #[inline]
    pub fn get(&self) -> T {
        self.value.get()
    }

    /// Replaces the query parameter in the current history entry (omitting it when equal to
    /// `default`). Zero allocations when `value` already equals the current value.
    pub fn set(&self, value: T) -> bool {
        self.write(HistoryMode::Replace, value)
    }

    /// Pushes a new history entry with `value` so Back restores the prior tab/filter state.
    /// Zero allocations when `value` already equals the current value.
    pub fn push(&self, value: T) -> bool {
        self.write(HistoryMode::Push, value)
    }

    /// Resets the state back to its default (removing the query parameter from the URL).
    #[inline]
    pub fn reset(&self) -> bool {
        let Ok(def) = self.default.try_with_untracked(Clone::clone) else {
            return false;
        };
        self.set(def)
    }

    fn write(&self, mode: HistoryMode, value: T) -> bool {
        if self.param.scope.ops().is_none() {
            return false;
        }
        let Ok(is_default) = self.default.try_with_untracked(|d| d == &value) else {
            return false;
        };
        let unchanged = untrack(|| {
            self.value.try_with(|cur| cur == &value).unwrap_or(false)
                && (!is_default || self.param.value.try_with(Option::is_none).unwrap_or(false))
        });
        if unchanged {
            return true;
        }
        if is_default {
            self.param.write(mode, None)
        } else {
            let encoded = value.to_string();
            self.param.write(mode, Some(encoded.as_str()))
        }
    }
}
