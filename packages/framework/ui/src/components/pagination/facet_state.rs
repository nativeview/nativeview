//! Pure, deterministic state machine and reactive handle for [`super::FacetRail`].

use nativeview_reactive::{Signal, StoredValue};

/// One selectable option inside a [`FacetGroup`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacetOption {
    /// Machine value submitted in queries or URLs.
    pub value: String,
    /// Human-readable option label.
    pub label: String,
    /// Live count of matching items for this facet value.
    pub count: u64,
    /// Whether this option is currently selected.
    pub selected: bool,
    /// Optional SSR navigation URL toggling this facet value without JavaScript.
    pub href: Option<String>,
}

impl FacetOption {
    /// Creates an unselected [`FacetOption`] with `value`, `label`, and `count`.
    pub fn new(value: impl Into<String>, label: impl Into<String>, count: u64) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            count,
            selected: false,
            href: None,
        }
    }

    /// Sets the initial selection state.
    pub const fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Sets an optional SSR navigation URL.
    pub fn with_href(mut self, href: impl Into<String>) -> Self {
        self.href = Some(href.into());
        self
    }
}

/// One collapsible group of facet filter options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacetGroup {
    /// Stable group identifier (e.g. `"category"`, `"status"`).
    pub id: String,
    /// Visible group heading.
    pub label: String,
    /// Options contained in this group.
    pub options: Vec<FacetOption>,
    /// When `true`, multiple options may be selected concurrently; when `false`, selecting one
    /// clears other options in the same group.
    pub multi_select: bool,
    /// Whether this group starts collapsed.
    pub collapsed_by_default: bool,
}

impl FacetGroup {
    /// Creates a multi-select expanded [`FacetGroup`].
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        options: Vec<FacetOption>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            options,
            multi_select: true,
            collapsed_by_default: false,
        }
    }

    /// Configures multi-select (`true`) vs single-select (`false`) mode.
    pub const fn with_multi_select(mut self, multi_select: bool) -> Self {
        self.multi_select = multi_select;
        self
    }

    /// Configures whether the group is collapsed initially.
    pub const fn with_collapsed_by_default(mut self, collapsed: bool) -> Self {
        self.collapsed_by_default = collapsed;
        self
    }
}

/// Derived chip representing one active facet selection for one-click removal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveFilterChip {
    /// Owning [`FacetGroup::id`].
    pub group_id: String,
    /// Selected [`FacetOption::value`].
    pub value: String,
    /// Display label formatted as `"{group}: {option}"`.
    pub label: String,
    /// Optional SSR navigation URL removing this filter (copied from [`FacetOption::href`]).
    pub remove_href: Option<String>,
}

/// Headless state machine for [`super::FacetRail`] managing multi/single-select toggles, group
/// collapse states, zero-count option suppression, active filter chips, and mobile drawer toggle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacetRailState {
    groups: Vec<FacetGroup>,
    collapsed: Vec<bool>,
    hide_zero_counts: bool,
    mobile_drawer_open: bool,
}

impl Default for FacetRailState {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl FacetRailState {
    /// Creates a [`FacetRailState`] from `groups` with `hide_zero_counts` enabled by default so
    /// zero-result choices are suppressed unless already selected.
    pub fn new(groups: Vec<FacetGroup>) -> Self {
        let collapsed = groups.iter().map(|g| g.collapsed_by_default).collect();
        Self {
            groups,
            collapsed,
            hide_zero_counts: true,
            mobile_drawer_open: false,
        }
    }

    /// Configures whether unselected options with `count == 0` are hidden.
    pub const fn with_hide_zero_counts(mut self, hide: bool) -> Self {
        self.hide_zero_counts = hide;
        self
    }

    /// Replaces the facet groups while preserving user-toggled collapse states by group `id`.
    pub fn set_groups(&mut self, groups: Vec<FacetGroup>) {
        let next_collapsed = groups
            .iter()
            .map(|g| {
                self.groups
                    .iter()
                    .position(|old| old.id == g.id)
                    .and_then(|idx| self.collapsed.get(idx).copied())
                    .unwrap_or(g.collapsed_by_default)
            })
            .collect();
        self.groups = groups;
        self.collapsed = next_collapsed;
    }

    /// Returns all facet groups.
    #[inline]
    pub fn groups(&self) -> &[FacetGroup] {
        &self.groups
    }

