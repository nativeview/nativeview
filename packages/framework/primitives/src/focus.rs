//! Deterministic focus management and keyboard navigation engine (`FocusScope`, `FocusTrap`,
//! and `RovingFocus`) for accessible dialogs, popovers, tabs, menus, and toolbars.

use nativeview_reactive::{provide_context, try_use_context, LocalSignal};
use nativeview_tables::{FocusModality, LayoutDirection};
use nativeview_view::{component, AnyView, View};

/// Axis orientation for roving keyboard navigation and layout primitives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Orientation {
    /// Left-to-right (or right-to-left under RTL) horizontal axis.
    #[default]
    Horizontal,
    /// Top-to-bottom vertical axis.
    Vertical,
}

/// Ordered entry registered inside a [`FocusScope`] or [`RovingFocus`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusableEntry {
    /// Unique focusable element identifier within the scope.
    pub id: String,
    /// When `true`, keyboard traversal skips this entry.
    pub disabled: bool,
}

impl FocusableEntry {
    /// Creates an enabled focusable entry with the given `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            disabled: false,
        }
    }

    /// Creates a focusable entry with an explicit `disabled` flag.
    pub fn disabled(id: impl Into<String>, disabled: bool) -> Self {
        Self {
            id: id.into(),
            disabled,
        }
    }
}

/// Ordered focus scope tracking focusable elements, disabled state, modality, fallback target,
/// and deterministic adjacent-sibling recovery on unmount or disablement.
///
/// # Examples
///
/// ```
/// use nativeview_primitives::{FocusScope, FocusableEntry};
///
/// let mut scope = FocusScope::with_items([
///     FocusableEntry::new("save"),
///     FocusableEntry::new("cancel"),
/// ]);
/// assert_eq!(scope.focus_first(), Some("save"));
/// assert_eq!(scope.focus_next(true), Some("cancel"));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FocusScope {
    items: Vec<FocusableEntry>,
    active: Option<String>,
    modality: FocusModality,
    fallback_id: Option<String>,
}

impl FocusScope {
    /// Creates an empty focus scope.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a focus scope pre-populated with ordered `items`.
    pub fn with_items(items: impl IntoIterator<Item = FocusableEntry>) -> Self {
        Self {
            items: items.into_iter().collect(),
            active: None,
            modality: FocusModality::Pointer,
            fallback_id: None,
        }
    }

    /// Sets the fallback target focused when all siblings are removed or disabled.
    pub fn with_fallback(mut self, id: impl Into<String>) -> Self {
        self.fallback_id = Some(id.into());
        self
    }

    /// Updates or clears the fallback focus target ID.
    pub fn set_fallback(&mut self, id: Option<String>) {
        self.fallback_id = id;
    }

    /// Returns the configured fallback focus target ID, if any.
    pub fn fallback_id(&self) -> Option<&str> {
        self.fallback_id.as_deref()
    }

    /// Returns the most recent input [`FocusModality`] observed by this scope.
    pub fn modality(&self) -> FocusModality {
        self.modality
    }

    /// Records the active input [`FocusModality`] for focus-visible styling.
    pub fn set_modality(&mut self, modality: FocusModality) {
        self.modality = modality;
    }

    /// Returns all registered entries in traversal order.
    pub fn items(&self) -> &[FocusableEntry] {
        &self.items
    }

    /// Returns the currently focused item ID, if any.
    pub fn active(&self) -> Option<&str> {
        self.active.as_deref()
    }

    /// Recovers focus deterministically near `pivot_idx`: nearest following enabled sibling,
    /// then nearest preceding enabled sibling, then `fallback_id`, else `None`.
    fn recover_near_index(&self, pivot_idx: usize) -> Option<String> {
        let split = pivot_idx.min(self.items.len());
        if let Some(next) = self.items[split..].iter().find(|e| !e.disabled) {
            return Some(next.id.clone());
        }
        if let Some(prev) = self.items[..split].iter().rev().find(|e| !e.disabled) {
            return Some(prev.id.clone());
        }
        self.fallback_id.clone()
    }

