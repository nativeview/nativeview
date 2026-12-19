//! Hardware display-cutout presets, classifiers, query accessors, and zero-alloc wire codec.

use crate::num::finite_non_neg_f32;
use crate::{
    NV_DISPLAY_CUTOUT_HEADER_BYTES, NV_DISPLAY_CUTOUT_MAX_BYTES, NV_DISPLAY_CUTOUT_MAX_RECTS,
    NV_DISPLAY_CUTOUT_RECT_BYTES,
};

use super::{
    DisplayCutout, DisplayCutoutEdge, DisplayCutoutFlags, DisplayCutoutKind, NvDisplayCutoutRect,
};

impl DisplayCutout {
    /// Standard iPhone Dynamic Island geometry centered inside `viewport_width` logical points.
    #[must_use]
    pub const fn dynamic_island(viewport_width: f32) -> Self {
        let vw = finite_non_neg_f32(viewport_width);
        let pill_w = 126.0f32;
        let pill_h = 37.0f32;
        let pill_y = 11.0f32;
        let pill_x = if vw > pill_w { (vw - pill_w) * 0.5 } else { 0.0 };
        let rect = NvDisplayCutoutRect::new(
            pill_x,
            pill_y,
            pill_w,
            pill_h,
            pill_h * 0.5,
            DisplayCutoutKind::DynamicIsland,
            DisplayCutoutEdge::Top,
        );
        Self::new(
            59.0,
            0.0,
            0.0,
            0.0,
            DisplayCutoutKind::DynamicIsland,
            DisplayCutoutFlags::NONE,
            &[rect],
        )
    }

    /// Standard iPhone camera notch geometry centered inside `viewport_width` logical points.
    #[must_use]
    pub const fn iphone_notch(viewport_width: f32) -> Self {
        let vw = finite_non_neg_f32(viewport_width);
        let notch_w = 162.0f32;
        let notch_h = 34.0f32;
        let notch_x = if vw > notch_w { (vw - notch_w) * 0.5 } else { 0.0 };
        let rect = NvDisplayCutoutRect::new(
            notch_x,
            0.0,
            notch_w,
            notch_h,
            18.0,
            DisplayCutoutKind::Notch,
            DisplayCutoutEdge::Top,
        );
        Self::new(
            47.0,
            0.0,
            0.0,
            0.0,
            DisplayCutoutKind::Notch,
            DisplayCutoutFlags::NONE,
            &[rect],
        )
    }

    /// Standard MacBook Pro 14"/16" top camera notch geometry centered inside `viewport_width`.
    #[must_use]
    pub const fn macbook_notch(viewport_width: f32) -> Self {
        let vw = finite_non_neg_f32(viewport_width);
        let notch_w = 196.0f32;
        let notch_h = 37.0f32;
        let notch_x = if vw > notch_w { (vw - notch_w) * 0.5 } else { 0.0 };
        let rect = NvDisplayCutoutRect::new(
            notch_x,
            0.0,
            notch_w,
            notch_h,
            10.0,
            DisplayCutoutKind::Notch,
            DisplayCutoutEdge::Top,
        );
        Self::new(
            notch_h,
            0.0,
            0.0,
            0.0,
            DisplayCutoutKind::Notch,
            DisplayCutoutFlags::NONE,
            &[rect],
        )
    }

    /// Standard Android centered top camera punch-hole (e.g. Pixel / Galaxy) inside `viewport_width`.
    #[must_use]
    pub const fn android_punch_hole(viewport_width: f32) -> Self {
        let vw = finite_non_neg_f32(viewport_width);
        let diameter = 28.0f32;
        let y = 10.0f32;
        let x = if vw > diameter { (vw - diameter) * 0.5 } else { 0.0 };
        let rect = NvDisplayCutoutRect::new(
            x,
            y,
            diameter,
            diameter,
            diameter * 0.5,
            DisplayCutoutKind::PunchHole,
            DisplayCutoutEdge::Top,
        );
        Self::new(
            y + diameter + 4.0,
            0.0,
            0.0,
            0.0,
            DisplayCutoutKind::PunchHole,
            DisplayCutoutFlags::NONE,
            &[rect],
        )
    }

