//! A navigation before it happens: a [`Step`] is what was asked for, a [`Plan`] where it leads.
//!
//! Redirects of the navigation guards are part of the plan. So whoever has to agree to leaving a
//! view is asked about the place the user really ends at, and agreeing leads exactly there.

use std::borrow::Cow;

use crate::guard::GuardChain;
use crate::route::Routable;
#[cfg(feature = "devtools")]
use crate::devtools::RouterEventLog;

use super::{NavDirection, NavigationAction, NavigationError, RouteEntry, ViewId};

/// What a navigation asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step<R> {
    /// Go to a route in a new entry.
    Push(R),
    /// Go to a route in a new entry with an explicit per-instance identity key (`get_id`).
    PushWithId {
        /// Destination route.
        route: R,
        /// Per-instance key distinguishing this stack entry and retention slot.
        instance_id: String,
    },
    /// [`Self::Push`] to `next`, giving the current entry back the route `before`.
    Branch {
        /// What the entry left behind shows.
        before: R,
        /// What the new entry shows.
        next: R,
    },
    /// Go to a route in place of the current entry.
    Replace(R),
    /// [`Self::Push`] for a link from outside of the app.
    DeepLink(R),
    /// Take over an entry the browser made itself (an edited address, a `#part` link).
    Adopt(R),
    /// Back by one entry.
    Pop,
    /// Back to the first entry.
    PopToRoot,
    /// Back to the specific stack entry index (`<= cursor`).
    PopToIndex(usize),
    /// Back by up to `count` entries, clamped to the root entry (`index = 0`).
    PopN(usize),
    /// Atomically replace the active history stack (and optional modal stack).
    Reset {
        /// Replacement stack entries (root first, non-empty).
        routes: Vec<R>,
        /// Replacement modal overlay stack (bottom to top).
        modals: Vec<R>,
    },
    /// Atomically switch to an optional target tab index and replace its stack and shared modals.
    HydrateTab {
        /// Optional zero-based target tab index (`None` targets the currently active tab).
        tab_index: Option<usize>,
        /// Replacement stack entries (root first, non-empty).
        routes: Vec<R>,
        /// Replacement modal overlay stack (bottom to top).
        modals: Vec<R>,
    },
    /// Back or forward by a number of entries.
    Go(isize),
    /// Go to one particular entry.
    Visit(Visit<R>),
    /// Show another tab, or the root of the active one.
    SwitchTab(usize),
    /// Open a modal.
    OpenModal(R),
    /// Close the top modal.
    DismissModal,
    /// Close every modal.
    DismissAllModals,
}

/// One particular entry of a history, see [`Step::Visit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Visit<R> {
    pub(crate) entry: RouteEntry<R>,
    /// Where it stands in the browser's history.
    pub(crate) position: Option<u32>,
    /// Where it belongs among the known entries, when it is not one of them.
    pub(crate) index: Option<usize>,
    /// Whether the entries after it end.
    pub(crate) truncate: bool,
}

/// What a plan does to the entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Edit<R> {
    Stay,
    Append { before: Option<R> },
    Set,
    Move { index: usize, truncate: bool },
    Insert { index: usize },
    Reset {
        entries: Vec<RouteEntry<R>>,
        modals: Vec<RouteEntry<R>>,
    },
    OpenModal,
    CloseModals(usize),
    /// Only the browser knows what is there; it tells when it has arrived.
    Travel(isize),
}

/// How the browser came to the place of a [`Plan`] before the router.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Arrived {
    /// The `#part` of its address.
    pub(crate) anchor: Option<String>,
    /// Whether the app had sent it there ([`Edit::Travel`]).
    pub(crate) sent: bool,
}

/// Where a [`Step`] leads, with every redirect followed. Made by `plan`, carried out by `commit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan<R> {
    pub(crate) edit: Edit<R>,
    /// What is shown afterwards.
    pub(crate) entry: RouteEntry<R>,
    pub(crate) action: NavigationAction,
    pub(crate) direction: NavDirection,
    pub(crate) hops: usize,
    pub(crate) redirected: bool,
    pub(crate) tab: usize,
    /// Position of `entry` in the browser's history.
    pub(crate) position: Option<u32>,
    /// Set when the browser is there already.
    pub(crate) arrived: Option<Arrived>,
    /// The step that leads to the same place from wherever the history is by then.
    pub(crate) again: Step<R>,
}

