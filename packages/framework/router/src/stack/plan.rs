//! A navigation before it happens: a [`Step`] is what was asked for, a [`Plan`] where it leads.
//!
//! Redirects of the navigation guards are part of the plan. So whoever has to agree to leaving a
//! view is asked about the place the user really ends at, and agreeing leads exactly there.

use crate::guard::GuardChain;
use crate::route::Routable;
#[cfg(feature = "devtools")]
use crate::devtools::RouterEventLog;

use super::{NavigationAction, NavigationError, RouteEntry, ViewId};

/// What a navigation asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step<R> {
    /// Go to a route in a new entry.
    Push(R),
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
    OpenModal,
    CloseModals(usize),
    /// Only the browser knows what is there; it tells when it has arrived.
    Travel(isize),
}

/// Where a [`Step`] leads, with every redirect followed. Made by `plan`, carried out by `commit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan<R> {
    pub(crate) edit: Edit<R>,
    /// What is shown afterwards.
    pub(crate) entry: RouteEntry<R>,
    pub(crate) action: NavigationAction,
    pub(crate) hops: usize,
    pub(crate) redirected: bool,
    pub(crate) tab: usize,
    /// Position of `entry` in the browser's history.
    pub(crate) position: Option<u32>,
    /// Whether the browser is there already, and with which `#part`.
    pub(crate) arrived: Option<Option<String>>,
    /// The step that leads to the same place from wherever the history is by then.
    pub(crate) again: Step<R>,
}

impl<R: Routable> Plan<R> {
    /// The route shown afterwards.
    pub fn route(&self) -> &R {
        &self.entry.route
    }

    /// Whether the plan is about modals, and the history stays.
    pub(crate) fn is_modal(&self) -> bool {
        matches!(self.edit, Edit::OpenModal | Edit::CloseModals(_))
    }

    /// Views that are gone afterwards, given the entries shown now: the one of the history first,
    /// then the modals.
    pub(crate) fn left<'a>(&self, shown: impl Iterator<Item = &'a RouteEntry<R>>) -> Vec<ViewId>
    where
        R: 'a,
    {
        let shown: Vec<&RouteEntry<R>> = shown.collect();
        let left = match self.edit {
            Edit::OpenModal | Edit::Travel(_) => &[],
            Edit::CloseModals(count) => &shown[shown.len() - count..],
            _ => &shown[..1],
        };
        let stays = if self.is_modal() { &[][..] } else { &self.entry.views };
        left.iter().flat_map(|e| e.views.iter()).filter(|v| !stays.contains(v)).copied().collect()
    }
}

/// Guards and entries a plan is made with.
pub(crate) struct Planner<'a, R: Routable> {
    pub(crate) guards: &'a GuardChain<R>,
    #[cfg(feature = "devtools")]
    pub(crate) event_log: &'a mut RouterEventLog,
    /// Id of the entry a plan makes.
    pub(crate) next_id: u64,
}

impl<R: Routable> Planner<'_, R> {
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
            Step::Push(route) => self.append(current, route.clone(), None, NavigationAction::Push, Step::Push(route)),
            Step::DeepLink(route) => {
                self.append(current, route.clone(), None, NavigationAction::DeepLink, Step::DeepLink(route))
            }
            Step::Branch { before, next } => {
                let before = (before != current.route).then_some(before);
                self.append(current, next.clone(), before, NavigationAction::Push, Step::Push(next))
            }
            Step::Adopt(route) => {
                let mut plan = self.append(current, route.clone(), None, NavigationAction::Push, Step::Push(route))?;
                if plan.edit == Edit::Stay {
                    // The browser has a second entry for the same place.
                    plan.edit = Edit::Append { before: None };
                    plan.action = NavigationAction::Push;
                    plan.entry.entry_id = self.next_id;
                }
                Ok(plan)
            }
            Step::Replace(route) => {
                let action = NavigationAction::Replace;
                let (target, hops) = self.resolve(&current.route, route.clone(), action)?;
                let redirected = target != route;
                let mut entry = RouteEntry::following(self.next_id, target, Some(current));
                if entry.views == current.views {
                    entry.entry_id = current.entry_id;
                }
                Ok(Plan { edit: Edit::Set, entry, action, hops, redirected, tab: 0, position: None, arrived: None, again: Step::Replace(route) })
            }
            Step::Pop if cursor == 0 => Err(NavigationError::CannotPopRoot),
            Step::Pop => self.reach(entries, cursor, cursor - 1, true, NavigationAction::Pop),
            Step::PopToRoot => self.reach(entries, cursor, 0, true, NavigationAction::PopToRoot),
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
                let mut plan = self.reach_entry(&current.route, visit.entry.clone(), action)?;
                plan.edit = Edit::Insert { index };
                plan.position = visit.position;
                plan.again = Step::Visit(visit);
                Ok(plan)
            }
            Step::SwitchTab(_) => Err(NavigationError::UnknownTab),
            Step::OpenModal(_) | Step::DismissModal | Step::DismissAllModals => Err(NavigationError::NoActiveModal),
        }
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
                return Some(self.resolve(from, route.clone(), NavigationAction::OpenModal).map(|(target, hops)| Plan {
                    edit: Edit::OpenModal,
                    redirected: target != *route,
                    entry: RouteEntry::following(self.next_id, target, None),
                    action: NavigationAction::OpenModal,
                    hops,
                    tab: 0,
                    position: None,
                    arrived: None,
                    again: step.clone(),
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
        before: Option<R>,
        action: NavigationAction,
        again: Step<R>,
    ) -> Result<Plan<R>, NavigationError> {
        let (target, hops) = self.resolve(&current.route, route.clone(), action)?;
        let redirected = target != route;
        // Like a browser: going where one already is adds no entry.
        let (edit, entry, action) = if target == current.route && before.is_none() {
            (Edit::Stay, current.clone(), NavigationAction::Replace)
        } else {
            (Edit::Append { before }, RouteEntry::following(self.next_id, target, Some(current)), action)
        };
        Ok(Plan { edit, entry, action, hops, redirected, tab: 0, position: None, arrived: None, again })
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
        let mut plan = if index == cursor {
            let again = Step::Go(0);
            Plan { edit: Edit::Stay, entry, action, hops: 0, redirected: false, tab: 0, position: None, arrived: None, again }
        } else {
            self.reach_entry(&entries[cursor].route, entry.clone(), action)?
        };
        if index != cursor || truncate {
            plan.edit = Edit::Move { index, truncate };
            plan.again = Step::Visit(Visit { entry: entries[index].clone(), position: None, index: None, truncate });
        }
        Ok(plan)
    }

    pub(crate) fn reach_entry(&mut self, from: &R, entry: RouteEntry<R>, action: NavigationAction) -> Result<Plan<R>, NavigationError> {
        let (target, hops) = self.resolve(from, entry.route.clone(), action)?;
        let redirected = target != entry.route;
        let entry = if redirected { RouteEntry::following(self.next_id, target, None) } else { entry };
        let again = Step::Go(0);
        Ok(Plan { edit: Edit::Stay, entry, action, hops, redirected, tab: 0, position: None, arrived: None, again })
    }
}

fn towards(index: usize, cursor: usize) -> NavigationAction {
    match index.cmp(&cursor) {
        std::cmp::Ordering::Less => NavigationAction::Pop,
        std::cmp::Ordering::Equal => NavigationAction::Snapshot,
        std::cmp::Ordering::Greater => NavigationAction::Push,
    }
}
