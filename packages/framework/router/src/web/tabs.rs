//! Browser history synchronization for [`TabRouterState`], supporting [`TabHistoryMode::Replace`],
//! [`TabHistoryMode::PerTabStack`], and [`TabHistoryMode::PushAll`].

use super::*;
use crate::stack::Arrived;
use crate::TabRouterState;
use std::collections::BTreeMap;

/// Controls how [`crate::Tabs`] synchronizes tab switches and per-tab stacks with browser history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TabHistoryMode {
    /// Tab switches replace the current browser history entry (zero history bloat while switching
    /// tabs); pushes and pops within a tab record entries normally.
    Replace,
    /// Each tab preserves its own independent back-stack while tab switches replace the browser
    /// URL/state without pushing cross-tab entries; popping traverses the active tab's stack
    /// rather than hopping across tabs.
    PerTabStack,
    /// Chronological browser history across all tabs: every tab switch and every push creates a
    /// browser history entry so Back/Forward traverses the exact cross-tab timeline.
    #[default]
    PushAll,
}

pub(crate) struct TabHistory<T, R: Routable, H: HistoryBackend> {
    pub(crate) adapter: WebHistoryAdapter<R, H>,
    tab_for: fn(&R) -> T,
    mode: TabHistoryMode,
    visits: BTreeMap<u32, (T, RouteEntry<R>)>,
}

