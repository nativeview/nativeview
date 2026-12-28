//! Pure, deterministic, zero-allocation steady-state state machine for [`crate::widgets::sidebar`].
//!
//! Owns:
//! - Desktop presentation modes (`Expanded`, `Rail`, `Hidden`) with preserved desktop preference
//!   across mobile/desktop breakpoint transitions and mobile drawer open state.
//! - Hierarchical navigation entries with collapsible subgroups (`expanded_groups`).
//! - **Collapsed-ancestor fallback anchoring** (`resolved_active_anchor`): when an active item
//!   lives inside a collapsed branch, the active gliding indicator resolves to the nearest visible
//!   collapsed ancestor so the pill glides up onto the parent and back down upon re-expansion.
//! - Full RTL-aware WAI-ARIA navigation/tree keyboard handling (`ArrowDown`, `ArrowUp`,
//!   `ArrowRight`, `ArrowLeft`, `Home`, `End`, `Enter`, `Space`) with disabled and collapsed
//!   subtree skipping and zero steady-state heap allocations (`handle_key_ref`).

use nativeview_abi::hash::HashSet;

/// Upper bound on parent-chain walks to guard against malformed cyclic parent links.
pub const MAX_SIDEBAR_DEPTH: usize = 16;

/// Visual presentation mode of a desktop [`super::Panel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SidebarMode {
    /// Full-width sidebar showing icons, labels, badges, section headers, and nested subgroups.
    #[default]
    Expanded,
    /// Compact icon-only rail (labels, badges, and nested rows collapse cleanly).
    Rail,
    /// Completely collapsed (`0px` width; toggleable via `SidebarTrigger` or shortcut).
    Hidden,
}

impl SidebarMode {
    /// Stable `data-mode` attribute token.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Expanded => "expanded",
            Self::Rail => "rail",
            Self::Hidden => "hidden",
        }
    }

    /// Returns `true` when the sidebar is in icon-only [`Self::Rail`] mode.
    #[inline]
    pub const fn is_rail(self) -> bool {
        matches!(self, Self::Rail)
    }

    /// Returns `true` when the sidebar is completely [`Self::Hidden`].
    #[inline]
    pub const fn is_hidden(self) -> bool {
        matches!(self, Self::Hidden)
    }
}

nativeview_abi::impl_variant_cases!(SidebarMode => Expanded, Rail, Hidden);

/// Target collapsed mode toggled by [`SidebarState::toggle`] on desktop viewports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SidebarCollapseBehavior {
    /// Toggling cycles between [`SidebarMode::Expanded`] and [`SidebarMode::Rail`].
    #[default]
    Rail,
    /// Toggling cycles between [`SidebarMode::Expanded`] and [`SidebarMode::Hidden`].
    Hidden,
}

impl SidebarCollapseBehavior {
    /// Collapsed [`SidebarMode`] corresponding to this behavior.
    #[inline]
    pub const fn collapsed_mode(self) -> SidebarMode {
        match self {
            Self::Rail => SidebarMode::Rail,
            Self::Hidden => SidebarMode::Hidden,
        }
    }
}

/// Structural metadata for one navigation row registered in a [`super::Root`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarEntry {
    /// Stable item identifier.
    pub id: String,
    /// Parent subgroup item identifier (`None` for top-level entries).
    pub parent_id: Option<String>,
    /// Whether this entry owns collapsible child entries.
    pub has_children: bool,
    /// Disabled entries are skipped by keyboard navigation and cannot be activated.
    pub disabled: bool,
    /// Whether activating this entry selects it (`true` for standard rows and selectable group
    /// rows like `"Projects"`; `false` for disclosure-only group headers).
    pub selectable: bool,
}