impl<R: Routable> Plan<R> {
    /// The route shown afterwards.
    pub fn route(&self) -> &R {
        &self.entry.route
    }

    /// Authoritative direction of this planned transition.
    #[inline]
    pub fn direction(&self) -> NavDirection {
        self.direction
    }

    /// Whether the plan follows a move that the browser made by itself.
    pub(crate) fn follows_browser(&self) -> bool {
        self.arrived.as_ref().is_some_and(|arrived| !arrived.sent)
    }

    /// Whether the plan is about modals, and the history stays.
    pub(crate) fn is_modal(&self) -> bool {
        matches!(self.edit, Edit::OpenModal | Edit::CloseModals(_))
    }

    /// Views that are gone afterwards, given the full stack `entries`, active `cursor`, and open
    /// `modals`. Includes retained intermediate entries discarded by `pop_to` / `pop_n` /
    /// `pop_to_root` and every entry/modal replaced by `replace_stack` / `reset` / hydration.
    pub(crate) fn left(
        &self,
        entries: &[RouteEntry<R>],
        cursor: usize,
        modals: &[RouteEntry<R>],
    ) -> Vec<ViewId> {
        let mut out = Vec::new();
        let mut push_unique = |views: &[ViewId], stays: &[ViewId]| {
            for &v in views {
                if !stays.contains(&v) && !out.contains(&v) {
                    out.push(v);
                }
            }
        };
        match self.edit {
            Edit::OpenModal | Edit::Travel(_) => {}
            Edit::CloseModals(count) => {
                for m in &modals[modals.len().saturating_sub(count)..] {
                    push_unique(&m.views, &[]);
                }
            }
            Edit::Reset { .. } => {
                for e in entries {
                    push_unique(&e.views, &[]);
                }
                for m in modals {
                    push_unique(&m.views, &[]);
                }
            }
            Edit::Move { index, truncate: true } if index < cursor => {
                let start = (index + 1).min(entries.len());
                let end = (cursor + 1).min(entries.len());
                for e in &entries[start..end] {
                    push_unique(&e.views, &self.entry.views);
                }
            }
            _ => {
                if let Some(cur) = entries.get(cursor) {
                    push_unique(&cur.views, &self.entry.views);
                }
            }
        }
        out
    }
}

/// Optional per-instance identity resolver closure (`get_id`).
pub(crate) type GetIdFn<R> = dyn Fn(&R) -> Option<String> + Send + Sync;

/// The instance identity of `route`: what `get_id` says, else the route itself.
pub(crate) fn instance_id_of<R: Routable>(get_id: Option<&GetIdFn<R>>, route: &R) -> Option<String> {
    get_id
        .and_then(|f| f(route))
        .or_else(|| route.route_instance_id().map(Cow::into_owned))
}

/// Guards and entries a plan is made with.
pub(crate) struct Planner<'a, R: Routable> {
    pub(crate) guards: &'a GuardChain<R>,
    pub(crate) get_id: Option<&'a GetIdFn<R>>,
    #[cfg(feature = "devtools")]
    pub(crate) event_log: &'a mut RouterEventLog,
    /// Id of the entry a plan makes.
    pub(crate) next_id: u64,
}

