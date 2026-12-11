//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-blur` (`nv.blur_surface`).
//!
//! Runs in [`PluginPaintPhase::BeforeBackground`], sampling the underlying cell backgrounds via
//! [`TuiPainter::bg_rgba_at`], applying a zero-allocation separable 2D spatial blur plus
//! desaturation and Light/Dark frosted-glass tinting, and writing back the blurred backdrop before
//! the node's own background, borders, and foreground children paint sharp on top.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    apply_opacity, blend_over, rgba_to_color, CellRect, ScratchLease, TuiBackend, TuiPainter,
    TuiTableRegistry, TuiTableSystem,
};
use nativeview_blur::{sanitize_blur_intensity, BlurMaterial, BlurSurface};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Visual};

const DARK_FROST_BASE: ColorRgba = ColorRgba::rgb(18, 22, 30);
const LIGHT_FROST_BASE: ColorRgba = ColorRgba::rgb(244, 247, 252);

#[derive(Default)]
struct BlurScratch {
    src: Vec<ColorRgba>,
    horiz: Vec<ColorRgba>,
}

/// [`TuiTableSystem`] approximating [`BlurSurface`] (`nv.blur_surface`) backdrop blur on terminal
/// cell grids with zero steady-state heap allocations.
#[derive(Clone, Default)]
pub struct BlurTuiSystem {
    scratch: Arc<Mutex<BlurScratch>>,
}

impl BlurTuiSystem {
    /// Creates a new [`BlurTuiSystem`] with reusable separable-blur scratch storage.
    #[must_use]
    pub fn new() -> Self {
        Self {
            scratch: Arc::new(Mutex::new(BlurScratch::default())),
        }
    }
}

#[inline]
fn material_profile(material: BlurMaterial) -> (f32, f32) {
    // Returns (desaturation_weight, frost_veil_alpha) at intensity = 1.0.
    match material {
        BlurMaterial::UltraThin => (0.18, 0.22),
        BlurMaterial::Thin => (0.28, 0.34),
        BlurMaterial::Regular => (0.38, 0.48),
        BlurMaterial::Thick => (0.50, 0.64),
        BlurMaterial::Chrome => (0.44, 0.56),
        BlurMaterial::SystemMaterial => (0.40, 0.50),
    }
}

#[inline]
fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    let af = f32::from(a);
    let bf = f32::from(b);
    (af + (bf - af) * t).round().clamp(0.0, 255.0) as u8
}

#[inline]
fn desaturate(c: ColorRgba, amount: f32) -> ColorRgba {
    let luma = (0.2126 * f32::from(c.r) + 0.7152 * f32::from(c.g) + 0.0722 * f32::from(c.b))
        .round()
        .clamp(0.0, 255.0) as u8;
    ColorRgba::rgba(
        lerp_u8(c.r, luma, amount),
        lerp_u8(c.g, luma, amount),
        lerp_u8(c.b, luma, amount),
        255,
    )
}

#[inline]
fn avg_span_h(src: &[ColorRgba], row_off: usize, x: usize, w: usize, radius: usize) -> ColorRgba {
    let x0 = x.saturating_sub(radius);
    let x1 = (x + radius + 1).min(w);
    let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
    for c in &src[row_off + x0..row_off + x1] {
        r += u32::from(c.r);
        g += u32::from(c.g);
        b += u32::from(c.b);
    }
    let count = (x1 - x0).max(1) as u32;
    let half = count / 2;
    ColorRgba::rgba(
        ((r + half) / count) as u8,
        ((g + half) / count) as u8,
        ((b + half) / count) as u8,
        255,
    )
}

#[inline]
fn avg_span_v(horiz: &[ColorRgba], x: usize, y: usize, w: usize, h: usize, radius: usize) -> ColorRgba {
    let y0 = y.saturating_sub(radius);
    let y1 = (y + radius + 1).min(h);
    let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
    for yy in y0..y1 {
        let c = horiz[yy * w + x];
        r += u32::from(c.r);
        g += u32::from(c.g);
        b += u32::from(c.b);
    }
    let count = (y1 - y0).max(1) as u32;
    let half = count / 2;
    ColorRgba::rgba(
        ((r + half) / count) as u8,
        ((g + half) / count) as u8,
        ((b + half) / count) as u8,
        255,
    )
}