impl SidebarEntry {
    /// Creates an enabled, selectable top-level sidebar entry.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            parent_id: None,
            has_children: false,
            disabled: false,
            selectable: true,
        }
    }

    /// Associates this entry as a child of `parent_id`.
    #[must_use]
    pub fn with_parent(mut self, parent_id: impl Into<String>) -> Self {
        self.parent_id = Some(parent_id.into());
        self
    }

    /// Marks whether this entry owns collapsible children.
    #[must_use]
    pub const fn with_children(mut self, has_children: bool) -> Self {
        self.has_children = has_children;
        self
    }

    /// Marks whether this entry is disabled.
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Marks whether activating this entry selects it as the active route/item.
    #[must_use]
    pub const fn with_selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }
}

/// Zero-allocation borrowed keyboard navigation outcome from [`SidebarState::handle_key_ref`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarKeyActionRef<'a> {
    /// Key was not handled by sidebar navigation.
    None,
    /// Move keyboard focus to entry `id`.
    Focus(&'a str),
    /// Select / activate entry `id`.
    Activate(&'a str),
    /// Expand (`true`) or collapse (`false`) subgroup `id`.
    ToggleExpand(&'a str, bool),
}

/// Owned keyboard navigation outcome returned by [`SidebarState::handle_key`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarKeyAction {
    /// Key was not handled by sidebar navigation.
    None,
    /// Move keyboard focus to entry `id`.
    Focus(String),
    /// Select / activate entry `id`.
    Activate(String),
    /// Expand (`true`) or collapse (`false`) subgroup `id`.
    ToggleExpand(String, bool),
}

impl SidebarKeyActionRef<'_> {
    /// Converts this borrowed action into an owned [`SidebarKeyAction`].
    #[must_use]
    pub fn to_owned(self) -> SidebarKeyAction {
        match self {
            Self::None => SidebarKeyAction::None,
            Self::Focus(id) => SidebarKeyAction::Focus(id.to_owned()),
            Self::Activate(id) => SidebarKeyAction::Activate(id.to_owned()),
            Self::ToggleExpand(id, open) => SidebarKeyAction::ToggleExpand(id.to_owned(), open),
        }
    }
}

/// Pure, deterministic state machine for a responsive collapsible navigation sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarState {
    mode: SidebarMode,
    desktop_mode: SidebarMode,
    collapse_behavior: SidebarCollapseBehavior,
    is_mobile: bool,
    mobile_open: bool,
    active_id: Option<String>,
    expanded: HashSet<String>,
}

impl Default for SidebarState {
    fn default() -> Self {
        Self::new()
    }
}

impl SidebarState {
    /// Creates an expanded desktop sidebar state with no active item or expanded subgroups.
    #[must_use]
    pub fn new() -> Self {
        Self {
            mode: SidebarMode::Expanded,
            desktop_mode: SidebarMode::Expanded,
            collapse_behavior: SidebarCollapseBehavior::Rail,
            is_mobile: false,
            mobile_open: false,
            active_id: None,
            expanded: HashSet::default(),
        }
    }

    /// Sets the initial desktop [`SidebarMode`].
    #[must_use]
    pub const fn with_mode(mut self, mode: SidebarMode) -> Self {
        self.mode = mode;
        self.desktop_mode = mode;
        self
    }

    /// Sets what mode [`Self::toggle`] collapses into on desktop viewports.
    #[must_use]
    pub const fn with_collapse_behavior(mut self, behavior: SidebarCollapseBehavior) -> Self {
        self.collapse_behavior = behavior;
        self
    }

    /// Sets the initially active item identifier.
    #[must_use]
    pub fn with_active(mut self, id: impl Into<String>) -> Self {
        let s = id.into();
        self.active_id = (!s.is_empty()).then_some(s);
        self
    }

    /// Seeds initially expanded subgroup identifiers.
    #[must_use]
    pub fn with_expanded(mut self, ids: impl IntoIterator<Item = String>) -> Self {
        self.expanded.extend(ids);
        self
    }

    /// Current effective [`SidebarMode`].
    #[inline]
    pub const fn mode(&self) -> SidebarMode {
        self.mode
    }

    /// Remembered desktop [`SidebarMode`] restored when leaving mobile breakpoints.
    #[inline]
    pub const fn desktop_mode(&self) -> SidebarMode {
        self.desktop_mode
    }

