//! Viewport visibility observation (`LayoutEvent::Visibility`), options, and shared pure
//! intersection geometry across Web (`IntersectionObserver`) and native (`LaidOutScene`) hosts.
//!
//! # `NvEvent` 6-Word Payload Layout (`table == NV_TABLE_LAYOUT && event == Visibility`)
//! - `payload[0]`: `flags: u32` (`NV_VISIBILITY_FLAG_VISIBLE` | `NV_VISIBILITY_FLAG_INITIAL`)
//! - `payload[1]`: `ratio.to_bits()` (`f32` in `0.0..=1.0`)
//! - `payload[2]`: `visible_width.to_bits()` (`f32 >= 0.0`, logical pixels)
//! - `payload[3]`: `visible_height.to_bits()` (`f32 >= 0.0`, logical pixels)
//! - `payload[4..6]`: reserved (`0`)
//! - `bytes`: MUST be empty (`0` arena bytes)

use crate::id::{EventFlags, NodeId, SurfaceId, TimestampUs};

use super::{EventBatchBuf, EventValidationError, LayoutEvent, NvEvent, NV_TABLE_LAYOUT};

nativeview_abi_macros::abi_consts! {
    pub(crate) const VISIBILITY_ABI_CONSTS;

    /// Visibility payload flag bit 0: target node currently intersects the expanded viewport at or
    /// above its configured threshold.
    #[nativeview_abi(hex)]
    pub const NV_VISIBILITY_FLAG_VISIBLE: u32 = 1 << 0;
    /// Visibility payload flag bit 1: first visibility report emitted after subscribing or remount.
    #[nativeview_abi(hex)]
    pub const NV_VISIBILITY_FLAG_INITIAL: u32 = 1 << 1;
    /// Basis-point quantization scale (`10_000` maps `0.0..=1.0` to `0..=10_000` in a `u16`).
    pub const NV_VISIBILITY_THRESHOLD_SCALE: u32 = 10_000;
}

const VISIBILITY_KNOWN_FLAGS: u32 = NV_VISIBILITY_FLAG_VISIBLE | NV_VISIBILITY_FLAG_INITIAL;

const VISIBILITY_FORBIDDEN_EVENT_FLAGS: u32 = EventFlags::UTF8_BYTES.0
    | EventFlags::INLINE_KEY_UTF8.0
    | EventFlags::KEY_SPLIT_BYTES.0
    | EventFlags::CUSTOM_NAMED.0
    | EventFlags::TARGET_LOCAL_NORM.0
    | EventFlags::RAW_POINTER.0
    | EventFlags::POINTER_EXT.0
    | EventFlags::SCRUB.0;

/// Configuration for the composable `on_visible` / `on_visible_with` node modifier.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VisibilityOptions {
    /// Minimum visible area ratio (`0.0..=1.0`) required to report `visible = true`.
    /// `0.0` (default) triggers as soon as any pixel (or 0-area sentinel) enters the margin box.
    pub threshold: f32,
    /// Viewport expansion/contraction margin `[top, right, bottom, left]` in logical pixels
    /// (matches CSS `IntersectionObserver` `rootMargin`). Positive values expand; negative shrink.
    pub root_margin: [f32; 4],
    /// When `true`, fires at most once when the node becomes visible (`visible == true`), then
    /// automatically unsubscribes.
    pub once: bool,
}