impl CompositorTableSystem for BlurTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        BlurSurface::slot()
    }

    #[inline]
    fn paint_phase(&self) -> PluginPaintPhase {
        PluginPaintPhase::BeforeBackground
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Visual::slot().bit() | Layout::slot().bit())
    }
}

impl TuiTableSystem for BlurTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some(row) = store.try_row::<BlurSurface>(node) else {
            return false;
        };
        let (w, h) = (painter.width(), painter.height());
        if w == 0 || h == 0 || painter.opacity() <= 0.001 {
            return false;
        }

        let intensity = sanitize_blur_intensity(row.intensity());
        let sigma = row.material().blur_radius_px(intensity);
        let tint = row.tint().map(rgba_to_color).filter(|c| c.a > 0);

        if sigma <= 0.0 {
            if let Some(t) = tint {
                painter.fill_all(t);
                return true;
            }
            return false;
        }

        let clip = painter.clip();
        if clip.is_empty() {
            return false;
        }
        let (ox, oy) = painter.origin();
        let gx0 = ox.max(i32::from(clip.x));
        let gy0 = oy.max(i32::from(clip.y));
        let gx1 = ox.saturating_add(i32::from(w)).min(i32::from(clip.right()));
        let gy1 = oy.saturating_add(i32::from(h)).min(i32::from(clip.bottom()));
        if gx1 <= gx0 || gy1 <= gy0 {
            return false;
        }
        let lx0 = (gx0 - ox) as u16;
        let ly0 = (gy0 - oy) as u16;
        let vw = (gx1 - gx0) as u16;
        let vh = (gy1 - gy0) as u16;

        let uw = usize::from(vw);
        let uh = usize::from(vh);
        let total = uw.saturating_mul(uh);
        // Map CSS blur radius px (0..=24px) to terminal cell blur radius (1..=3 cells).
        let cell_radius = ((sigma / 8.0).round() as usize).clamp(1, 3);
        let (desat_base, frost_base) = material_profile(row.material());
        let desat_amt = (desat_base * intensity).clamp(0.0, 0.75);
        let frost_alpha = (frost_base * intensity).clamp(0.0, 0.80);
        let frost_veil = apply_opacity(
            if painter.is_dark_color_scheme() {
                DARK_FROST_BASE
            } else {
                LIGHT_FROST_BASE
            },
            frost_alpha,
        );

        let mut scratch = ScratchLease::take(&self.scratch);
        let BlurScratch { src, horiz } = &mut *scratch;
        src.clear();
        src.reserve(total.saturating_sub(src.capacity()));
        for dy in 0..vh {
            for dx in 0..vw {
                src.push(painter.bg_rgba_at(lx0 + dx, ly0 + dy));
            }
        }

        horiz.clear();
        horiz.reserve(total.saturating_sub(horiz.capacity()));
        for y in 0..uh {
            let row_off = y * uw;
            for x in 0..uw {
                horiz.push(avg_span_h(src, row_off, x, uw, cell_radius));
            }
        }

        for y in 0..uh {
            for x in 0..uw {
                let blurred = avg_span_v(horiz, x, y, uw, uh, cell_radius);
                let muted = desaturate(blurred, desat_amt);
                let mut frosted = blend_over(frost_veil, muted);
                if let Some(t) = tint {
                    frosted = blend_over(t, frosted);
                }
                // Force opaque alpha so `fill_rect` writes the composed frosted backdrop while
                // still respecting `painter.opacity()`.
                let final_bg = ColorRgba::rgba(frosted.r, frosted.g, frosted.b, 255);
                painter.fill_rect(CellRect::new(lx0 + x as u16, ly0 + y as u16, 1, 1), final_bg);
            }
        }
        true
    }
}

/// Registers [`BlurTuiSystem`] into `registry`.
pub fn register_into(registry: &mut TuiTableRegistry) {
    registry.register(BlurTuiSystem::new());
}

/// Registers [`BlurTuiSystem`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    backend.register_table_system(BlurTuiSystem::new());
}
