//! Zero-allocation live bottom-sheet obstruction height tracking
//! ([`SheetObstructionContext`], [`SheetObstructionProvider`], [`use_sheet_obstruction_height`],
//! [`use_sheet_obstruction_signal`]) so underlying scroll containers and active anchors keep clear
//! of open `Peek`/`Half` bottom sheets 1:1 across drags, detent changes, and dismissal.

use nativeview_reactive::{
    LocalSignal, ReadSignal, ScopeId, StoredValue, current_scope_id, provide_context,
    try_use_context,
};
use nativeview_view::{AnyView, View, component};

use super::presenter::{MAX_STACKED_SHEETS, SheetToken};

const EPS: f32 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq)]
struct ObstructionEntry {
    token: SheetToken,
    height_px: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ObstructionTable {
    next_token: u64,
    entries: [Option<ObstructionEntry>; MAX_STACKED_SHEETS],
}

impl Default for ObstructionTable {
    #[inline]
    fn default() -> Self {
        Self {
            next_token: 1,
            entries: [None; MAX_STACKED_SHEETS],
        }
    }
}

impl ObstructionTable {
    fn register(&mut self, height_px: f32) -> SheetToken {
        let token = SheetToken(self.next_token);
        self.next_token = self.next_token.wrapping_add(1).max(1);
        let h = sanitize_height(height_px);
        if let Some(slot) = self.entries.iter_mut().find(|s| s.is_none()) {
            *slot = Some(ObstructionEntry {
                token,
                height_px: h,
            });
        }
        token
    }

    fn update(&mut self, token: SheetToken, height_px: f32) -> bool {
        let h = sanitize_height(height_px);
        for slot in &mut self.entries {
            if let Some(e) = slot
                && e.token == token
            {
                let changed = (e.height_px - h).abs() > EPS;
                e.height_px = h;
                return changed;
            }
        }
        false
    }

    fn unregister(&mut self, token: SheetToken) -> bool {
        for slot in &mut self.entries {
            if let Some(e) = slot
                && e.token == token
            {
                *slot = None;
                return true;
            }
        }
        false
    }

    #[inline]
    fn max_height_px(&self) -> f32 {
        self.entries
            .iter()
            .flatten()
            .map(|e| e.height_px)
            .fold(0.0f32, f32::max)
    }
}

#[inline]
fn sanitize_height(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// Copyable context publishing the maximum visible bottom-edge obstruction height (in logical px)
/// across open bottom sheets in its subtree. Automatically provided by [`super::SheetPresenter`]
/// and [`SheetObstructionProvider`].
#[derive(Clone, Copy)]
pub struct SheetObstructionContext {
    table: StoredValue<ObstructionTable>,
    max_height_px: LocalSignal<f32>,
}

impl SheetObstructionContext {
    /// Creates a new obstruction context owned by `scope`.
    #[inline]
    pub fn new_in_scope(scope: ScopeId) -> Self {
        Self {
            table: StoredValue::new_in_scope(scope, ObstructionTable::default()),
            max_height_px: LocalSignal::new_in_scope(scope, 0.0),
        }
    }

    /// Registers a bottom sheet and updates the published obstruction height.
    pub fn register(self, initial_height_px: f32) -> SheetToken {
        let mut token = SheetToken(0);
        let mut next_max = 0.0f32;
        let _ = self.table.try_write(|t| {
            token = t.register(initial_height_px);
            next_max = t.max_height_px();
        });
        self.publish(next_max);
        token
    }

    /// Updates a registered bottom sheet's visible height in logical px (zero allocations; notifies
    /// reactive readers only when the aggregate maximum changes).
    pub fn update(self, token: SheetToken, height_px: f32) {
        let mut next_max = None;
        let _ = self.table.try_write(|t| {
            if t.update(token, height_px) {
                next_max = Some(t.max_height_px());
            }
        });
        if let Some(m) = next_max {
            self.publish(m);
        }
    }

    /// Unregisters a bottom sheet and recomputes the published obstruction height.
    pub fn unregister(self, token: SheetToken) {
        let mut next_max = None;
        let _ = self.table.try_write(|t| {
            if t.unregister(token) {
                next_max = Some(t.max_height_px());
            }
        });
        if let Some(m) = next_max {
            self.publish(m);
        }
    }

    /// Reads and tracks the live maximum bottom-sheet obstruction height in logical px.
    #[inline]
    pub fn height_px(self) -> f32 {
        self.max_height_px.try_with(|&v| v).unwrap_or(0.0)
    }

    /// Returns a read-only reactive signal of the live bottom-sheet obstruction height in logical px.
    #[inline]
    pub fn height_signal(self) -> ReadSignal<f32> {
        self.max_height_px.read_only()
    }

    #[inline]
    fn publish(self, next_max: f32) {
        let prev = self.max_height_px.try_with_untracked(|&v| v).unwrap_or(0.0);
        if (prev - next_max).abs() > EPS || (next_max == 0.0 && prev != 0.0) {
            let _ = self.max_height_px.try_set(next_max);
        }
    }
}

/// Returns the nearest enclosing [`SheetObstructionContext`], if installed by
/// [`super::SheetPresenter`] or [`SheetObstructionProvider`].
#[inline]
pub fn try_use_sheet_obstruction() -> Option<SheetObstructionContext> {
    try_use_context::<SheetObstructionContext>()
}

/// Reads and tracks the live bottom-edge obstruction height (in logical px) published by open
/// bottom sheets inside the enclosing [`super::SheetPresenter`] or [`SheetObstructionProvider`].
///
/// Returns `0.0` when no bottom sheet is open or no provider is present.
#[inline]
pub fn use_sheet_obstruction_height() -> f32 {
    try_use_sheet_obstruction().map_or(0.0, SheetObstructionContext::height_px)
}

/// Returns the live reactive signal of the bottom-edge obstruction height (in logical px), when
/// inside a [`super::SheetPresenter`] or [`SheetObstructionProvider`].
#[inline]
pub fn use_sheet_obstruction_signal() -> Option<ReadSignal<f32>> {
    try_use_sheet_obstruction().map(SheetObstructionContext::height_signal)
}

/// Standalone scope provider for [`use_sheet_obstruction_height`] when not wrapped in
/// [`super::SheetPresenter`] (which installs the same context automatically).
#[component]
pub fn SheetObstructionProvider(children: AnyView) -> impl View {
    let ctx = SheetObstructionContext::new_in_scope(current_scope_id());
    provide_context(ctx);
    children
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obstruction_table_tracks_multiple_sheets_and_clears_on_unregister() {
        let mut t = ObstructionTable::default();
        assert_eq!(t.max_height_px(), 0.0);
        let a = t.register(58.0);
        assert_eq!(t.max_height_px(), 58.0);
        let b = t.register(320.0);
        assert_eq!(t.max_height_px(), 320.0);
        assert!(t.update(b, 120.0));
        assert_eq!(t.max_height_px(), 120.0);
        assert!(t.unregister(b));
        assert_eq!(t.max_height_px(), 58.0);
        assert!(t.unregister(a));
        assert_eq!(t.max_height_px(), 0.0);
    }

    #[test]
    fn obstruction_table_sanitizes_invalid_heights() {
        let mut t = ObstructionTable::default();
        let a = t.register(f32::NAN);
        assert_eq!(t.max_height_px(), 0.0);
        let _ = t.update(a, -40.0);
        assert_eq!(t.max_height_px(), 0.0);
        let _ = t.update(a, f32::INFINITY);
        assert_eq!(t.max_height_px(), 0.0);
    }
}
