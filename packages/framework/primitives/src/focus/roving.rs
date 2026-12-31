//! Roving tabindex keyboard navigator ([`RovingFocus`]) for composite widgets (`Tabs`, `Menu`).

use nativeview_tables::LayoutDirection;

use super::{FocusableEntry, Orientation};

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

    /// Returns the index of the active entry, if any. It can be disabled by now, see [`Self::set_items`].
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

    /// Replaces the entry list while preserving the place of the active item by ID.
    ///
    /// An item that is disabled now keeps its place, but nothing is active until the next navigation, which goes on
    /// from there: whoever repeats a step up to its limit must not trigger another item.
    pub fn set_items(&mut self, items: Vec<FocusableEntry>) {
        let prev_id = self
            .active_index
            .and_then(|at| self.items.get(at))
            .map(|e| e.id.clone());
        self.items = items;
        self.active_index = prev_id
            .and_then(|id| self.items.iter().position(|e| e.id == id))
            .or_else(|| self.first_enabled().filter(|_| !self.cleared));
    }

    /// Activates no entry until the next navigation or activation (the pointer left the item it
    /// highlighted). The first enabled entry stays the tab stop.
    pub fn clear_active(&mut self) {
        self.active_index = None;
        self.cleared = true;
    }

    /// Returns `true` when active focus was explicitly cleared via [`Self::clear_active`] and has
    /// not yet been re-activated by navigation or focus.
    pub fn is_cleared(&self) -> bool {
        self.cleared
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
        let rtl_horiz =
            self.orientation == Orientation::Horizontal && self.direction == LayoutDirection::Rtl;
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
        let is_enabled = |at: &usize| self.items.get(*at).is_some_and(|e| !e.disabled);
        let target = self
            .active_index
            .filter(is_enabled)
            .or_else(|| self.first_enabled());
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