    /// Returns whether zero-count unselected options are suppressed.
    #[inline]
    pub const fn hide_zero_counts(&self) -> bool {
        self.hide_zero_counts
    }

    /// Updates zero-count option suppression.
    pub fn set_hide_zero_counts(&mut self, hide: bool) {
        self.hide_zero_counts = hide;
    }

    /// Returns whether the mobile facet disclosure/drawer is currently open.
    #[inline]
    pub const fn mobile_drawer_open(&self) -> bool {
        self.mobile_drawer_open
    }

    /// Sets the mobile facet disclosure/drawer state.
    pub fn set_mobile_drawer_open(&mut self, open: bool) {
        self.mobile_drawer_open = open;
    }

    /// Toggles the mobile facet disclosure/drawer, returning the new open state.
    pub fn toggle_mobile_drawer(&mut self) -> bool {
        self.mobile_drawer_open = !self.mobile_drawer_open;
        self.mobile_drawer_open
    }

    /// Returns whether group `group_id` is currently collapsed (zero allocations).
    #[inline]
    pub fn is_group_collapsed(&self, group_id: &str) -> bool {
        self.groups
            .iter()
            .position(|g| g.id == group_id)
            .and_then(|i| self.collapsed.get(i).copied())
            .unwrap_or(false)
    }

    /// Toggles the collapsed state of `group_id`, returning `Some(now_collapsed)` when found.
    pub fn toggle_group_collapsed(&mut self, group_id: &str) -> Option<bool> {
        let idx = self.groups.iter().position(|g| g.id == group_id)?;
        let slot = self.collapsed.get_mut(idx)?;
        *slot = !*slot;
        Some(*slot)
    }

    /// Returns `true` when option `(group_id, value)` is currently selected (zero allocations).
    #[inline]
    pub fn is_selected(&self, group_id: &str, value: &str) -> bool {
        self.groups
            .iter()
            .find(|g| g.id == group_id)
            .and_then(|g| g.options.iter().find(|o| o.value == value))
            .is_some_and(|o| o.selected)
    }

    /// Counts all currently selected options across every group (zero allocations).
    #[inline]
    pub fn active_count(&self) -> usize {
        self.groups
            .iter()
            .flat_map(|g| g.options.iter())
            .filter(|o| o.selected)
            .count()
    }

    /// Counts selected options within a single group (zero allocations).
    #[inline]
    pub fn group_active_count(&self, group_id: &str) -> usize {
        self.groups
            .iter()
            .find(|g| g.id == group_id)
            .map_or(0, |g| g.options.iter().filter(|o| o.selected).count())
    }

    /// Returns `true` when `opt` should be displayed under current `hide_zero_counts` rules.
    /// Selected options always remain visible even when `count == 0` so users can remove them.
    #[inline]
    pub const fn is_option_visible(&self, opt: &FacetOption) -> bool {
        !self.hide_zero_counts || opt.count > 0 || opt.selected
    }

    /// Iterates over visible options in `group_id` with zero heap allocations.
    pub fn visible_options<'a>(
        &'a self,
        group_id: &str,
    ) -> impl Iterator<Item = &'a FacetOption> + 'a {
        let hide = self.hide_zero_counts;
        self.groups
            .iter()
            .find(|g| g.id == group_id)
            .into_iter()
            .flat_map(|g| g.options.iter())
            .filter(move |o| !hide || o.count > 0 || o.selected)
    }

    /// Toggles `(group_id, value)`, enforcing single-select exclusivity when
    /// `group.multi_select == false`. Returns `Some(now_selected)` when the option existed.
    pub fn toggle(&mut self, group_id: &str, value: &str) -> Option<bool> {
        let group = self.groups.iter_mut().find(|g| g.id == group_id)?;
        let target_idx = group.options.iter().position(|o| o.value == value)?;
        let next = !group.options[target_idx].selected;
        if !group.multi_select && next {
            for opt in &mut group.options {
                opt.selected = false;
            }
        }
        group.options[target_idx].selected = next;
        Some(next)
    }

    /// Clears all selected options inside `group_id`, returning `true` if any changed.
    pub fn clear_group(&mut self, group_id: &str) -> bool {
        let Some(group) = self.groups.iter_mut().find(|g| g.id == group_id) else {
            return false;
        };
        let mut changed = false;
        for opt in &mut group.options {
            if opt.selected {
                opt.selected = false;
                changed = true;
            }
        }
        changed
    }