    /// Marks this cutout snapshot as simulated (for desktop/web preview switchers).
    #[inline]
    #[must_use]
    pub const fn as_simulated(mut self) -> Self {
        self.flags = self.flags.union(DisplayCutoutFlags::SIMULATED);
        self
    }

    /// Infers iPhone Dynamic Island or Notch geometry from window dimensions and safe-area insets
    /// (shared across iOS fallback, Web `env(safe-area-inset-*)`, and Flutter iOS).
    #[must_use]
    pub const fn from_ios_safe_area(
        viewport_width: f32,
        viewport_height: f32,
        top: f32,
        right: f32,
        bottom: f32,
        left: f32,
    ) -> Self {
        let vw = finite_non_neg_f32(viewport_width);
        let vh = finite_non_neg_f32(viewport_height);
        let t = finite_non_neg_f32(top);
        let r = finite_non_neg_f32(right);
        let b = finite_non_neg_f32(bottom);
        let l = finite_non_neg_f32(left);

        if vw <= 0.0 || vh <= 0.0 {
            return Self::NONE;
        }
        // Portrait top cutout (Dynamic Island >= 54pt; Notch 40..54pt).
        if t >= 54.0 {
            let pill_w = 126.0f32;
            let pill_h = 37.0f32;
            let pill_y = if t >= 61.0 { 14.0 } else { 11.0 };
            let pill_x = if vw > pill_w { (vw - pill_w) * 0.5 } else { 0.0 };
            let rect = NvDisplayCutoutRect::new(
                pill_x,
                pill_y,
                pill_w,
                pill_h,
                pill_h * 0.5,
                DisplayCutoutKind::DynamicIsland,
                DisplayCutoutEdge::Top,
            );
            return Self::new(
                t,
                0.0,
                0.0,
                0.0,
                DisplayCutoutKind::DynamicIsland,
                DisplayCutoutFlags::NONE,
                &[rect],
            );
        }
        if t >= 40.0 && vw <= 460.0 {
            let notch_w = if t <= 44.5 && vw <= 415.0 { 209.0 } else { 162.0 };
            let notch_h = if t <= 44.5 { 30.0 } else { 34.0 };
            let notch_x = if vw > notch_w { (vw - notch_w) * 0.5 } else { 0.0 };
            let rect = NvDisplayCutoutRect::new(
                notch_x,
                0.0,
                notch_w,
                notch_h,
                18.0,
                DisplayCutoutKind::Notch,
                DisplayCutoutEdge::Top,
            );
            return Self::new(
                t,
                0.0,
                0.0,
                0.0,
                DisplayCutoutKind::Notch,
                DisplayCutoutFlags::NONE,
                &[rect],
            );
        }
        // Landscape Dynamic Island or Notch on left or right edge.
        if (l >= 40.0 || r >= 40.0) && vh <= 460.0 {
            let on_left = l >= r;
            let inset = if on_left { l } else { r };
            let is_island = inset >= 54.0;
            let kind = if is_island {
                DisplayCutoutKind::DynamicIsland
            } else {
                DisplayCutoutKind::Notch
            };
            let edge = if on_left {
                DisplayCutoutEdge::Left
            } else {
                DisplayCutoutEdge::Right
            };
            let thickness = if is_island { 37.0 } else { 34.0 };
            let span = if is_island { 126.0 } else { 162.0 };
            let offset_from_edge = if is_island {
                if inset >= 61.0 { 14.0 } else { 11.0 }
            } else {
                0.0
            };
            let x = if on_left {
                offset_from_edge
            } else if vw > thickness + offset_from_edge {
                vw - thickness - offset_from_edge
            } else {
                0.0
            };
            let y = if vh > span { (vh - span) * 0.5 } else { 0.0 };
            let radius = if is_island { thickness * 0.5 } else { 18.0 };
            let rect = NvDisplayCutoutRect::new(x, y, thickness, span, radius, kind, edge);
            return Self::new(
                0.0,
                if on_left { 0.0 } else { r },
                if b > 0.0 && l == 0.0 && r == 0.0 { b } else { 0.0 },
                if on_left { l } else { 0.0 },
                kind,
                DisplayCutoutFlags::NONE,
                &[rect],
            );
        }
        Self::NONE
    }