    /// Registers an enabled focusable ID (updates disabled flag to `false` if already present).
    pub fn register(&mut self, id: impl Into<String>) {
        self.register_with_state(id, false);
    }

    /// Registers or updates a focusable ID with its `disabled` flag.
    pub fn register_with_state(&mut self, id: impl Into<String>, disabled: bool) {
        let id = id.into();
        if let Some(idx) = self.items.iter().position(|e| e.id == id) {
            self.items[idx].disabled = disabled;
            if disabled && self.active.as_deref() == Some(self.items[idx].id.as_str()) {
                self.active = self.recover_near_index(idx);
            }
        } else {
            self.items.push(FocusableEntry { id, disabled });
        }
    }

    /// Replaces the ordered item list while preserving active focus if still enabled, or
    /// recovering to the nearest surviving sibling near its prior index.
    pub fn set_items(&mut self, items: Vec<FocusableEntry>) {
        let prev_idx = self
            .active
            .as_deref()
            .and_then(|aid| self.items.iter().position(|e| e.id == aid))
            .unwrap_or(0);
        self.items = items;
        if let Some(ref active_id) = self.active {
            let valid = self
                .items
                .iter()
                .any(|e| !e.disabled && e.id == *active_id);
            if !valid {
                self.active = self.recover_near_index(prev_idx);
            }
        }
    }

    /// Removes `id` from the scope, recovering focus to an adjacent enabled sibling if active.
    pub fn unregister(&mut self, id: &str) {
        let prev_idx = self.items.iter().position(|e| e.id == id).unwrap_or(0);
        self.items.retain(|e| e.id != id);
        if self.active.as_deref() == Some(id) {
            self.active = self.recover_near_index(prev_idx);
        }
    }

    /// Updates whether `id` is disabled, recovering focus if the active item is disabled.
    pub fn set_disabled(&mut self, id: &str, disabled: bool) {
        if let Some(idx) = self.items.iter().position(|e| e.id == id) {
            self.items[idx].disabled = disabled;
            if disabled && self.active.as_deref() == Some(id) {
                self.active = self.recover_near_index(idx);
            }
        }
    }

    /// Moves active focus to `id` if it is registered and enabled; returns `true` on success.
    pub fn focus(&mut self, id: &str) -> bool {
        if self.items.iter().any(|e| !e.disabled && e.id == id) {
            self.active = Some(id.to_owned());
            true
        } else {
            false
        }
    }

    /// Clears active focus within this scope.
    pub fn blur(&mut self) {
        self.active = None;
    }

    fn first_enabled_id(&self) -> Option<&str> {
        self.items
            .iter()
            .find(|e| !e.disabled)
            .map(|e| e.id.as_str())
    }

    fn last_enabled_id(&self) -> Option<&str> {
        self.items
            .iter()
            .rev()
            .find(|e| !e.disabled)
            .map(|e| e.id.as_str())
    }

    /// Focuses the first enabled item in traversal order and returns its ID.
    pub fn focus_first(&mut self) -> Option<&str> {
        self.active = self.first_enabled_id().map(str::to_owned);
        self.active.as_deref()
    }

    /// Focuses the last enabled item in traversal order and returns its ID.
    pub fn focus_last(&mut self) -> Option<&str> {
        self.active = self.last_enabled_id().map(str::to_owned);
        self.active.as_deref()
    }

    /// Moves focus forward to the next enabled item, wrapping to the first item when `wrap == true`.
    pub fn focus_next(&mut self, wrap: bool) -> Option<&str> {
        let len = self.items.len();
        if len == 0 {
            self.active = None;
            return None;
        }
        let start = match self.active.as_deref() {
            Some(cur) => match self.items.iter().position(|e| e.id == cur) {
                Some(idx) => idx + 1,
                None => 0,
            },
            None => 0,
        };
        for offset in 0..len {
            let idx = start + offset;
            if idx >= len && !wrap {
                break;
            }
            let wrapped = idx % len;
            if !self.items[wrapped].disabled {
                self.active = Some(self.items[wrapped].id.clone());
                return self.active.as_deref();
            }
        }
        self.active.as_deref()
    }