impl<T: Copy + Ord + 'static, R: Routable, H: HistoryBackend> TabHistory<T, R, H> {
    pub(crate) fn with_mode(
        mut adapter: WebHistoryAdapter<R, H>,
        tabs: &mut TabRouterState<T, R>,
        tab_for: fn(&R) -> T,
        hydrated: bool,
        mode: TabHistoryMode,
    ) -> (Self, Option<R>) {
        let state = adapter.backend.current_state();
        adapter.position = state.as_ref().map_or(0, |s| s.position);
        adapter.last = state.as_ref().map_or(0, |s| s.last.max(s.position));
        let initial = adapter.initial_route_with_anchor();
        let mut forbidden = None;
        if !hydrated {
            if let Some((route, _)) = &initial {
                forbidden = tabs.restore_tab(tab_for(route), route.clone());
            } else if !tabs.guards().is_empty() {
                let current = tabs.current_route().clone();
                if matches!(tabs.replace(current.clone()), Err(NavigationError::Forbidden)) {
                    forbidden = Some(current);
                }
            }
        }
        tabs.resume_tabs(adapter.backend.first_entry_id(), state.map(|s| (s.entry_id, s.serials)));
        let entry = tabs.current();
        adapter.views = Some(entry.views.clone());
        if hydrated || initial.as_ref().is_some_and(|(route, _)| route != &entry.route) {
            adapter.record(HistoryMode::Replace, &entry.route, entry.entry_id, &entry.views);
        } else {
            adapter.identify_current(entry);
            if let Some((_, Some(id))) = initial { adapter.scroll_to_anchor(&id); }
        }
        adapter.sync_effective_head(tabs.modals(), tabs.current_route());
        let mut history = Self { adapter, tab_for, mode, visits: BTreeMap::new() };
        history.remember(tabs);
        (history, forbidden)
    }

    #[inline]
    pub(crate) fn mode(&self) -> TabHistoryMode {
        self.mode
    }

    fn remember(&mut self, tabs: &TabRouterState<T, R>) {
        let position = self.adapter.position;
        self.visits.retain(|p, _| *p <= self.adapter.last);
        self.visits.insert(position, (tabs.active_tab(), tabs.current().clone()));
        // Keep the nearest visits. The browser supplies distant entries on arrival.
        while self.visits.len() > MAX_SCROLL_ENTRIES {
            let first = self.visits.first_key_value().map_or(position, |(p, _)| *p);
            let last = self.visits.last_key_value().map_or(position, |(p, _)| *p);
            if position - first >= last - position {
                self.visits.pop_first();
            } else {
                self.visits.pop_last();
            }
        }
    }

    fn record(&mut self, tabs: &TabRouterState<T, R>, mode: HistoryMode) {
        let e = tabs.current();
        let h = &mut self.adapter;
        let position = h.position;
        h.record(mode, &e.route, e.entry_id, &e.views);
        if mode == HistoryMode::Push && h.position == position {
            return;
        }
        self.remember(tabs);
    }

    pub(crate) fn entry_at(&self, delta: isize) -> Option<&RouteEntry<R>> {
        let at = i64::from(self.adapter.position).checked_add(delta as i64)?;
        Some(&self.visits.get(&u32::try_from(at).ok()?)?.1)
    }

    /// The tab of `entry` at `position` in the browser.
    fn tab_at(&self, position: u32, entry: &RouteEntry<R>) -> T {
        match self.visits.get(&position) {
            Some((tab, known)) if known.entry_id == entry.entry_id => *tab,
            _ => (self.tab_for)(&entry.route),
        }
    }

    fn visit(
        &self,
        tabs: &mut TabRouterState<T, R>,
        position: u32,
        fallback: Option<RouteEntry<R>>,
    ) -> Result<Plan<R>, NavigationError> {
        let (tab, entry) = match self.visits.get(&position) {
            Some((tab, entry)) if fallback.as_ref().is_none_or(|e| entry.entry_id == e.entry_id) => {
                (*tab, entry.clone())
            }
            _ => {
                let entry = fallback.ok_or(NavigationError::NotShown)?;
                ((self.tab_for)(&entry.route), entry)
            }
        };
        let action = if position < self.adapter.position {
            NavigationAction::Pop
        } else {
            NavigationAction::Push
        };
        tabs.visit_tab(
            tab,
            Visit {
                entry,
                position: Some(position),
                index: None,
                truncate: false,
            },
            action,
        )
    }

    pub(crate) fn plan(
        &self,
        tabs: &mut TabRouterState<T, R>,
        step: Step<R>,
    ) -> Result<Plan<R>, NavigationError> {
        let active_tab = tabs.active_tab();
        let find_visit = |entry_id: u64, same_tab_only: bool| -> Option<u32> {
            self.visits
                .range(..=self.adapter.position)
                .rev()
                .find(|(_, (t, e))| e.entry_id == entry_id && (!same_tab_only || *t == active_tab))
                .map(|(&pos, _)| pos)
        };

        // Resolve multi-step pops (`PopToRoot`, active-tab reselect, `PopToIndex`, `PopN`) via
        // known browser visit positions when available, keeping `PerTabStack` strictly intra-tab.
        let target_pop_index: Option<usize> = match &step {
            Step::PopToRoot => Some(0),
            Step::SwitchTab(i) if *i == tabs.active_tab_index() => Some(0),
            Step::PopToIndex(idx) => {
                let cursor = tabs.active_stack().cursor();
                if *idx > cursor {
                    return Err(NavigationError::RouteNotFound);
                }
                Some(*idx)
            }
            Step::PopN(count) => Some(tabs.active_stack().cursor().saturating_sub(*count)),
            Step::Pop if self.mode == TabHistoryMode::PerTabStack => {
                let cursor = tabs.active_stack().cursor();
                if cursor == 0 {
                    return Err(NavigationError::CannotPopRoot);
                }
                Some(cursor - 1)
            }
            _ => None,
        };
        if let Some(idx) = target_pop_index {
            let stack = tabs.active_stack();
            if idx < stack.cursor()
                && let Some(entry) = stack.entries().get(idx)
                && let Some(position) =
                    find_visit(entry.entry_id, self.mode == TabHistoryMode::PerTabStack)
            {
                let mut plan = self.visit(tabs, position, None)?;
                plan.edit = Edit::Move {
                    index: idx,
                    truncate: true,
                };
                plan.again = step;
                return Ok(plan);
            }
            return tabs.plan(step);
        }

        if let Step::Visit(Visit { entry, position: Some(position), .. }) = step {
            if self.mode == TabHistoryMode::PerTabStack && self.tab_at(position, &entry) != active_tab {
                return Err(NavigationError::NotShown);
            }
            return self.visit(tabs, position, Some(entry));
        }
        if self.mode == TabHistoryMode::PerTabStack {
            return tabs.plan(step);
        }

        let delta = match step {
            Step::Pop => -1,
            Step::Go(delta) if delta != 0 => delta,
            _ => return tabs.plan(step),
        };
        let position = i64::from(self.adapter.position)
            .checked_add(delta as i64)
            .and_then(|p| u32::try_from(p).ok())
            .filter(|p| *p <= self.adapter.last);
        let Some(position) = position else {
            return tabs.plan(step);
        };
        if self.visits.contains_key(&position) {
            return self.visit(tabs, position, None);
        }
        if tabs.active_stack().entry_at(delta).is_some() {
            return tabs.plan(step);
        }
        let mut plan = tabs.plan(Step::Go(0))?;
        plan.edit = Edit::Travel(delta);
        Ok(plan)
    }

    pub(crate) fn arrival(
        &mut self,
        tabs: &mut TabRouterState<T, R>,
    ) -> Option<Result<Plan<R>, NavigationError>> {
        if self.adapter.backend.is_going() {
            return None;
        }
        let travel = self.adapter.travel.take();
        let (route, anchor) = self.adapter.initial_route_with_anchor()?;
        let Some(state) = self.adapter.backend.current_state() else {
            let position = self.adapter.position.saturating_add(1);
            return Some(match tabs.plan(Step::Adopt(route)) {
                Ok(mut plan) => {
                    plan.arrived = Some(Arrived { anchor, sent: false });
                    plan.position = Some(position);
                    Ok(plan)
                }
                Err(error) => {
                    self.adapter.travel_from(position);
                    Err(error)
                }
            });
        };
        if state.position == self.adapter.position && state.entry_id == tabs.current().entry_id {
            self.adapter.note_last(tabs.current());
            return None;
        }
        let instance_id = route.route_instance_id().map(std::borrow::Cow::into_owned);
        let views = Views::of_with_id(&route, instance_id.as_deref(), &state.serials, state.entry_id);
        let entry = RouteEntry {
            entry_id: state.entry_id,
            route,
            instance_id,
            views,
        };
        if self.mode == TabHistoryMode::PerTabStack {
            if self.tab_at(state.position, &entry) != tabs.active_tab() {
                self.adapter.travel_from(state.position);
                return None;
            }
        }
        Some(match self.visit(tabs, state.position, Some(entry)) {
            Ok(mut plan) => {
                plan.arrived = Some(Arrived { anchor, sent: travel == Some(state.position) });
                Ok(plan)
            }
            Err(error) => {
                self.adapter.travel_from(state.position);
                Err(error)
            }
        })
    }

    pub(crate) fn commit(
        &mut self,
        tabs: &mut TabRouterState<T, R>,
        plan: Plan<R>,
    ) -> NavigationTransition<R> {
        if let Edit::Travel(delta) = &plan.edit {
            self.adapter.travel(*delta);
            let mut snapshot = tabs.snapshot();
            snapshot.can_go_back |= self.adapter.has_earlier_entry();
            snapshot.can_go_forward = self.adapter.has_later_entry();
            return snapshot;
        }
        if plan.is_modal() {
            let result = tabs.commit(plan);
            self.adapter
                .sync_effective_head(tabs.modals(), tabs.current_route());
            return result;
        }
        self.adapter.forget_travel(&plan);
        let switching = plan.entry.state_key() != tabs.current().state_key();
        if switching {
            self.adapter.save_window(tabs.current());
        }
        let (position, arrived, action) = (plan.position, plan.arrived.clone(), plan.action);
        if let Edit::Append { before: Some(before) } = &plan.edit {
            let e = tabs.current();
            self.adapter
                .record(HistoryMode::Replace, before, e.entry_id, &e.views);
            if let Some((_, entry)) = self.visits.get_mut(&self.adapter.position) {
                entry.route = before.clone();
            }
        }
        let is_reset = matches!(plan.edit, Edit::Reset { .. });
        let adopted = arrived.is_some() && matches!(plan.edit, Edit::Append { .. });
        let mut anchored = false;
        let mut result = tabs.commit(plan);
        if is_reset {
            self.visits.clear();
        }
        if let Some(position) = position {
            let delta = position as isize - self.adapter.position as isize;
            self.adapter.position = position;
            self.adapter.last = if adopted { position } else { self.adapter.last.max(position) };
            if arrived.is_none() && delta != 0 {
                self.adapter.backend.go(delta);
            }
            self.adapter.views = Some(result.views.clone());
            self.remember(tabs);
            if result.redirect_hops > 0 {
                self.record(tabs, HistoryMode::Replace);
            } else if arrived.is_some() {
                if adopted {
                    self.adapter.identify_current(tabs.current());
                } else {
                    self.adapter.note_last(tabs.current());
                }
                if let Some(anchor) = arrived.and_then(|a| a.anchor) {
                    anchored = self.adapter.scroll_to_anchor(&anchor);
                }
            }
        } else {
            let is_switch = action == NavigationAction::SwitchTab;
            let replace_switch = is_switch
                && matches!(self.mode, TabHistoryMode::Replace | TabHistoryMode::PerTabStack);
            let mode = if replace_switch
                || matches!(
                    action,
                    NavigationAction::Replace
                        | NavigationAction::Snapshot
                        | NavigationAction::PopToRoot
                        | NavigationAction::Pop
                )
            {
                HistoryMode::Replace
            } else {
                HistoryMode::Push
            };
            self.record(tabs, mode);
        }
        if switching && !anchored {
            self.adapter.restore_window(tabs.current());
        }
        result.can_go_back = if self.mode == TabHistoryMode::PerTabStack {
            tabs.can_go_back()
        } else {
            self.adapter.has_earlier_entry() || tabs.can_go_back()
        };
        result.can_go_forward = if self.mode == TabHistoryMode::PerTabStack {
            tabs.can_go_forward()
        } else {
            self.adapter.has_later_entry()
        };
        self.adapter
            .sync_effective_head(tabs.modals(), tabs.current_route());
        result
    }
}