    /// Classifies an arbitrary hardware cutout rect inside `(viewport_w, viewport_h)` into
    /// `(DisplayCutoutKind, DisplayCutoutEdge, corner_radius)`.
    #[must_use]
    pub const fn classify_rect(
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        viewport_w: f32,
        viewport_h: f32,
    ) -> (DisplayCutoutKind, DisplayCutoutEdge, f32) {
        let w = finite_non_neg_f32(width);
        let h = finite_non_neg_f32(height);
        if w <= 0.0 || h <= 0.0 {
            return (DisplayCutoutKind::None, DisplayCutoutEdge::None, 0.0);
        }
        let x = finite_non_neg_f32(x);
        let y = finite_non_neg_f32(y);
        let vw = finite_non_neg_f32(viewport_w);
        let vh = finite_non_neg_f32(viewport_h);

        let dist_top = y;
        let dist_left = x;
        let dist_right = if vw > x + w { vw - (x + w) } else { 0.0 };
        let dist_bottom = if vh > y + h { vh - (y + h) } else { 0.0 };

        let edge = if dist_top <= dist_left && dist_top <= dist_right && dist_top <= dist_bottom {
            DisplayCutoutEdge::Top
        } else if dist_left <= dist_right && dist_left <= dist_bottom {
            DisplayCutoutEdge::Left
        } else if dist_right <= dist_bottom {
            DisplayCutoutEdge::Right
        } else {
            DisplayCutoutEdge::Bottom
        };

        let (major, minor, edge_gap) = match edge {
            DisplayCutoutEdge::Top => (w, h, dist_top),
            DisplayCutoutEdge::Bottom => (w, h, dist_bottom),
            DisplayCutoutEdge::Left => (h, w, dist_left),
            DisplayCutoutEdge::Right => (h, w, dist_right),
            DisplayCutoutEdge::None => (w, h, 0.0),
        };
        let aspect = if minor > 0.0 { major / minor } else { 1.0 };

        if major <= 56.0 && minor <= 56.0 && aspect <= 1.65 {
            return (DisplayCutoutKind::PunchHole, edge, minor * 0.5);
        }
        if edge_gap >= 4.0 && aspect >= 1.65 && major <= 180.0 {
            return (DisplayCutoutKind::DynamicIsland, edge, minor * 0.5);
        }
        let r = if minor * 0.4 < 16.0 { minor * 0.4 } else { 16.0 };
        (DisplayCutoutKind::Notch, edge, r)
    }

    /// Slice of valid cutout bounding rectangles (`0..=4`).
    #[inline]
    pub fn rects(&self) -> &[NvDisplayCutoutRect] {
        let len = (self.rect_count as usize).min(NV_DISPLAY_CUTOUT_MAX_RECTS as usize);
        &self.rects[..len]
    }

    /// Number of valid cutout bounding rectangles (`0..=4`).
    #[inline]
    pub const fn rect_count(&self) -> usize {
        let c = self.rect_count as usize;
        if c > NV_DISPLAY_CUTOUT_MAX_RECTS as usize {
            NV_DISPLAY_CUTOUT_MAX_RECTS as usize
        } else {
            c
        }
    }

