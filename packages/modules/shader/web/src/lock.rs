//! CSS size locks and pure HiDPI geometry helpers for auto-sized shader `<canvas>` elements.
//!
//! Mirrors `packages/modules/canvas/web/src/lock.rs`: when raising a `<canvas>`'s backing buffer
//! at `dpr > 1` would expand an unconstrained (`auto`) CSS axis, the renderer locks that axis to
//! its logical CSS pixel size in Rust and emits it through `WebTableSystem::write_inline_css` so
//! core inline-style writes never drop it and `ResizeObserver` never enters a feedback growth loop
//! ([INV:web-no-dom-readback]).

#[cfg(any(target_arch = "wasm32", test))]
use std::cell::RefCell;
#[cfg(any(target_arch = "wasm32", test))]
use std::collections::HashMap;
#[cfg(any(target_arch = "wasm32", test))]
use std::fmt::Write as _;

#[cfg(any(target_arch = "wasm32", test))]
use nativeview_store::NodeId;

/// Maximum backing buffer dimension in physical pixels per axis.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) const MAX_BACKING_DIM: u32 = 4096;

/// Pinned CSS width/height in logical pixels (`None` means that axis is unconstrained).
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct CssLock {
    pub(crate) w: Option<f64>,
    pub(crate) h: Option<f64>,
}

#[cfg(any(target_arch = "wasm32", test))]
thread_local! {
    static LOCKS: RefCell<HashMap<(u64, NodeId), CssLock>> = RefCell::new(HashMap::new());
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn get(system: u64, node: NodeId) -> CssLock {
    LOCKS.with_borrow(|m| m.get(&(system, node)).copied().unwrap_or_default())
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn update(system: u64, node: NodeId, f: impl FnOnce(&mut CssLock)) {
    LOCKS.with_borrow_mut(|m| {
        let lock = m.entry((system, node)).or_default();
        f(lock);
        if *lock == CssLock::default() {
            m.remove(&(system, node));
        }
    });
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn forget(system: u64, node: NodeId) {
    LOCKS.with_borrow_mut(|m| m.remove(&(system, node)));
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn forget_system(system: u64) {
    LOCKS.with_borrow_mut(|m| m.retain(|&(s, _), _| s != system));
}

/// Appends the lock's inline CSS declarations to the node's inline style buffer.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn write_css(system: u64, node: NodeId, out: &mut String) {
    let lock = get(system, node);
    if let Some(w) = lock.w {
        let _ = write!(out, "width:{w}px;");
    }
    if let Some(h) = lock.h {
        let _ = write!(out, "height:{h}px;");
    }
}

/// Resolves logical CSS pixel dimensions: prefers live positive finite layout box
/// (`clientWidth`/`clientHeight`), falling back to explicit `Layout` points, then `300x150`.
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn resolve_logical_size(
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

/// Returns `true` when raising the `<canvas>` backing attribute to `backing` expanded its CSS box
/// past `logical`, proving the axis is CSS `auto` and must be locked to `logical`px.
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn auto_axis_needs_css_lock(logical: f64, after_backing_css: f64, backing: u32) -> bool {
    f64::from(backing) > logical + 0.5
        && after_backing_css.is_finite()
        && after_backing_css > logical + 0.5
}

/// Computes DPR-scaled backing dimensions clamped to `[1, MAX_BACKING_DIM]`.
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn compute_backing_size(logical_w: f64, logical_h: f64, dpr: f64) -> (u32, u32) {
    (
        ((logical_w * dpr).round() as u32).clamp(1, MAX_BACKING_DIM),
        ((logical_h * dpr).round() as u32).clamp(1, MAX_BACKING_DIM),
    )
}

/// Whether a resize-observer repaint (`!force_all`) should skip a currently hidden `0x0` canvas.
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn should_skip_hidden_resize(force_all: bool, css_w: f64, css_h: f64) -> bool {
    !force_all && !(css_w.is_finite() && css_h.is_finite() && css_w > 0.0 && css_h > 0.0)
}