    /// Configured desktop collapse target (`Rail` vs `Hidden`).
    #[inline]
    pub const fn collapse_behavior(&self) -> SidebarCollapseBehavior {
        self.collapse_behavior
    }

    /// Whether the viewport is currently below the mobile drawer breakpoint.
    #[inline]
    pub const fn is_mobile(&self) -> bool {
        self.is_mobile
    }

    /// Whether the mobile edge drawer is currently open.
    #[inline]
    pub const fn is_mobile_open(&self) -> bool {
        self.mobile_open
    }

    /// Currently selected / active item identifier, if any.
    #[inline]
    pub fn active_id(&self) -> Option<&str> {
        self.active_id.as_deref()
    }

    /// Returns `true` when subgroup `group_id` is currently expanded.
    #[inline]
    pub fn is_expanded(&self, group_id: &str) -> bool {
        self.expanded.contains(group_id)
    }

    /// Sets desktop collapse behavior (`Rail` vs `Hidden`).
    #[inline]
    pub fn set_collapse_behavior(&mut self, behavior: SidebarCollapseBehavior) {
        self.collapse_behavior = behavior;
    }

    /// Explicitly sets the sidebar [`SidebarMode`] (also updating `desktop_mode` when on desktop).
    pub fn set_mode(&mut self, mode: SidebarMode) -> bool {
        let changed = self.mode != mode;
        self.mode = mode;
        if !self.is_mobile {
            self.desktop_mode = mode;
        }
        changed
    }

    /// Transitions between desktop and mobile breakpoint states, preserving `desktop_mode` across
    /// viewport resizes and closing the mobile drawer cleanly when crossing breakpoints.
    pub fn set_mobile(&mut self, is_mobile: bool) -> bool {
        if self.is_mobile == is_mobile {
            return false;
        }
        self.is_mobile = is_mobile;
        if is_mobile {
            self.mobile_open = false;
            self.mode = SidebarMode::Expanded;
        } else {
            self.mobile_open = false;
            self.mode = self.desktop_mode;
        }
        true
    }

    /// Opens or closes the mobile drawer sheet.
    pub fn set_mobile_open(&mut self, open: bool) -> bool {
        if self.mobile_open == open {
            return false;
        }
        self.mobile_open = open;
        true
    }

    /// Toggles sidebar visibility: opens/closes the mobile drawer on mobile viewports, or cycles
    /// `Expanded <-> collapse_behavior` on desktop viewports.
    pub fn toggle(&mut self) {
        if self.is_mobile {
            self.mobile_open = !self.mobile_open;
        } else {
            let next = match self.mode {
                SidebarMode::Expanded => self.collapse_behavior.collapsed_mode(),
                SidebarMode::Rail | SidebarMode::Hidden => SidebarMode::Expanded,
            };
            self.set_mode(next);
        }
    }

    /// Returns `true` when the sidebar is considered open for `aria-expanded` on triggers.
    #[inline]
    pub const fn is_open(&self) -> bool {
        if self.is_mobile {
            self.mobile_open
        } else {
            matches!(self.mode, SidebarMode::Expanded)
        }
    }

    /// Selects `id` as the active navigation item. Returns `true` if the active item changed.
    pub fn select(&mut self, id: impl Into<String>) -> bool {
        let next = id.into();
        let next_opt = (!next.is_empty()).then_some(next);
        if self.active_id == next_opt {
            return false;
        }
        self.active_id = next_opt;
        true
    }

    /// Expands or collapses `group_id`. Returns `true` if state changed.
    pub fn set_expanded(&mut self, group_id: &str, open: bool) -> bool {
        if open {
            self.expanded.insert(group_id.to_owned())
        } else {
            self.expanded.remove(group_id)
        }
    }

    /// Toggles expansion of `group_id` and returns the new open state.
    pub fn toggle_expanded(&mut self, group_id: &str) -> bool {
        if self.expanded.contains(group_id) {
            self.expanded.remove(group_id);
            false
        } else {
            self.expanded.insert(group_id.to_owned());
            true
        }
    }