    /// Returns `true` when any hardware cutout or waterfall inset is present.
    #[inline]
    pub const fn has_cutout(&self) -> bool {
        !matches!(self.kind, DisplayCutoutKind::None)
            || self.rect_count > 0
            || self.flags.contains(DisplayCutoutFlags::WATERFALL)
    }

    /// Returns `true` when this snapshot represents a simulated preview cutout.
    #[inline]
    pub const fn is_simulated(&self) -> bool {
        self.flags.contains(DisplayCutoutFlags::SIMULATED)
    }

    /// Returns the first cutout bounding rect located on [`DisplayCutoutEdge::Top`], if any.
    #[inline]
    pub fn primary_top_rect(&self) -> Option<NvDisplayCutoutRect> {
        self.rects()
            .iter()
            .copied()
            .find(|r| r.cutout_edge() == DisplayCutoutEdge::Top && r.is_non_empty())
    }

    /// Returns `true` when a top Dynamic Island pill is active.
    #[inline]
    pub fn is_top_dynamic_island(&self) -> bool {
        self.primary_top_rect()
            .is_some_and(|r| r.cutout_kind() == DisplayCutoutKind::DynamicIsland)
    }

    /// Returns `true` when a top camera notch is active.
    #[inline]
    pub fn is_top_notch(&self) -> bool {
        self.primary_top_rect()
            .is_some_and(|r| r.cutout_kind() == DisplayCutoutKind::Notch)
    }

    /// Returns a sanitized copy clamping all non-finite/negative values to `0.0`.
    #[must_use]
    pub const fn sanitized(self) -> Self {
        let len = self.rect_count();
        let mut rects = [NvDisplayCutoutRect::ZERO; NV_DISPLAY_CUTOUT_MAX_RECTS as usize];
        let mut i = 0;
        let mut out_len = 0;
        while i < len {
            let r = self.rects[i].sanitized();
            if r.is_non_empty() {
                rects[out_len] = r;
                out_len += 1;
            }
            i += 1;
        }
        Self {
            safe_top: finite_non_neg_f32(self.safe_top),
            safe_right: finite_non_neg_f32(self.safe_right),
            safe_bottom: finite_non_neg_f32(self.safe_bottom),
            safe_left: finite_non_neg_f32(self.safe_left),
            kind: self.kind,
            flags: DisplayCutoutFlags::from_bits_truncate(self.flags.bits()),
            rect_count: out_len as u8,
            rects,
        }
    }

    /// Encodes this snapshot into a stack buffer (`20 + rect_count * 24` bytes, zero heap allocs).
    #[must_use]
    pub const fn to_le_bytes(self) -> ([u8; NV_DISPLAY_CUTOUT_MAX_BYTES as usize], usize) {
        let s = self.sanitized();
        let mut out = [0u8; NV_DISPLAY_CUTOUT_MAX_BYTES as usize];
        write_f32_le(&mut out, 0, s.safe_top);
        write_f32_le(&mut out, 4, s.safe_right);
        write_f32_le(&mut out, 8, s.safe_bottom);
        write_f32_le(&mut out, 12, s.safe_left);
        out[16] = s.kind as u8;
        out[17] = s.rect_count;
        let [fl0, fl1] = s.flags.bits().to_le_bytes();
        out[18] = fl0;
        out[19] = fl1;

        let count = s.rect_count();
        let mut i = 0;
        while i < count {
            let base = NV_DISPLAY_CUTOUT_HEADER_BYTES as usize
                + i * NV_DISPLAY_CUTOUT_RECT_BYTES as usize;
            let r = s.rects[i];
            write_f32_le(&mut out, base, r.x);
            write_f32_le(&mut out, base + 4, r.y);
            write_f32_le(&mut out, base + 8, r.width);
            write_f32_le(&mut out, base + 12, r.height);
            write_f32_le(&mut out, base + 16, r.corner_radius);
            out[base + 20] = r.kind;
            out[base + 21] = r.edge;
            out[base + 22] = 0;
            out[base + 23] = 0;
            i += 1;
        }
        let len = NV_DISPLAY_CUTOUT_HEADER_BYTES as usize
            + count * NV_DISPLAY_CUTOUT_RECT_BYTES as usize;
        (out, len)
    }