    /// Moves focus backward to the previous enabled item, wrapping to the last item when `wrap == true`.
    pub fn focus_prev(&mut self, wrap: bool) -> Option<&str> {
        let len = self.items.len();
        if len == 0 {
            self.active = None;
            return None;
        }
        let start = match self.active.as_deref() {
            Some(cur) => self
                .items
                .iter()
                .position(|e| e.id == cur)
                .unwrap_or(0),
            None => return self.focus_last(),
        };
        for step in 1..=len {
            if step > start && !wrap {
                break;
            }
            let idx = (start + len - (step % len)) % len;
            if !self.items[idx].disabled {
                self.active = Some(self.items[idx].id.clone());
                return self.active.as_deref();
            }
        }
        self.active.as_deref()
    }

    /// Returns `0` for registered enabled items and `-1` otherwise.
    pub fn tab_index_for(&self, id: &str) -> i32 {
        match self.items.iter().find(|e| e.id == id) {
            Some(e) if !e.disabled => 0,
            _ => -1,
        }
    }
}

/// Outcome produced by [`FocusTrap::handle_key`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FocusTrapAction {
    /// Focus moved within the trap to this element ID.
    FocusChanged(String),
    /// Key was not handled by the trap.
    Ignored,
}

/// Focus trap for modal overlays (`Dialog`, `Popover`, `DropdownMenu`).
///
/// Traps `Tab` / `Shift+Tab` inside an ordered [`FocusScope`] and restores the previously
/// focused ID upon deactivation. `Escape` is not the trap's: an unconsumed `Escape` is a runtime
/// close request delivered to the overlay's `onclose` ([INV:close-request-single-path]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FocusTrap {
    scope: FocusScope,
    open: bool,
    previous_focus: Option<String>,
}

impl FocusTrap {
    /// Creates an inactive focus trap over the ordered `items`.
    pub fn new(items: impl IntoIterator<Item = FocusableEntry>) -> Self {
        Self {
            scope: FocusScope::with_items(items),
            open: false,
            previous_focus: None,
        }
    }

    /// Creates an inactive focus trap from an iterator of enabled item IDs.
    pub fn from_ids<I, S>(ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::new(ids.into_iter().map(FocusableEntry::new))
    }

    /// Returns `true` while the trap is active.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Returns the currently focused item ID inside the trap, if any.
    pub fn active(&self) -> Option<&str> {
        self.scope.active()
    }

    /// Returns the element ID that will receive focus when the trap deactivates.
    pub fn previous_focus(&self) -> Option<&str> {
        self.previous_focus.as_deref()
    }

    /// Returns a shared reference to the underlying [`FocusScope`].
    pub fn scope(&self) -> &FocusScope {
        &self.scope
    }

    /// Returns a mutable reference to the underlying [`FocusScope`].
    pub fn scope_mut(&mut self) -> &mut FocusScope {
        &mut self.scope
    }

    /// Activates the trap, remembering `previous_focus` and focusing the first enabled child.
    pub fn activate(&mut self, previous_focus: Option<String>) -> Option<&str> {
        self.open = true;
        self.previous_focus = previous_focus;
        self.scope.focus_first()
    }

    /// Deactivates the trap, clearing active trap focus and returning the focus ID to restore.
    pub fn deactivate(&mut self) -> Option<String> {
        self.open = false;
        self.scope.blur();
        self.previous_focus.take()
    }

    /// Processes a keyboard event (`Tab`, `Shift+Tab`) while the trap is open.
    pub fn handle_key(&mut self, key: &str, shift: bool) -> FocusTrapAction {
        if !self.open {
            return FocusTrapAction::Ignored;
        }
        match key {
            "Tab" => {
                let next = if shift {
                    self.scope.focus_prev(true)
                } else {
                    self.scope.focus_next(true)
                };
                match next {
                    Some(id) => FocusTrapAction::FocusChanged(id.to_owned()),
                    None => FocusTrapAction::Ignored,
                }
            }
            _ => FocusTrapAction::Ignored,
        }
    }
}

