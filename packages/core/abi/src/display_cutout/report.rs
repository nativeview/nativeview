//! [`NvDisplayCutoutReport`]: what a host knows about hardware cutouts, and the one place that
//! turns it into the [`DisplayCutout`] apps see.
//!
//! Hosts only copy OS values into the record. Which shape an iPhone has, what kind of cutout an
//! Android rectangle is, and which part of it covers a surface smaller than its window is decided
//! by [`DisplayCutout::from_report`], which the runtime runs on every report.

use nativeview_abi_macros::{NvAbi, ReprEnum};
use nativeview_codec::{ByteReader, NvDecode};

use crate::num::finite_non_neg_f32;
use crate::{NV_DISPLAY_CUTOUT_MAX_RECTS, NV_DISPLAY_CUTOUT_REPORT_BYTES};

use super::{
    DisplayCutout, DisplayCutoutEdge, DisplayCutoutFlags, DisplayCutoutKind, NvDisplayCutoutRect,
};

/// Smallest overlap (points) of a cutout with a surface that counts.
const MIN_OVERLAP: f32 = 0.5;

/// Where the cutout shape of an [`NvDisplayCutoutReport`] comes from.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NvAbi, ReprEnum)]
#[nativeview_abi(name = "NvDisplayCutoutSource", c_prefix = "NV_DISPLAY_CUTOUT_SOURCE_")]
#[repr_enum(fallback = Rects)]
pub enum DisplayCutoutSource {
    /// The OS reports the rectangles (Android, Flutter `displayFeatures`); no rectangle means no cutout.
    #[default]
    Rects = 0,
    /// An iPhone, whose OS reports only safe-area insets: the shape follows from them.
    Iphone = 1,
    /// A Mac: `rects[0]` is the camera housing between the two menu bar halves.
    Macbook = 2,
}

/// Payload of `NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT`, little-endian, without padding.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, nativeview_codec::NvCodec, NvAbi)]
#[nativeview_abi(size = 144)]
pub struct NvDisplayCutoutReport {
    /// Safe-area inset of the window's top edge.
    #[nativeview_abi(offset = 0)]
    pub safe_top: f32,
    /// Safe-area inset of the window's right edge.
    #[nativeview_abi(offset = 4)]
    pub safe_right: f32,
    /// Safe-area inset of the window's bottom edge.
    #[nativeview_abi(offset = 8)]
    pub safe_bottom: f32,
    /// Safe-area inset of the window's left edge.
    #[nativeview_abi(offset = 12)]
    pub safe_left: f32,
    /// Width of the window (on a Mac: of the screen) all coordinates are relative to.
    #[nativeview_abi(offset = 16)]
    pub window_width: f32,
    /// Height of that window.
    #[nativeview_abi(offset = 20)]
    pub window_height: f32,
    /// Left edge of the surface in the window (negative when it starts outside).
    #[nativeview_abi(offset = 24)]
    pub surface_x: f32,
    /// Top edge of the surface in the window.
    #[nativeview_abi(offset = 28)]
    pub surface_y: f32,
    /// Width of the surface.
    #[nativeview_abi(offset = 32)]
    pub surface_width: f32,
    /// Height of the surface.
    #[nativeview_abi(offset = 36)]
    pub surface_height: f32,
    /// `NV_DISPLAY_CUTOUT_FLAG_*`.
    #[nativeview_abi(offset = 40)]
    pub flags: u16,
    /// `NV_DISPLAY_CUTOUT_SOURCE_*`.
    #[nativeview_abi(offset = 42)]
    pub source: u8,
    /// Side the device's top points to in landscape (`NV_DISPLAY_CUTOUT_EDGE_LEFT` / `_RIGHT`),
    /// or `NV_DISPLAY_CUTOUT_EDGE_NONE` when the OS does not say.
    #[nativeview_abi(offset = 43)]
    pub landscape_edge: u8,
    /// Used entries of `rects`.
    #[nativeview_abi(offset = 44)]
    pub rect_count: u32,
    /// Cutout rectangles in window coordinates; `kind`, `edge` and `corner_radius` may stay zero.
    #[nativeview_abi(offset = 48, c_type = "[NvDisplayCutoutRect; 4]")]
    pub rects: [NvDisplayCutoutRect; NV_DISPLAY_CUTOUT_MAX_RECTS as usize],
}

const _: () = assert!(
    core::mem::size_of::<NvDisplayCutoutReport>() == NV_DISPLAY_CUTOUT_REPORT_BYTES as usize
);

impl NvDisplayCutoutReport {
    /// Reads an `NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT` payload (`None`: wrong length).
    pub fn decode_le(payload: &[u8]) -> Option<Self> {
        if payload.len() != NV_DISPLAY_CUTOUT_REPORT_BYTES as usize {
            return None;
        }
        <Self as NvDecode>::decode(&mut ByteReader::new(payload)).ok()
    }