    /// Validates and decodes an `NV_EVENT_WINDOW_DISPLAY_CUTOUT` wire payload with zero allocations.
    #[must_use]
    pub fn decode_le(payload: &[u8]) -> Option<Self> {
        let header_len = NV_DISPLAY_CUTOUT_HEADER_BYTES as usize;
        if payload.len() < header_len {
            return None;
        }
        let rect_count = payload[17] as usize;
        if rect_count > NV_DISPLAY_CUTOUT_MAX_RECTS as usize {
            return None;
        }
        let expected_len = header_len + rect_count * NV_DISPLAY_CUTOUT_RECT_BYTES as usize;
        if payload.len() != expected_len {
            return None;
        }
        let safe_top = read_f32_le(payload, 0);
        let safe_right = read_f32_le(payload, 4);
        let safe_bottom = read_f32_le(payload, 8);
        let safe_left = read_f32_le(payload, 12);
        let kind = DisplayCutoutKind::from_u8(payload[16]);
        let flags = DisplayCutoutFlags::from_bits_truncate(u16::from_le_bytes([
            payload[18],
            payload[19],
        ]));
        let mut rects = [NvDisplayCutoutRect::ZERO; NV_DISPLAY_CUTOUT_MAX_RECTS as usize];
        let mut out_count = 0usize;
        for i in 0..rect_count {
            let base = header_len + i * NV_DISPLAY_CUTOUT_RECT_BYTES as usize;
            let r = NvDisplayCutoutRect::new(
                read_f32_le(payload, base),
                read_f32_le(payload, base + 4),
                read_f32_le(payload, base + 8),
                read_f32_le(payload, base + 12),
                read_f32_le(payload, base + 16),
                DisplayCutoutKind::from_u8(payload[base + 20]),
                DisplayCutoutEdge::from_u8(payload[base + 21]),
            );
            if r.is_non_empty() {
                rects[out_count] = r;
                out_count += 1;
            }
        }
        let resolved_kind = if matches!(kind, DisplayCutoutKind::None) && out_count > 0 {
            rects[0].cutout_kind()
        } else {
            kind
        };
        Some(Self {
            safe_top: finite_non_neg_f32(safe_top),
            safe_right: finite_non_neg_f32(safe_right),
            safe_bottom: finite_non_neg_f32(safe_bottom),
            safe_left: finite_non_neg_f32(safe_left),
            kind: resolved_kind,
            flags,
            rect_count: out_count as u8,
            rects,
        })
    }

    /// Checks whether `payload` has a structurally valid `NV_EVENT_WINDOW_DISPLAY_CUTOUT` framing.
    #[inline]
    pub const fn is_valid_payload_len(payload: &[u8]) -> bool {
        let header_len = NV_DISPLAY_CUTOUT_HEADER_BYTES as usize;
        if payload.len() < header_len {
            return false;
        }
        let rect_count = payload[17] as usize;
        if rect_count > NV_DISPLAY_CUTOUT_MAX_RECTS as usize {
            return false;
        }
        payload.len() == header_len + rect_count * NV_DISPLAY_CUTOUT_RECT_BYTES as usize
    }
}

#[inline]
const fn write_f32_le(dst: &mut [u8], offset: usize, v: f32) {
    let b = v.to_le_bytes();
    dst[offset] = b[0];
    dst[offset + 1] = b[1];
    dst[offset + 2] = b[2];
    dst[offset + 3] = b[3];
}

#[inline]
fn read_f32_le(src: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes([
        src[offset],
        src[offset + 1],
        src[offset + 2],
        src[offset + 3],
    ])
}