/// Roving tabindex keyboard navigator for composite widgets (`Tabs`, `DropdownMenu`).
///
/// Supports `ArrowLeft`/`ArrowRight` (horizontal) or `ArrowUp`/`ArrowDown` (vertical) plus
/// `Home`/`End`, skipping disabled items automatically.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RovingFocus {
    items: Vec<FocusableEntry>,
    active_index: Option<usize>,
    orientation: Orientation,
    direction: LayoutDirection,
    loop_navigation: bool,
    /// Cleared on purpose ([`Self::clear_active`]): changing the items activates none.
    cleared: bool,
}

impl RovingFocus {
    /// Creates an empty roving focus controller along `orientation`.
    pub fn new(orientation: Orientation) -> Self {
        Self {
            items: Vec::new(),
            active_index: None,
            orientation,
            direction: LayoutDirection::Ltr,
            loop_navigation: true,
            cleared: false,
        }
    }

    /// Creates a roving focus controller pre-populated with `items`, activating the first enabled entry.
    pub fn with_items(
        orientation: Orientation,
        items: impl IntoIterator<Item = FocusableEntry>,
    ) -> Self {
        let items: Vec<FocusableEntry> = items.into_iter().collect();
        let active_index = items.iter().position(|e| !e.disabled);
        Self {
            items,
            active_index,
            orientation,
            direction: LayoutDirection::Ltr,
            loop_navigation: true,
            cleared: false,
        }
    }