impl Default for VisibilityOptions {
    #[inline]
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl VisibilityOptions {
    /// Default options: `threshold = 0.0`, `root_margin = [0, 0, 0, 0]`, `once = false`.
    pub const DEFAULT: Self = Self {
        threshold: 0.0,
        root_margin: [0.0; 4],
        once: false,
    };

    /// Creates default [`VisibilityOptions`].
    #[inline]
    pub const fn new() -> Self {
        Self::DEFAULT
    }

    /// Sets the minimum intersection ratio (`0.0..=1.0`, non-finite coerced to `0.0`).
    #[inline]
    pub const fn threshold(mut self, ratio: f32) -> Self {
        self.threshold = if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// Sets uniform root margin on all four edges in logical pixels.
    #[inline]
    pub const fn root_margin_all(mut self, px: f32) -> Self {
        let v = if px.is_finite() { px } else { 0.0 };
        self.root_margin = [v, v, v, v];
        self
    }

    /// Sets symmetric vertical (`y`) and horizontal (`x`) root margins in logical pixels.
    #[inline]
    pub const fn root_margin_xy(mut self, x: f32, y: f32) -> Self {
        let vx = if x.is_finite() { x } else { 0.0 };
        let vy = if y.is_finite() { y } else { 0.0 };
        self.root_margin = [vy, vx, vy, vx];
        self
    }

    /// Sets explicit `[top, right, bottom, left]` root margins in logical pixels.
    #[inline]
    pub const fn root_margin(mut self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        const fn clean(v: f32) -> f32 {
            if v.is_finite() { v } else { 0.0 }
        }
        self.root_margin = [clean(top), clean(right), clean(bottom), clean(left)];
        self
    }

    /// Configures whether visibility observation fires once on first enter (`visible == true`).
    #[inline]
    pub const fn once(mut self, once: bool) -> Self {
        self.once = once;
        self
    }

    /// Quantizes [`Self::threshold`] into `0..=10_000` basis points for compact sparse-table storage.
    #[inline]
    pub fn threshold_bp(self) -> u16 {
        let t = if self.threshold.is_finite() {
            self.threshold.clamp(0.0, 1.0)
        } else {
            0.0
        };
        (t * NV_VISIBILITY_THRESHOLD_SCALE as f32).round() as u16
    }

    /// Quantizes [`Self::root_margin`] into `[i16; 4]` logical pixels for compact sparse-table storage.
    #[inline]
    pub fn margin_px_i16(self) -> [i16; 4] {
        let q = |v: f32| -> i16 {
            if !v.is_finite() {
                0
            } else {
                v.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16
            }
        };
        [
            q(self.root_margin[0]),
            q(self.root_margin[1]),
            q(self.root_margin[2]),
            q(self.root_margin[3]),
        ]
    }

    /// Returns `true` when packed representation matches [`Self::DEFAULT`] (needs no sparse row).
    #[inline]
    pub fn is_default_packed(self) -> bool {
        self.threshold_bp() == 0 && !self.once && self.margin_px_i16() == [0, 0, 0, 0]
    }

    /// Reconstructs [`VisibilityOptions`] from compact sparse-table fields.
    #[inline]
    pub fn from_packed(threshold_bp: u16, once: bool, margins: [i16; 4]) -> Self {
        let clamped_bp = threshold_bp.min(NV_VISIBILITY_THRESHOLD_SCALE as u16);
        Self {
            threshold: f32::from(clamped_bp) / NV_VISIBILITY_THRESHOLD_SCALE as f32,
            root_margin: [
                f32::from(margins[0]),
                f32::from(margins[1]),
                f32::from(margins[2]),
                f32::from(margins[3]),
            ],
            once,
        }
    }

    /// Unified visibility classification shared by Web (`IntersectionObserver`) and native
    /// (`LaidOutScene`) hosts.
    ///
    /// - Positive-area targets (`target_w * target_h > 0`) require positive overlap area
    ///   (`visible_w > 0 && visible_h > 0`), preventing flush adjacent boxes from reporting
    ///   visible, plus `ratio + 1e-6 >= threshold` when `threshold > 0`.
    /// - Zero-area sentinels (`target_w * target_h <= 0`, e.g. `0×0` or `100%×0` infinite-scroll
    ///   markers) are visible whenever `intersects` is true.
    #[inline]
    pub const fn classify_intersection(
        intersects: bool,
        target_w: f32,
        target_h: f32,
        visible_w: f32,
        visible_h: f32,
        ratio: f32,
        threshold: f32,
    ) -> bool {
        if !intersects || !ratio.is_finite() || !threshold.is_finite() {
            return false;
        }
        let thr = threshold.clamp(0.0, 1.0);
        let area = target_w.max(0.0) * target_h.max(0.0);
        if area <= 0.0 {
            return true;
        }
        if visible_w <= 0.0 || visible_h <= 0.0 {
            return false;
        }
        if thr <= 0.0 {
            true
        } else {
            ratio + 1e-6 >= thr
        }
    }
}

/// Decoded payload of a [`LayoutEvent::Visibility`] event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisibilityChange {
    /// `true` when the node entered / satisfies its visibility threshold; `false` when exited.
    pub visible: bool,
    /// Intersection ratio in `0.0..=1.0`.
    pub ratio: f32,
    /// Width of the visible clipped intersection rectangle in logical pixels.
    pub visible_width: f32,
    /// Height of the visible clipped intersection rectangle in logical pixels.
    pub visible_height: f32,
    /// `true` for the initial observation emitted when observation begins.
    pub initial: bool,
}

impl VisibilityChange {
    #[inline]
    pub(crate) const fn from_validated(ev: &NvEvent) -> Self {
        let flags = ev.payload[0];
        Self {
            visible: (flags & NV_VISIBILITY_FLAG_VISIBLE) != 0,
            ratio: ev.payload_f32(1),
            visible_width: ev.payload_f32(2),
            visible_height: ev.payload_f32(3),
            initial: (flags & NV_VISIBILITY_FLAG_INITIAL) != 0,
        }
    }
}

/// Input fields for pushing a [`LayoutEvent::Visibility`] event into [`EventBatchBuf`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisibilityEventInput {
    /// Target surface identifier.
    pub surface: SurfaceId,
    /// Observed node identifier.
    pub node: NodeId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Current visibility state (`true` = visible / entered, `false` = hidden / exited).
    pub visible: bool,
    /// Intersection ratio in `0.0..=1.0`.
    pub ratio: f32,
    /// Visible intersection rectangle width in logical pixels.
    pub visible_width: f32,
    /// Visible intersection rectangle height in logical pixels.
    pub visible_height: f32,
    /// `true` for the initial visibility emission after subscription/mount.
    pub initial: bool,
}

