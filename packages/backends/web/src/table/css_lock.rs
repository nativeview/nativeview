//! Shared inline CSS size locks and HiDPI geometry helpers for [`super::WebTableSystem`] leaves
//! declaring [`super::WebTableCaps::INLINE_CSS`].
//!
//! When raising a replaced element's physical backing buffer at `dpr > 1` would expand an
//! unconstrained (`auto`) CSS axis, the leaf locks that axis to its logical CSS pixel size here
//! and emits it via `write_inline_css`, so core inline-style writes never drop it and
//! `ResizeObserver` never enters a feedback growth loop (`[INV:web-no-dom-readback]`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;

use nativeview_store::NodeId;

/// Pinned CSS width/height in logical pixels (`None` means that axis is unconstrained).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct CssSizeLock {
    /// Locked inline CSS `width` in px, if any.
    pub w: Option<f64>,
    /// Locked inline CSS `height` in px, if any.
    pub h: Option<f64>,
}

/// Per-module table of `(system_id, node_id)` -> [`CssSizeLock`] entries.
#[derive(Default)]
pub struct InlineCssLocks {
    locks: RefCell<HashMap<(u64, NodeId), CssSizeLock>>,
}

impl InlineCssLocks {
    /// Creates an empty inline CSS lock store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the active [`CssSizeLock`] for `(system, node)`.
    #[must_use]
    pub fn get(&self, system: u64, node: NodeId) -> CssSizeLock {
        self.locks
            .borrow()
            .get(&(system, node))
            .copied()
            .unwrap_or_default()
    }

    /// Mutates the lock for `(system, node)`, pruning default/empty entries automatically.
    pub fn update(&self, system: u64, node: NodeId, f: impl FnOnce(&mut CssSizeLock)) {
        let mut m = self.locks.borrow_mut();
        let lock = m.entry((system, node)).or_default();
        f(lock);
        if *lock == CssSizeLock::default() {
            m.remove(&(system, node));
        }
    }

    /// Removes any lock stored for `(system, node)`.
    pub fn forget(&self, system: u64, node: NodeId) {
        self.locks.borrow_mut().remove(&(system, node));
    }

    /// Removes all locks belonging to `system`.
    pub fn forget_system(&self, system: u64) {
        self.locks.borrow_mut().retain(|&(s, _), _| s != system);
    }

    /// Appends the lock's inline CSS declarations (`width:...px;height:...px;`) to `out`.
    pub fn write_css(&self, system: u64, node: NodeId, out: &mut String) {
        let lock = self.get(system, node);
        if let Some(w) = lock.w {
            let _ = write!(out, "width:{w}px;");
        }
        if let Some(h) = lock.h {
            let _ = write!(out, "height:{h}px;");
        }
    }
}

/// Resolves logical CSS pixel dimensions: prefers live positive finite layout bounds
/// (`clientWidth`/`clientHeight`), falling back to explicit `Layout` points, then `300x150`.
#[inline]
#[must_use]
pub fn resolve_logical_size(
    rect_w: f64,
    rect_h: f64,
    explicit_w: Option<f64>,
    explicit_h: Option<f64>,
) -> (f64, f64) {
    let pick = |rect: f64, explicit: Option<f64>, fallback: f64| {
        if rect.is_finite() && rect > 0.0 {
            rect
        } else if let Some(v) = explicit.filter(|v| v.is_finite() && *v > 0.0) {
            v
        } else {
            fallback
        }
    };
    (pick(rect_w, explicit_w, 300.0), pick(rect_h, explicit_h, 150.0))
}

/// Returns `true` when raising a physical backing attribute to `backing` expanded its CSS box
/// past `logical`, proving the axis is CSS `auto` and must lock to `logical`px.
#[inline]
#[must_use]
pub fn auto_axis_needs_css_lock(logical: f64, after_backing_css: f64, backing: u32) -> bool {
    f64::from(backing) > logical + 0.5
        && after_backing_css.is_finite()
        && after_backing_css > logical + 0.5
}

/// Returns `true` when a resize-observer repaint (`!force_all`) should skip a hidden `0x0` box.
#[inline]
#[must_use]
pub fn should_skip_hidden_resize(force_all: bool, css_w: f64, css_h: f64) -> bool {
    !force_all && !(css_w.is_finite() && css_h.is_finite() && css_w > 0.0 && css_h > 0.0)
}

/// Computes DPR-scaled physical backing dimensions clamped to `[1, max_dim]`.
#[inline]
#[must_use]
pub fn compute_backing_size(logical_w: f64, logical_h: f64, dpr: f64, max_dim: u32) -> (u32, u32) {
    (
        ((logical_w * dpr).round() as u32).clamp(1, max_dim),
        ((logical_h * dpr).round() as u32).clamp(1, max_dim),
    )
}

/// Stack-formats a decimal `usize` into `buf` without heap allocation.
#[inline]
pub fn format_usize_ascii(mut v: usize, buf: &mut [u8; 20]) -> &str {
    if v == 0 {
        buf[19] = b'0';
        return core::str::from_utf8(&buf[19..]).unwrap_or("0");
    }
    let mut pos = buf.len();
    while v > 0 {
        pos -= 1;
        buf[pos] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    core::str::from_utf8(&buf[pos..]).unwrap_or("0")
}

/// Returns the browser window's `devicePixelRatio` clamped to `[1.0, 4.0]`.
#[cfg(target_arch = "wasm32")]
#[inline]
#[must_use]
pub fn current_clamped_dpr() -> f64 {
    web_sys::window()
        .map(|win| win.device_pixel_ratio())
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(1.0)
        .clamp(1.0, 4.0)
}