    /// Configures the reading direction used to interpret horizontal arrow keys.
    pub fn with_direction(mut self, direction: LayoutDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Updates the active [`LayoutDirection`].
    pub fn set_direction(&mut self, direction: LayoutDirection) {
        self.direction = direction;
    }

    /// Returns the active [`LayoutDirection`].
    pub fn direction(&self) -> LayoutDirection {
        self.direction
    }

    /// Configures whether arrow navigation wraps around at either end.
    pub fn with_loop(mut self, enabled: bool) -> Self {
        self.loop_navigation = enabled;
        self
    }

    /// Returns the navigation axis [`Orientation`].
    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// Returns the ordered list of entries managed by this roving focus controller.
    pub fn items(&self) -> &[FocusableEntry] {
        &self.items
    }

    /// Returns the index of the active entry, if any.
    pub fn active_index(&self) -> Option<usize> {
        self.active_index
    }

    /// Returns the ID of the active enabled entry, if any.
    pub fn active_id(&self) -> Option<&str> {
        self.active_index
            .and_then(|i| self.items.get(i))
            .filter(|e| !e.disabled)
            .map(|e| e.id.as_str())
    }

    /// Replaces the entry list while preserving the active item by ID if still enabled.
    pub fn set_items(&mut self, items: Vec<FocusableEntry>) {
        let prev_id = self.active_id().map(str::to_owned);
        self.items = items;
        self.active_index = prev_id
            .as_deref()
            .and_then(|id| self.items.iter().position(|e| !e.disabled && e.id == id))
            .or_else(|| self.first_enabled().filter(|_| !self.cleared));
    }

    /// Activates no entry until the next navigation or activation (the pointer left the item it
    /// highlighted). The first enabled entry stays the tab stop.
    pub fn clear_active(&mut self) {
        self.active_index = None;
        self.cleared = true;
    }

    /// Activates the first enabled entry, now or when the first items arrive.
    pub fn activate_first(&mut self) {
        self.cleared = false;
        self.active_index = self.first_enabled();
    }

    /// Activates `idx` if it exists and is enabled, returning `Some(idx)` on success.
    pub fn set_active_index(&mut self, idx: usize) -> Option<usize> {
        if self.items.get(idx).is_some_and(|e| !e.disabled) {
            self.active_index = Some(idx);
            self.cleared = false;
            Some(idx)
        } else {
            None
        }
    }

    /// Activates the enabled entry matching `id` and returns its index.
    pub fn set_active_id(&mut self, id: &str) -> Option<usize> {
        let idx = self.items.iter().position(|e| !e.disabled && e.id == id)?;
        self.set_active_index(idx)
    }

    /// Returns the index of the first enabled entry, if any.
    pub fn first_enabled(&self) -> Option<usize> {
        self.items.iter().position(|e| !e.disabled)
    }

    /// Returns the index of the last enabled entry, if any.
    pub fn last_enabled(&self) -> Option<usize> {
        self.items.iter().rposition(|e| !e.disabled)
    }

    fn step_enabled(&self, forward: bool) -> Option<usize> {
        let len = self.items.len();
        if len == 0 {
            return None;
        }
        let Some(cur) = self.active_index else {
            return if forward {
                self.first_enabled()
            } else {
                self.last_enabled()
            };
        };
        for delta in 1..=len {
            let candidate = if forward {
                let raw = cur + delta;
                if raw >= len {
                    if !self.loop_navigation {
                        return Some(cur);
                    }
                    raw % len
                } else {
                    raw
                }
            } else if delta > cur {
                if !self.loop_navigation {
                    return Some(cur);
                }
                (cur + len - (delta % len)) % len
            } else {
                cur - delta
            };
            if !self.items[candidate].disabled {
                return Some(candidate);
            }
        }
        None
    }

    /// Processes directional / `Home` / `End` keys, skipping disabled items and flipping
    /// `ArrowLeft` / `ArrowRight` under [`LayoutDirection::Rtl`] for horizontal orientation.
    pub fn handle_key(&mut self, key: &str) -> Option<usize> {
        let rtl_horiz = self.orientation == Orientation::Horizontal
            && self.direction == LayoutDirection::Rtl;
        let next = match (self.orientation, key) {
            (Orientation::Horizontal, "ArrowRight") => self.step_enabled(!rtl_horiz),
            (Orientation::Horizontal, "ArrowLeft") => self.step_enabled(rtl_horiz),
            (Orientation::Vertical, "ArrowDown") => self.step_enabled(true),
            (Orientation::Vertical, "ArrowUp") => self.step_enabled(false),
            (_, "Home") => self.first_enabled(),
            (_, "End") => self.last_enabled(),
            _ => return None,
        };
        next.and_then(|idx| self.set_active_index(idx))
    }

    /// Returns `0` for the active enabled item (or first enabled if unset) and `-1` otherwise.
    pub fn tab_index_for(&self, index: usize) -> i32 {
        let target = self.active_index.or_else(|| self.first_enabled());
        if target == Some(index) && self.items.get(index).is_some_and(|e| !e.disabled) {
            0
        } else {
            -1
        }
    }

    /// Returns `0` if `id` is the active enabled roving tab stop and `-1` otherwise.
    pub fn tab_index_for_id(&self, id: &str) -> i32 {
        self.items
            .iter()
            .position(|e| e.id == id)
            .map(|i| self.tab_index_for(i))
            .unwrap_or(-1)
    }
}

/// Provides a shared [`FocusScope`] signal to descendant components for cross-widget focus tracking.
#[component]
pub fn FocusScopeProvider(children: AnyView) -> impl View {
    provide_context(LocalSignal::new(FocusScope::new()));
    children
}

/// Returns the shared [`FocusScope`] signal from the nearest [`FocusScopeProvider`], if mounted.
pub fn use_focus_scope() -> Option<LocalSignal<FocusScope>> {
    try_use_context::<LocalSignal<FocusScope>>()
}

/// Helper to read the currently focused ID from the nearest [`FocusScopeProvider`].
pub fn current_focused_id() -> Option<String> {
    use_focus_scope().and_then(|sig| sig.with(|s| s.active().map(str::to_owned)))
}

/// Helper to update active focus inside the nearest [`FocusScopeProvider`], if present.
pub fn notify_focus_scope(id: &str) {
    if let Some(sig) = use_focus_scope() {
        sig.with_mut(|scope| {
            scope.register(id);
            scope.focus(id);
        });
    }
}