/// Validates a [`LayoutEvent::Visibility`] event record at ingress.
pub(crate) fn validate_visibility_event(
    index: usize,
    ev: &NvEvent,
    slice: &[u8],
) -> Result<(), EventValidationError> {
    if ev.table != NV_TABLE_LAYOUT || ev.event != LayoutEvent::Visibility.event_id() {
        return Ok(());
    }
    if !slice.is_empty() || (ev.flags.0 & VISIBILITY_FORBIDDEN_EVENT_FLAGS) != 0 {
        return Err(EventValidationError::InvalidVisibility { index });
    }
    let flags = ev.payload[0];
    let ratio = ev.payload_f32(1);
    let vw = ev.payload_f32(2);
    let vh = ev.payload_f32(3);
    if (flags & !VISIBILITY_KNOWN_FLAGS) != 0
        || !ratio.is_finite()
        || !(0.0..=1.0).contains(&ratio)
        || !vw.is_finite()
        || vw < 0.0
        || !vh.is_finite()
        || vh < 0.0
        || ev.payload[4] != 0
        || ev.payload[5] != 0
    {
        return Err(EventValidationError::InvalidVisibility { index });
    }
    Ok(())
}

impl EventBatchBuf {
    /// Pushes a [`LayoutEvent::Visibility`] event with sanitized finite metrics.
    #[inline]
    pub fn push_visibility(&mut self, input: VisibilityEventInput) {
        let mut flags = 0u32;
        if input.visible {
            flags |= NV_VISIBILITY_FLAG_VISIBLE;
        }
        if input.initial {
            flags |= NV_VISIBILITY_FLAG_INITIAL;
        }
        let ratio = if input.ratio.is_finite() {
            input.ratio.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let vw = if input.visible_width.is_finite() {
            input.visible_width.max(0.0)
        } else {
            0.0
        };
        let vh = if input.visible_height.is_finite() {
            input.visible_height.max(0.0)
        } else {
            0.0
        };
        let ev = NvEvent::new(
            NV_TABLE_LAYOUT,
            input.surface,
            input.node,
            input.timestamp,
            LayoutEvent::Visibility.event_id(),
        )
        .with_payload([flags, ratio.to_bits(), vw.to_bits(), vh.to_bits(), 0, 0]);
        let _ = self.try_push_sealed(ev, &[]);
    }
}

/// Computes `(visible, ratio, visible_width, visible_height)` for a node rectangle
/// `[x, y, width, height]` against a clipped viewport rectangle `[cx, cy, cw, ch]` expanded by
/// `margin = [top, right, bottom, left]` and tested against `threshold` (`0.0..=1.0`).
///
/// Handles both regular boxes (adjacent boxes touching only an edge are NOT visible) and
/// zero-extent sentinels (`width == 0 || height == 0`, e.g. infinite-scroll markers) inside the
/// expanded clip rect per W3C `IntersectionObserver` semantics.
#[inline]
pub fn compute_viewport_intersection(
    node: [f32; 4],
    clip: [f32; 4],
    margin: [f32; 4],
    threshold: f32,
) -> (bool, f32, f32, f32) {
    let all_finite = node.iter().all(|v| v.is_finite())
        && clip.iter().all(|v| v.is_finite())
        && margin.iter().all(|v| v.is_finite());
    if !all_finite {
        return (false, 0.0, 0.0, 0.0);
    }
    let nw = node[2].max(0.0);
    let nh = node[3].max(0.0);
    let cw = clip[2].max(0.0);
    let ch = clip[3].max(0.0);

    let rx0 = clip[0] - margin[3];
    let ry0 = clip[1] - margin[0];
    let rx1 = clip[0] + cw + margin[1];
    let ry1 = clip[1] + ch + margin[2];
    if rx1 < rx0 || ry1 < ry0 {
        return (false, 0.0, 0.0, 0.0);
    }

    let nx0 = node[0];
    let ny0 = node[1];
    let nx1 = nx0 + nw;
    let ny1 = ny0 + nh;

    let ix0 = nx0.max(rx0);
    let iy0 = ny0.max(ry0);
    let ix1 = nx1.min(rx1);
    let iy1 = ny1.min(ry1);

    let thr = if threshold.is_finite() {
        threshold.clamp(0.0, 1.0)
    } else {
        0.0
    };

    let area = nw * nh;
    if area <= 0.0 {
        let intersects = ix1 >= ix0 && iy1 >= iy0;
        let vw = (ix1 - ix0).max(0.0);
        let vh = (iy1 - iy0).max(0.0);
        let vis = VisibilityOptions::classify_intersection(intersects, nw, nh, vw, vh, if intersects { 1.0 } else { 0.0 }, thr);
        return if vis { (true, 1.0, vw, vh) } else { (false, 0.0, 0.0, 0.0) };
    }

    let iw = (ix1 - ix0).max(0.0);
    let ih = (iy1 - iy0).max(0.0);
    let intersects = ix1 > ix0 && iy1 > iy0;
    let ratio = if intersects { ((iw * ih) / area).clamp(0.0, 1.0) } else { 0.0 };
    let visible = VisibilityOptions::classify_intersection(intersects, nw, nh, iw, ih, ratio, thr);
    if !intersects {
        return (false, 0.0, 0.0, 0.0);
    }
    (visible, ratio, iw, ih)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intersection_regular_threshold_margin_and_sentinel() {
        // Fully inside viewport.
        let (vis, ratio, w, h) = compute_viewport_intersection(
            [10.0, 20.0, 100.0, 50.0],
            [0.0, 0.0, 400.0, 600.0],
            [0.0; 4],
            0.5,
        );
        assert!(vis && (ratio - 1.0).abs() < 1e-5 && w == 100.0 && h == 50.0);

        // Flush below viewport edge (y == 600): NOT visible.
        let (vis, ratio, w, h) = compute_viewport_intersection(
            [10.0, 600.0, 100.0, 50.0],
            [0.0, 0.0, 400.0, 600.0],
            [0.0; 4],
            0.0,
        );
        assert!(!vis && ratio == 0.0 && w == 0.0 && h == 0.0);

        // Positive bottom root_margin expands viewport to y=700 -> becomes visible.
        let (vis, ratio, w, h) = compute_viewport_intersection(
            [10.0, 620.0, 100.0, 50.0],
            [0.0, 0.0, 400.0, 600.0],
            [0.0, 0.0, 100.0, 0.0],
            0.5,
        );
        assert!(vis && (ratio - 1.0).abs() < 1e-5 && w == 100.0 && h == 50.0);

        // Half-visible box fails threshold=0.75, passes threshold=0.5.
        let (v75, r75, _, _) = compute_viewport_intersection(
            [0.0, 550.0, 100.0, 100.0],
            [0.0, 0.0, 400.0, 600.0],
            [0.0; 4],
            0.75,
        );
        assert!(!v75 && (r75 - 0.5).abs() < 1e-5);
        let (v50, _, _, _) = compute_viewport_intersection(
            [0.0, 550.0, 100.0, 100.0],
            [0.0, 0.0, 400.0, 600.0],
            [0.0; 4],
            0.5,
        );
        assert!(v50);

        // Zero-height sentinel inside viewport is visible.
        let (sv, sr, _, _) = compute_viewport_intersection(
            [0.0, 300.0, 400.0, 0.0],
            [0.0, 0.0, 400.0, 600.0],
            [0.0; 4],
            0.0,
        );
        assert!(sv && sr == 1.0);
    }

    #[test]
    fn visibility_event_roundtrip_and_validation() {
        let mut buf = EventBatchBuf::new();
        buf.push_visibility(VisibilityEventInput {
            surface: SurfaceId::ROOT,
            node: NodeId::new(9, 1),
            timestamp: TimestampUs(100),
            visible: true,
            ratio: 0.75,
            visible_width: 150.0,
            visible_height: 80.0,
            initial: true,
        });
        let ev = buf.as_validated().get(0).expect("visibility event");
        assert_eq!(ev.layout_event(), Some(LayoutEvent::Visibility));
        let ch = ev.visibility_change().expect("visibility change");
        assert!(ch.visible && ch.initial);
        assert!((ch.ratio - 0.75).abs() < 1e-6);
        assert_eq!((ch.visible_width, ch.visible_height), (150.0, 80.0));

        // Reject out-of-range ratio on raw ingress.
        let bad = NvEvent::new(
            NV_TABLE_LAYOUT,
            SurfaceId::ROOT,
            NodeId::new(9, 1),
            TimestampUs::ZERO,
            LayoutEvent::Visibility.event_id(),
        )
        .with_payload([NV_VISIBILITY_FLAG_VISIBLE, 1.5f32.to_bits(), 0, 0, 0, 0]);
        assert!(matches!(
            buf.try_push_raw(bad, &[]),
            Err(EventValidationError::InvalidVisibility { .. })
        ));
    }
}