    fn landscape_edge(&self) -> DisplayCutoutEdge {
        DisplayCutoutEdge::from_u8(self.landscape_edge)
    }
}

impl DisplayCutout {
    /// The cutout geometry of a surface, in its own coordinates.
    #[must_use]
    pub fn from_report(report: &NvDisplayCutoutReport) -> Self {
        let r = report;
        let flags = DisplayCutoutFlags::from_bits_truncate(r.flags);
        let in_window = match DisplayCutoutSource::from_u8(r.source) {
            DisplayCutoutSource::Iphone => {
                let mut cutout = Self::from_iphone_safe_area(
                    r.window_width,
                    r.window_height,
                    r.safe_top,
                    r.safe_right,
                    r.safe_left,
                    r.landscape_edge(),
                );
                cutout.flags = cutout.flags.union(flags);
                cutout
            }
            source => {
                let mut rects = r.rects;
                let count = (r.rect_count as usize).min(rects.len());
                let mut safe_top = r.safe_top;
                for rect in &mut rects[..count] {
                    if source == DisplayCutoutSource::Macbook {
                        // The housing is as deep as the safe area; a screen that reports none
                        // still has the menu bar halves beside it.
                        if finite_non_neg_f32(safe_top) > 0.0 {
                            rect.height = safe_top;
                        } else {
                            safe_top = rect.height;
                        }
                        rect.kind = DisplayCutoutKind::Notch as u8;
                        rect.edge = DisplayCutoutEdge::Top as u8;
                        rect.corner_radius = (rect.height * 0.4).min(super::presets::MACBOOK_NOTCH_RADIUS);
                    } else if rect.kind == DisplayCutoutKind::None as u8 {
                        let (kind, edge, radius) = Self::classify_rect(
                            rect.x, rect.y, rect.width, rect.height, r.window_width, r.window_height,
                        );
                        (rect.kind, rect.edge, rect.corner_radius) = (kind as u8, edge as u8, radius);
                    }
                }
                let mut cutout = Self::new(
                    safe_top, r.safe_right, r.safe_bottom, r.safe_left,
                    DisplayCutoutKind::None, flags, &rects[..count],
                );
                if cutout.kind == DisplayCutoutKind::None && flags.contains(DisplayCutoutFlags::WATERFALL) {
                    cutout.kind = DisplayCutoutKind::Waterfall;
                }
                cutout
            }
        };
        in_window.seen_by_surface(r)
    }

    /// Moves window coordinates into the surface of `r` and drops what lies outside it.
    ///
    /// An inset is measured from the surface's own edge, like the rectangles: it shrinks by the
    /// distance to the window's edge when the surface ends inside the window (never below zero),
    /// and grows by the overhang when the surface reaches past it, since that part is out of sight
    /// too. A window whose size is unknown (zero, negative, not finite) counts as ending where the
    /// surface ends.
    fn seen_by_surface(self, r: &NvDisplayCutoutReport) -> Self {
        let (w, h) = (finite_non_neg_f32(r.surface_width), finite_non_neg_f32(r.surface_height));
        let (x, y) = (r.surface_x, r.surface_y);
        if w <= 0.0 || h <= 0.0 || !x.is_finite() || !y.is_finite() {
            return Self::NONE;
        }
        let mut rects = [NvDisplayCutoutRect::ZERO; NV_DISPLAY_CUTOUT_MAX_RECTS as usize];
        let mut count = 0;
        for rect in self.rects() {
            let (left, top) = ((rect.x - x).max(0.0), (rect.y - y).max(0.0));
            let (right, bottom) = ((rect.right() - x).min(w), (rect.bottom() - y).min(h));
            if right - left > MIN_OVERLAP && bottom - top > MIN_OVERLAP {
                rects[count] =
                    NvDisplayCutoutRect { x: left, y: top, width: right - left, height: bottom - top, ..*rect };
                count += 1;
            }
        }
        if count == 0 && !self.flags.contains(DisplayCutoutFlags::WATERFALL) {
            return Self::NONE;
        }
        let gap_after = |window: f32, end: f32| {
            if finite_non_neg_f32(window) > 0.0 { window - end } else { 0.0 }
        };
        let inset = |window_inset: f32, gap: f32| if window_inset > 0.0 { window_inset - gap } else { 0.0 };
        let kind = if count > 0 { rects[0].cutout_kind() } else { self.kind };
        Self::new(
            inset(self.safe_top, y),
            inset(self.safe_right, gap_after(r.window_width, x + w)),
            inset(self.safe_bottom, gap_after(r.window_height, y + h)),
            inset(self.safe_left, x),
            kind,
            self.flags,
            &rects[..count],
        )
    }
}
