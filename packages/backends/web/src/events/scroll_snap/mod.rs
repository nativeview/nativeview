//! Non-bubbling DOM `scroll` and `scrollsnapchange` delegation (`wasm32`), including
//! Safari/Firefox `scrollend` + debounced-`scroll` fallback and programmatic `scrollTo` guards.

#[cfg(target_arch = "wasm32")]
mod dom;

use nativeview_abi::hash::HashMap;
use nativeview_abi::NodeId;

#[cfg(target_arch = "wasm32")]
pub(crate) use dom::{
    attach_keyboard_dismiss_scroll, attach_scroll_listener, attach_scroll_prepare_listener,
    attach_scroll_snap_listener, ScrollSnapListenerGuard,
};

/// Subpixel comparison epsilon (`px`) for matching programmatic `scrollTo` echo events and
/// settle positions without falsely suppressing fractional HiDPI user scrolls (e.g. `0.5px`).
const SCROLL_COORD_EPS: f64 = 1e-3;

#[inline]
fn scroll_coords_match(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() <= SCROLL_COORD_EPS && (a.1 - b.1).abs() <= SCROLL_COORD_EPS
}

/// Tracks expected subpixel `(scroll_left, scroll_top)` coordinates written programmatically via
/// `scrollTo` (`requested_scroll_seq` / `maintainVisibleContentPosition`) so echo `scroll` and
/// `scrollsnapchange` / fallback settle events are suppressed once without dropping user scrolls.
#[derive(Debug, Default)]
pub struct ProgrammaticScrollGuard {
    pending: HashMap<NodeId, (f64, f64)>,
}

impl ProgrammaticScrollGuard {
    /// Records the post-`scrollTo` `(scroll_left, scroll_top)` coordinates for `id`.
    #[inline]
    pub fn record(&mut self, id: NodeId, scroll_left: f64, scroll_top: f64) {
        self.pending.insert(id, (scroll_left, scroll_top));
    }

    /// Consumes any pending programmatic entry for `id` and returns `true` iff it matched
    /// `(scroll_left, scroll_top)` within subpixel tolerance.
    #[inline]
    pub fn consume_if_matches(&mut self, id: NodeId, scroll_left: f64, scroll_top: f64) -> bool {
        self.pending
            .remove(&id)
            .is_some_and(|expected| scroll_coords_match(expected, (scroll_left, scroll_top)))
    }

    /// Returns `true` when `id` has a pending programmatic `scrollTo` echo guard.
    #[inline]
    pub fn has_pending(&self, id: NodeId) -> bool {
        self.pending.contains_key(&id)
    }

    /// Removes any pending guard entry for `id`.
    #[inline]
    pub fn remove(&mut self, id: NodeId) {
        self.pending.remove(&id);
    }

    /// Clears all pending guard entries.
    #[inline]
    pub fn clear(&mut self) {
        self.pending.clear();
    }
}

/// Pure per-node settle-position tracker for Safari/Firefox `scrollend` / debounced-`scroll`
/// `ScrollEvent::Snap` fallback when native `scrollsnapchange` is absent.
#[derive(Debug, Default)]
pub struct ScrollSnapFallbackTracker {
    last_settled: HashMap<NodeId, (f64, f64)>,
}

impl ScrollSnapFallbackTracker {
    /// Updates `id`'s baseline position after a suppressed programmatic scroll without emitting.
    #[inline]
    pub fn sync_programmatic(&mut self, id: NodeId, scroll_left: f64, scroll_top: f64) {
        self.last_settled.insert(id, (scroll_left, scroll_top));
    }

    /// Commits a user scroll settle at `(scroll_left, scroll_top)` and returns `true` iff the
    /// container settled onto a different position than its previous baseline (default `(0.0, 0.0)`).
    #[inline]
    pub fn commit_settle(&mut self, id: NodeId, scroll_left: f64, scroll_top: f64) -> bool {
        let prev = self.last_settled.get(&id).copied().unwrap_or((0.0, 0.0));
        if scroll_coords_match(prev, (scroll_left, scroll_top)) {
            return false;
        }
        self.last_settled.insert(id, (scroll_left, scroll_top));
        true
    }