    /// Returns `true` when every ancestor subgroup of `entry` is currently expanded (and, in
    /// [`SidebarMode::Rail`], only top-level entries remain visible).
    pub fn is_entry_visible(&self, entries: &[SidebarEntry], entry: &SidebarEntry) -> bool {
        if self.mode.is_rail() && !self.is_mobile && entry.parent_id.is_some() {
            return false;
        }
        let mut parent = entry.parent_id.as_deref();
        let mut depth = 0usize;
        while let Some(pid) = parent {
            if depth >= MAX_SIDEBAR_DEPTH || !self.expanded.contains(pid) {
                return false;
            }
            depth += 1;
            parent = entries
                .iter()
                .find(|e| e.id == pid)
                .and_then(|e| e.parent_id.as_deref());
        }
        true
    }

    /// Resolves which entry's anchor should own the active gliding indicator right now
    /// (**collapsed-ancestor fallback anchoring**, strictly 0-alloc).
    ///
    /// - If `active_id` is currently visible, returns `active_id`.
    /// - If `active_id` is nested inside one or more collapsed subgroups (or hidden because desktop
    ///   collapsed into [`SidebarMode::Rail`]), walks up `parent_id` and returns the nearest
    ///   visible ancestor so the active indicator glides cleanly up onto the parent row and glides
    ///   right back down when re-expanded.
    /// - If `active_id` is not registered in `entries` (flat sidebar without explicit entry
    ///   registration), returns `active_id` directly.
    #[must_use]
    pub fn resolved_active_anchor<'a>(&'a self, entries: &'a [SidebarEntry]) -> Option<&'a str> {
        let active = self.active_id.as_deref()?;
        let Some(entry) = entries.iter().find(|e| e.id == active) else {
            return Some(active);
        };
        if self.is_entry_visible(entries, entry) {
            return Some(entry.id.as_str());
        }
        let mut cur_parent = entry.parent_id.as_deref();
        let mut depth = 0usize;
        while let Some(pid) = cur_parent {
            if depth >= MAX_SIDEBAR_DEPTH {
                break;
            }
            depth += 1;
            if let Some(parent_entry) = entries.iter().find(|e| e.id == pid) {
                if self.is_entry_visible(entries, parent_entry) {
                    return Some(parent_entry.id.as_str());
                }
                cur_parent = parent_entry.parent_id.as_deref();
            } else {
                break;
            }
        }
        None
    }

