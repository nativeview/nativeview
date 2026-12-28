//! Browser order is chronological. Each visit points into a tab's independent
//! stack, so revisiting a tab does not push a second copy onto that stack.

use super::*;
use crate::TabRouterState;
use std::collections::BTreeMap;

pub(crate) struct TabHistory<T, R: Routable, H: HistoryBackend> {
    pub(crate) adapter: WebHistoryAdapter<R, H>,
    tab_for: fn(&R) -> T,
    visits: BTreeMap<u32, (T, RouteEntry<R>)>,
}

impl<T: Copy + Ord + 'static, R: Routable, H: HistoryBackend> TabHistory<T, R, H> {
    pub(crate) fn new(
        mut adapter: WebHistoryAdapter<R, H>,
        tabs: &mut TabRouterState<T, R>,
        tab_for: fn(&R) -> T,
        hydrated: bool,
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
        let mut history = Self { adapter, tab_for, visits: BTreeMap::new() };
        history.remember(tabs);
        (history, forbidden)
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
        let root = matches!(step, Step::PopToRoot)
            || matches!(step, Step::SwitchTab(i) if i == tabs.active_tab_index());
        if root {
            let id = tabs.active_stack().entries()[0].entry_id;
            if let Some((&position, _)) = self.visits.range(..=self.adapter.position)
                .rev().find(|(_, (_, e))| e.entry_id == id)
            {
                return self.visit(tabs, position, None);
            }
            return tabs.plan(step);
        }
        let delta = match step {
            Step::Visit(visit) if visit.position.is_some() => {
                return self.visit(
                    tabs,
                    visit.position.ok_or(NavigationError::NotShown)?,
                    Some(visit.entry),
                );
            }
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
        let (route, anchor) = self.adapter.initial_route_with_anchor()?;
        let Some(state) = self.adapter.backend.current_state() else {
            let position = self.adapter.position.saturating_add(1);
            return Some(match tabs.plan(Step::Adopt(route)) {
                Ok(mut plan) => {
                    plan.arrived = Some(anchor);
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
        let views = Views::of(&route, &state.serials, state.entry_id);
        let entry = RouteEntry {
            entry_id: state.entry_id,
            route,
            views,
        };
        Some(match self.visit(tabs, state.position, Some(entry)) {
            Ok(mut plan) => {
                plan.arrived = Some(anchor);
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
            self.adapter.backend.go(*delta);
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
        let adopted = arrived.is_some() && matches!(plan.edit, Edit::Append { .. });
        let mut anchored = false;
        let mut result = tabs.commit(plan);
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
                if let Some(Some(anchor)) = arrived {
                    anchored = self.adapter.scroll_to_anchor(&anchor);
                }
            }
        } else {
            let mode = if matches!(action, NavigationAction::Replace | NavigationAction::Snapshot | NavigationAction::PopToRoot | NavigationAction::Pop) {
                HistoryMode::Replace
            } else {
                HistoryMode::Push
            };
            self.record(tabs, mode);
        }
        if switching && !anchored {
            self.adapter.restore_window(tabs.current());
        }
        result.can_go_back = self.adapter.has_earlier_entry() || tabs.can_go_back();
        result.can_go_forward = self.adapter.has_later_entry();
        self.adapter
            .sync_effective_head(tabs.modals(), tabs.current_route());
        result
    }
}