    /// Clears all tracked settle baselines.
    #[inline]
    pub fn clear(&mut self) {
        self.last_settled.clear();
    }
}

/// One scroll container's geometry in CSS px: its scroll offset, its viewport (client box) and
/// its scrollable content size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollMetrics {
    /// Current scroll offset `(x, y)`.
    pub offset: (f64, f64),
    /// Visible viewport size `(width, height)`.
    pub viewport: (f64, f64),
    /// Scrollable content size `(width, height)`.
    pub content: (f64, f64),
}

#[cfg(target_arch = "wasm32")]
impl ScrollMetrics {
    /// Reads `el`'s scroll offset, client size and scroll size.
    pub(crate) fn of(el: &web_sys::Element) -> Self {
        Self {
            offset: crate::scroll_dom::read_scroll_xy_f64(el),
            viewport: (el.client_width() as f64, el.client_height() as f64),
            content: (el.scroll_width() as f64, el.scroll_height() as f64),
        }
    }
}

/// Computes a bounded speculative prepare rect `(x, y, width, height)` ahead of a wheel or scroll
/// `delta` `(x, y)` (positive advances toward larger offset), extending 1–2 viewports along each
/// active axis and clamped to `[0, content]`. Returns `None` for non-finite/degenerate viewports
/// or when the projected rect does not extend past the current viewport.
pub fn compute_scroll_prepare_rect(
    metrics: ScrollMetrics,
    delta: (f64, f64),
) -> Option<(f32, f32, f32, f32)> {
    let ScrollMetrics {
        offset: (offset_x, offset_y),
        viewport: (viewport_w, viewport_h),
        content: (content_w, content_h),
    } = metrics;
    let (delta_x, delta_y) = delta;
    let positive = |v: f64| v.is_finite() && v > 0.0;
    if !positive(viewport_w) || !positive(viewport_h) {
        return None;
    }
    let cw = if content_w.is_finite() { content_w.max(viewport_w) } else { viewport_w };
    let ch = if content_h.is_finite() { content_h.max(viewport_h) } else { viewport_h };
    let max_x = (cw - viewport_w).max(0.0);
    let max_y = (ch - viewport_h).max(0.0);
    let ox = if offset_x.is_finite() { offset_x.max(0.0).min(max_x) } else { 0.0 };
    let oy = if offset_y.is_finite() { offset_y.max(0.0).min(max_y) } else { 0.0 };
    let dx = if delta_x.is_finite() { delta_x } else { 0.0 };
    let dy = if delta_y.is_finite() { delta_y } else { 0.0 };
    let lx = if dx != 0.0 { (dx.abs() * 3.0).max(viewport_w).min(2.0 * viewport_w) } else { 0.0 };
    let ly = if dy != 0.0 { (dy.abs() * 3.0).max(viewport_h).min(2.0 * viewport_h) } else { 0.0 };
    let rx0 = if dx < 0.0 { (ox - lx).max(0.0) } else { ox };
    let rx1 = if dx > 0.0 { (ox + viewport_w + lx).min(cw) } else { (ox + viewport_w).min(cw) };
    let ry0 = if dy < 0.0 { (oy - ly).max(0.0) } else { oy };
    let ry1 = if dy > 0.0 { (oy + viewport_h + ly).min(ch) } else { (oy + viewport_h).min(ch) };
    let rw = rx1 - rx0;
    let rh = ry1 - ry0;
    if !positive(rw) || !positive(rh) {
        return None;
    }
    let extends = (ox - rx0) > 0.5
        || (rx1 - (ox + viewport_w)) > 0.5
        || (oy - ry0) > 0.5
        || (ry1 - (oy + viewport_h)) > 0.5;
    extends.then_some((rx0 as f32, ry0 as f32, rw as f32, rh as f32))
}
