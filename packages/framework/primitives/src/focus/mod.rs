//! Deterministic focus management and keyboard navigation engine (`FocusScope`, `FocusTrap`,
//! and `RovingFocus`) for accessible dialogs, popovers, tabs, menus, and toolbars.

mod roving;
mod trap;

use nativeview_reactive::{LocalSignal, provide_context, try_use_context};
use nativeview_tables::FocusModality;
use nativeview_view::{AnyView, View, component};

pub use roving::RovingFocus;
pub use trap::{FocusTrap, FocusTrapAction, LiveFocusTrapSync, validate_return_focus};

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
            let valid = self.items.iter().any(|e| !e.disabled && e.id == *active_id);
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
            Some(cur) => self.items.iter().position(|e| e.id == cur).unwrap_or(0),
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

/// Provides a shared [`FocusScope`] signal to descendant components for cross-widget focus tracking.
#[component]
pub fn FocusScopeProvider(children: AnyView) -> impl View {
    #[cfg(feature = "overlays")]
    crate::hover_intent::ensure_surface_focus_suppression();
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

/// Restores focus to `id` and arms surface+target-bound tooltip focus-return suppression for `id`.
pub fn notify_focus_scope_restored(id: &str) {
    notify_focus_scope(id);
    #[cfg(feature = "overlays")]
    if !id.is_empty() {
        crate::hover_intent::suppress_focus_return_for(
            nativeview_timer::now_ms(),
            Some(id.to_owned()),
        );
    }
}