    /// Clears every selected option across all groups, returning `true` if any changed.
    pub fn clear_all(&mut self) -> bool {
        let mut changed = false;
        for group in &mut self.groups {
            for opt in &mut group.options {
                if opt.selected {
                    opt.selected = false;
                    changed = true;
                }
            }
        }
        changed
    }

    /// Derives [`ActiveFilterChip`]s for all currently selected options in deterministic order.
    pub fn active_chips(&self) -> Vec<ActiveFilterChip> {
        let mut chips = Vec::new();
        for group in &self.groups {
            for opt in &group.options {
                if opt.selected {
                    chips.push(ActiveFilterChip {
                        group_id: group.id.clone(),
                        value: opt.value.clone(),
                        label: format!("{}: {}", group.label, opt.label),
                        remove_href: opt.href.clone(),
                    });
                }
            }
        }
        chips
    }
}

/// Copyable reactive handle owning a [`FacetRailState`].
#[derive(Clone, Copy)]
pub struct FacetRailHandle {
    state: StoredValue<FacetRailState>,
    rev: Signal<u64>,
}

/// Allocates a scope-owned [`FacetRailHandle`] initialized with `groups`.
pub fn use_facet_rail(groups: Vec<FacetGroup>) -> FacetRailHandle {
    FacetRailHandle {
        state: StoredValue::new(FacetRailState::new(groups)),
        rev: Signal::new(0),
    }
}

impl FacetRailHandle {
    fn bump(&self) {
        self.rev.set(self.rev.peek().wrapping_add(1));
    }

    /// Subscribes to revisions and borrows the underlying [`FacetRailState`].
    pub fn with_state<R>(&self, f: impl FnOnce(&FacetRailState) -> R) -> R {
        let _ = self.rev.get();
        self.state.with(f)
    }

    /// Mutates the underlying [`FacetRailState`] and notifies subscribers.
    pub fn with_state_mut<R>(&self, f: impl FnOnce(&mut FacetRailState) -> R) -> R {
        let out = self.state.with_mut(f);
        self.bump();
        out
    }

    /// Replaces the facet groups while keeping collapse states by ID.
    pub fn set_groups(&self, groups: Vec<FacetGroup>) {
        self.with_state_mut(|s| s.set_groups(groups));
    }

    /// Sets zero-count suppression.
    pub fn set_hide_zero_counts(&self, hide: bool) {
        self.with_state_mut(|s| s.set_hide_zero_counts(hide));
    }

    /// Toggles `(group_id, value)` and returns `Some(now_selected)`.
    pub fn toggle(&self, group_id: &str, value: &str) -> Option<bool> {
        let out = self.state.with_mut(|s| s.toggle(group_id, value));
        if out.is_some() {
            self.bump();
        }
        out
    }

    /// Clears all selections in `group_id`.
    pub fn clear_group(&self, group_id: &str) -> bool {
        let changed = self.state.with_mut(|s| s.clear_group(group_id));
        if changed {
            self.bump();
        }
        changed
    }

    /// Clears all selections across all groups.
    pub fn clear_all(&self) -> bool {
        let changed = self.state.with_mut(FacetRailState::clear_all);
        if changed {
            self.bump();
        }
        changed
    }

    /// Toggles collapsed state of `group_id`.
    pub fn toggle_group_collapsed(&self, group_id: &str) -> Option<bool> {
        let out = self.state.with_mut(|s| s.toggle_group_collapsed(group_id));
        if out.is_some() {
            self.bump();
        }
        out
    }

    /// Toggles mobile drawer disclosure state.
    pub fn toggle_mobile_drawer(&self) -> bool {
        let open = self.state.with_mut(FacetRailState::toggle_mobile_drawer);
        self.bump();
        open
    }

    /// Sets mobile drawer disclosure state.
    pub fn set_mobile_drawer_open(&self, open: bool) {
        self.with_state_mut(|s| s.set_mobile_drawer_open(open));
    }

    /// Returns active filter chips.
    pub fn active_chips(&self) -> Vec<ActiveFilterChip> {
        self.with_state(FacetRailState::active_chips)
    }

    /// Returns total active selection count.
    pub fn active_count(&self) -> usize {
        self.with_state(FacetRailState::active_count)
    }
}