impl<R: Routable> Planner<'_, R> {
    pub(crate) fn resolve_instance_id(
        &self,
        route: &R,
        explicit: Option<String>,
    ) -> Option<String> {
        explicit
            .or_else(|| instance_id_of(self.get_id, route))
    }

    /// Where `target` leads from `from`, and through how many redirects.
    pub(crate) fn resolve(&mut self, from: &R, target: R, action: NavigationAction) -> Result<(R, usize), NavigationError> {
        #[cfg(not(feature = "devtools"))]
        {
            self.guards.evaluate(Some(from), target, action).into_result()
        }
        #[cfg(feature = "devtools")]
        {
            self.event_log.evaluate_guards(self.guards, Some(from), target, action)
        }
    }

    pub(crate) fn plan(&mut self, entries: &[RouteEntry<R>], cursor: usize, step: Step<R>) -> Result<Plan<R>, NavigationError> {
        let current = &entries[cursor];
        let out_of_bounds = |delta| NavigationError::HistoryOutOfBounds { cursor, len: entries.len(), delta };
        match step {
            Step::Push(route) => self.append(current, route.clone(), None, None, NavigationAction::Push, Step::Push(route)),
            Step::PushWithId { route, instance_id } => {
                let again = Step::PushWithId {
                    route: route.clone(),
                    instance_id: instance_id.clone(),
                };
                self.append(current, route, Some(instance_id), None, NavigationAction::Push, again)
            }
            Step::DeepLink(route) => {
                self.append(current, route.clone(), None, None, NavigationAction::DeepLink, Step::DeepLink(route))
            }
            Step::Branch { before, next } => {
                let before = (before != current.route).then_some(before);
                self.append(current, next.clone(), None, before, NavigationAction::Push, Step::Push(next))
            }
            Step::Adopt(route) => {
                let mut plan = self.append(current, route.clone(), None, None, NavigationAction::Push, Step::Push(route))?;
                if plan.edit == Edit::Stay {
                    // The browser has a second entry for the same place.
                    plan.edit = Edit::Append { before: None };
                    plan.action = NavigationAction::Push;
                    plan.direction = NavDirection::Forward;
                    plan.entry.entry_id = self.next_id;
                }
                Ok(plan)
            }
            Step::Replace(route) => {
                let action = NavigationAction::Replace;
                let (target, hops) = self.resolve(&current.route, route.clone(), action)?;
                let redirected = target != route;
                let instance_id = self.resolve_instance_id(&target, None);
                let mut entry = RouteEntry::following_with_id(self.next_id, target, instance_id, Some(current));
                if entry.views == current.views && entry.instance_id == current.instance_id {
                    entry.entry_id = current.entry_id;
                }
                Ok(Plan {
                    edit: Edit::Set,
                    entry,
                    action,
                    direction: NavDirection::Replace,
                    hops,
                    redirected,
                    tab: 0,
                    position: None,
                    arrived: None,
                    again: Step::Replace(route),
                })
            }
            Step::Pop if cursor == 0 => Err(NavigationError::CannotPopRoot),
            Step::Pop => self.reach(entries, cursor, cursor - 1, true, NavigationAction::Pop),
            Step::PopToRoot => self.reach(entries, cursor, 0, true, NavigationAction::PopToRoot),
            Step::PopToIndex(index) => {
                if index > cursor {
                    return Err(NavigationError::RouteNotFound);
                }
                let action = if index == 0 && cursor > 0 {
                    NavigationAction::PopToRoot
                } else if index < cursor {
                    NavigationAction::Pop
                } else {
                    NavigationAction::Snapshot
                };
                self.reach(entries, cursor, index, index < cursor, action)
            }
            Step::PopN(count) => {
                let index = cursor.saturating_sub(count);
                let action = if index == 0 && cursor > 0 {
                    NavigationAction::PopToRoot
                } else if index < cursor {
                    NavigationAction::Pop
                } else {
                    NavigationAction::Snapshot
                };
                self.reach(entries, cursor, index, index < cursor, action)
            }
            Step::Reset { routes, modals } => self.plan_reset(current, routes, modals),
            Step::Go(delta) => {
                let index = cursor.checked_add_signed(delta).filter(|&i| i < entries.len()).ok_or(out_of_bounds(delta))?;
                self.reach(entries, cursor, index, false, towards(index, cursor))
            }
            Step::Visit(visit) => {
                if let Some(index) = entries.iter().position(|e| e.entry_id == visit.entry.entry_id) {
                    return self.reach(entries, cursor, index, visit.truncate, towards(index, cursor));
                }
                let index = visit.index.filter(|&i| i <= entries.len()).ok_or(out_of_bounds(0))?;
                let action = if index <= cursor { NavigationAction::Pop } else { NavigationAction::Push };
                let direction = if index <= cursor { NavDirection::Backward } else { NavDirection::Forward };
                let mut plan = self.reach_entry(&current.route, visit.entry.clone(), action, direction)?;
                plan.edit = Edit::Insert { index };
                plan.position = visit.position;
                plan.again = Step::Visit(visit);
                Ok(plan)
            }
            Step::SwitchTab(_) | Step::HydrateTab { .. } => Err(NavigationError::UnknownTab),
            Step::OpenModal(_) | Step::DismissModal | Step::DismissAllModals => Err(NavigationError::NoActiveModal),
        }
    }

    fn plan_reset(
        &mut self,
        current: &RouteEntry<R>,
        routes: Vec<R>,
        modals: Vec<R>,
    ) -> Result<Plan<R>, NavigationError> {
        if routes.is_empty() {
            return Err(NavigationError::EmptyStack);
        }
        let mut next_id = self.next_id;
        let mut built_entries = Vec::with_capacity(routes.len());
        let mut prev_route = current.route.clone();
        let mut total_hops = 0usize;
        let mut redirected = false;
        for (idx, r) in routes.iter().enumerate() {
            let action = if idx + 1 == routes.len() {
                NavigationAction::Replace
            } else {
                NavigationAction::DeepLink
            };
            let (resolved, hops) = self.resolve(&prev_route, r.clone(), action)?;
            total_hops += hops;
            redirected |= resolved != *r;
            let instance_id = self.resolve_instance_id(&resolved, None);
            let entry = RouteEntry::following_with_id(
                next_id,
                resolved.clone(),
                instance_id,
                built_entries.last(),
            );
            next_id = next_id.saturating_add(1);
            prev_route = resolved;
            built_entries.push(entry);
        }
        let mut built_modals = Vec::with_capacity(modals.len());
        for m in &modals {
            let (resolved, hops) = self.resolve(&prev_route, m.clone(), NavigationAction::OpenModal)?;
            total_hops += hops;
            redirected |= resolved != *m;
            let instance_id = self.resolve_instance_id(&resolved, None);
            let entry = RouteEntry::following_with_id(next_id, resolved.clone(), instance_id, None);
            next_id = next_id.saturating_add(1);
            prev_route = resolved;
            built_modals.push(entry);
        }
        let top = built_entries
            .last()
            .cloned()
            .ok_or(NavigationError::EmptyStack)?;
        Ok(Plan {
            edit: Edit::Reset {
                entries: built_entries,
                modals: built_modals,
            },
            entry: top,
            action: NavigationAction::Replace,
            direction: NavDirection::Replace,
            hops: total_hops,
            redirected,
            tab: 0,
            position: None,
            arrived: None,
            again: Step::Reset { routes, modals },
        })
    }

    /// Plans what [`Self::plan`] does not: `modals` lie above `base`. `None` for other steps.
    pub(crate) fn plan_modal(
        &mut self,
        modals: &[RouteEntry<R>],
        base: &RouteEntry<R>,
        step: &Step<R>,
    ) -> Option<Result<Plan<R>, NavigationError>> {
        let close = match step {
            Step::OpenModal(route) => {
                let from = &modals.last().unwrap_or(base).route;
                let resolved = self.resolve(from, route.clone(), NavigationAction::OpenModal);
                return Some(resolved.map(|(target, hops)| {
                    let instance_id = self.resolve_instance_id(&target, None);
                    Plan {
                        edit: Edit::OpenModal,
                        redirected: target != *route,
                        entry: RouteEntry::following_with_id(self.next_id, target, instance_id, None),
                        action: NavigationAction::OpenModal,
                        direction: NavDirection::Forward,
                        hops,
                        tab: 0,
                        position: None,
                        arrived: None,
                        again: step.clone(),
                    }
                }));
            }
            Step::DismissModal => 1,
            Step::DismissAllModals => modals.len(),
            _ => return None,
        };
        if modals.is_empty() {
            return Some(Err(NavigationError::NoActiveModal));
        }
        let exposed = modals.len().checked_sub(close + 1).map_or(base, |i| &modals[i]);
        Some(Ok(Plan {
            edit: Edit::CloseModals(close),
            entry: exposed.clone(),
            action: NavigationAction::DismissModal,
            direction: NavDirection::Backward,
            hops: 0,
            redirected: false,
            tab: 0,
            position: None,
            arrived: None,
            again: step.clone(),
        }))
    }

    fn append(
        &mut self,
        current: &RouteEntry<R>,
        route: R,
        explicit_id: Option<String>,
        before: Option<R>,
        action: NavigationAction,
        again: Step<R>,
    ) -> Result<Plan<R>, NavigationError> {
        let (target, hops) = self.resolve(&current.route, route.clone(), action)?;
        let redirected = target != route;
        let next_id_str = self.resolve_instance_id(&target, explicit_id);
        // Like a browser: going where one already is adds no entry (unless a distinct instance ID was given).
        let (edit, entry, action, direction) =
            if target == current.route && next_id_str == current.instance_id && before.is_none() {
                (Edit::Stay, current.clone(), NavigationAction::Replace, NavDirection::Replace)
            } else {
                (
                    Edit::Append { before },
                    RouteEntry::following_with_id(self.next_id, target, next_id_str, Some(current)),
                    action,
                    NavDirection::Forward,
                )
            };
        Ok(Plan {
            edit,
            entry,
            action,
            direction,
            hops,
            redirected,
            tab: 0,
            position: None,
            arrived: None,
            again,
        })
    }

    fn reach(
        &mut self,
        entries: &[RouteEntry<R>],
        cursor: usize,
        index: usize,
        truncate: bool,
        action: NavigationAction,
    ) -> Result<Plan<R>, NavigationError> {
        let entry = entries[index].clone();
        let direction = direction_towards(index, cursor);
        let mut plan = if index == cursor {
            let again = Step::Go(0);
            Plan {
                edit: Edit::Stay,
                entry,
                action,
                direction: NavDirection::Replace,
                hops: 0,
                redirected: false,
                tab: 0,
                position: None,
                arrived: None,
                again,
            }
        } else {
            self.reach_entry(&entries[cursor].route, entry.clone(), action, direction)?
        };
        if index != cursor || truncate {
            plan.edit = Edit::Move { index, truncate };
            plan.again = Step::Visit(Visit { entry: entries[index].clone(), position: None, index: None, truncate });
        }
        Ok(plan)
    }

    pub(crate) fn reach_entry(
        &mut self,
        from: &R,
        entry: RouteEntry<R>,
        action: NavigationAction,
        direction: NavDirection,
    ) -> Result<Plan<R>, NavigationError> {
        let (target, hops) = self.resolve(from, entry.route.clone(), action)?;
        let redirected = target != entry.route;
        let entry = if redirected {
            let instance_id = self.resolve_instance_id(&target, None);
            RouteEntry::following_with_id(self.next_id, target, instance_id, None)
        } else {
            entry
        };
        let again = Step::Go(0);
        Ok(Plan {
            edit: Edit::Stay,
            entry,
            action,
            direction,
            hops,
            redirected,
            tab: 0,
            position: None,
            arrived: None,
            again,
        })
    }
}

fn towards(index: usize, cursor: usize) -> NavigationAction {
    match index.cmp(&cursor) {
        std::cmp::Ordering::Less => NavigationAction::Pop,
        std::cmp::Ordering::Equal => NavigationAction::Snapshot,
        std::cmp::Ordering::Greater => NavigationAction::Push,
    }
}

pub(crate) fn direction_towards(index: usize, cursor: usize) -> NavDirection {
    match index.cmp(&cursor) {
        std::cmp::Ordering::Less => NavDirection::Backward,
        std::cmp::Ordering::Equal => NavDirection::Replace,
        std::cmp::Ordering::Greater => NavDirection::Forward,
    }
}