    /// Evaluates a keyboard navigation key (`ArrowDown`, `ArrowUp`, `ArrowRight`, `ArrowLeft`,
    /// `Home`, `End`, `Enter`, `Space`) with RTL mirroring and zero heap allocations.
    #[must_use]
    pub fn handle_key_ref<'a>(
        &self,
        entries: &'a [SidebarEntry],
        current_id: &str,
        key: &str,
        is_rtl: bool,
        wrap: bool,
    ) -> SidebarKeyActionRef<'a> {
        let is_navigable = |e: &SidebarEntry| !e.disabled && self.is_entry_visible(entries, e);
        let cur_idx = entries
            .iter()
            .position(|e| e.id == current_id && is_navigable(e));

        match key {
            "ArrowDown" => self
                .step_visible(entries, cur_idx, true, wrap, is_navigable)
                .map_or(SidebarKeyActionRef::None, |i| {
                    SidebarKeyActionRef::Focus(entries[i].id.as_str())
                }),
            "ArrowUp" => self
                .step_visible(entries, cur_idx, false, wrap, is_navigable)
                .map_or(SidebarKeyActionRef::None, |i| {
                    SidebarKeyActionRef::Focus(entries[i].id.as_str())
                }),
            "Home" => entries
                .iter()
                .find(|e| is_navigable(e))
                .map_or(SidebarKeyActionRef::None, |e| {
                    SidebarKeyActionRef::Focus(e.id.as_str())
                }),
            "End" => entries
                .iter()
                .rev()
                .find(|e| is_navigable(e))
                .map_or(SidebarKeyActionRef::None, |e| {
                    SidebarKeyActionRef::Focus(e.id.as_str())
                }),
            "ArrowRight" | "ArrowLeft" => {
                let Some(idx) = cur_idx else {
                    return SidebarKeyActionRef::None;
                };
                let entry = &entries[idx];
                let expand_key = if is_rtl { "ArrowLeft" } else { "ArrowRight" };
                if key == expand_key {
                    if !entry.has_children || (self.mode.is_rail() && !self.is_mobile) {
                        return SidebarKeyActionRef::None;
                    }
                    if !self.is_expanded(&entry.id) {
                        return SidebarKeyActionRef::ToggleExpand(entry.id.as_str(), true);
                    }
                    // Already expanded: move focus to first visible enabled child.
                    entries
                        .iter()
                        .find(|c| {
                            c.parent_id.as_deref() == Some(entry.id.as_str()) && is_navigable(c)
                        })
                        .map_or(SidebarKeyActionRef::None, |c| {
                            SidebarKeyActionRef::Focus(c.id.as_str())
                        })
                } else {
                    // Collapse key (`ArrowLeft` in LTR, `ArrowRight` in RTL). Guard against
                    // mutating preserved `expanded` state while collapsed to desktop `Rail`.
                    if !(self.mode.is_rail() && !self.is_mobile)
                        && entry.has_children
                        && self.is_expanded(&entry.id)
                    {
                        return SidebarKeyActionRef::ToggleExpand(entry.id.as_str(), false);
                    }
                    if let Some(pid) = entry.parent_id.as_deref()
                        && let Some(parent) =
                            entries.iter().find(|e| e.id == pid && is_navigable(e))
                    {
                        return SidebarKeyActionRef::Focus(parent.id.as_str());
                    }
                    SidebarKeyActionRef::None
                }
            }
            "Enter" | " " | "Space" => {
                let Some(idx) = cur_idx else {
                    return SidebarKeyActionRef::None;
                };
                let entry = &entries[idx];
                if entry.selectable {
                    SidebarKeyActionRef::Activate(entry.id.as_str())
                } else if entry.has_children {
                    SidebarKeyActionRef::ToggleExpand(
                        entry.id.as_str(),
                        !self.is_expanded(&entry.id),
                    )
                } else {
                    SidebarKeyActionRef::None
                }
            }
            _ => SidebarKeyActionRef::None,
        }
    }

    /// Evaluates `key`, mutating `self` for `Activate` / `ToggleExpand` and returning the owned
    /// [`SidebarKeyAction`] for focus transfer or callbacks.
    pub fn handle_key(
        &mut self,
        entries: &[SidebarEntry],
        current_id: &str,
        key: &str,
        is_rtl: bool,
        wrap: bool,
    ) -> SidebarKeyAction {
        let action = self
            .handle_key_ref(entries, current_id, key, is_rtl, wrap)
            .to_owned();
        match &action {
            SidebarKeyAction::Activate(id) => {
                self.select(id.clone());
            }
            SidebarKeyAction::ToggleExpand(id, open) => {
                self.set_expanded(id, *open);
            }
            SidebarKeyAction::Focus(_) | SidebarKeyAction::None => {}
        }
        action
    }

    fn step_visible(
        &self,
        entries: &[SidebarEntry],
        cur_idx: Option<usize>,
        forward: bool,
        wrap: bool,
        is_navigable: impl Fn(&SidebarEntry) -> bool,
    ) -> Option<usize> {
        let len = entries.len();
        if len == 0 {
            return None;
        }
        let Some(cur) = cur_idx else {
            return if forward {
                entries.iter().position(&is_navigable)
            } else {
                entries.iter().rposition(&is_navigable)
            };
        };
        if wrap {
            for step in 1..=len {
                let next = if forward {
                    (cur + step) % len
                } else {
                    (cur + len - (step % len)) % len
                };
                if is_navigable(&entries[next]) {
                    return Some(next);
                }
            }
            None
        } else if forward {
            ((cur + 1)..len).find(|&i| is_navigable(&entries[i]))
        } else {
            (0..cur).rev().find(|&i| is_navigable(&entries[i]))
        }
    }
}
