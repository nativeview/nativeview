//! Skia leaf of `nativeview-media-picker`: renders the `nv.media_picker` table through
//! [`SkiaTableSystem`].
//!
//! On CPU/GPU Skia desktop targets where no out-of-process OS photo grid exists, paints a crisp
//! rounded dropzone / embedded-picker surface (or invokes an optional app-provided painter for
//! simulated photo grids in showcases).
//!
//! ## Registration
//!
//! ```rust
//! let mut skia = nativeview_backend_skia::SkiaBackend::new();
//! nativeview_media_picker_skia::register(skia.table_registry_mut());
//! ```

use std::sync::Arc;

use nativeview_backend_skia::{
    CompositorTableSystem, PluginCanvas, SkiaTableRegistry, SkiaTableSystem,
};
use nativeview_media_picker::MediaPicker;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use skia_safe::{Color, Paint, PaintStyle, PathEffect, RRect, Rect};

/// Optional custom painter callback for rendering simulated/embedded picker content in Skia.
pub type MediaPickerSkiaPainter = Arc<dyn Fn(u32, f32, bool, &PluginCanvas<'_>) -> bool + Send + Sync>;

/// [`SkiaTableSystem`] of the [`MediaPicker`] table (`nv.media_picker`).
#[derive(Default, Clone)]
pub struct MediaPickerSkiaSystem {
    painter: Option<MediaPickerSkiaPainter>,
}

impl MediaPickerSkiaSystem {
    /// Creates the default [`MediaPickerSkiaSystem`] painting a clean rounded dropzone surface.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Attaches a custom painter callback for rendering live/simulated media grids inside Skia.
    #[must_use]
    pub fn with_painter(
        mut self,
        painter: impl Fn(u32, f32, bool, &PluginCanvas<'_>) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.painter = Some(Arc::new(painter));
        self
    }
}

impl CompositorTableSystem for MediaPickerSkiaSystem {
    fn slot(&self) -> TableSlot {
        MediaPicker::slot()
    }
}

impl SkiaTableSystem for MediaPickerSkiaSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let Some(row) = store.try_row::<MediaPicker>(node) else {
            return false;
        };
        let w = target.width();
        let h = target.height();
        if w <= 0.0 || h <= 0.0 {
            return false;
        }
        let picker_id = row.picker_id().0;
        let radius = row.border_radius_dp().max(0.0).min(w.min(h) * 0.5);
        let interactive = row.interactive();

        if let Some(painter) = &self.painter {
            if painter(picker_id, radius, interactive, target) {
                return true;
            }
        }

        let rect = Rect::from_xywh(0.0, 0.0, w, h);
        let rrect = RRect::new_rect_xy(rect, radius, radius);

        let mut fill = Paint::default();
        fill.set_anti_alias(true);
        fill.set_style(PaintStyle::Fill);
        fill.set_color(if picker_id != 0 {
            Color::from_argb(255, 28, 30, 36)
        } else {
            Color::from_argb(255, 36, 38, 44)
        });
        target.canvas().draw_rrect(rrect, &fill);

        let inset = Rect::from_xywh(1.0, 1.0, (w - 2.0).max(0.0), (h - 2.0).max(0.0));
        let inset_rrect = RRect::new_rect_xy(inset, (radius - 1.0).max(0.0), (radius - 1.0).max(0.0));
        let mut stroke = Paint::default();
        stroke.set_anti_alias(true);
        stroke.set_style(PaintStyle::Stroke);
        stroke.set_stroke_width(1.5);
        stroke.set_color(if interactive {
            Color::from_argb(180, 120, 160, 255)
        } else {
            Color::from_argb(120, 160, 165, 175)
        });
        stroke.set_path_effect(PathEffect::dash(&[6.0, 4.0], 0.0));
        target.canvas().draw_rrect(inset_rrect, &stroke);

        true
    }
}

/// Installs the `media-picker` skia leaf on a renderer's table registry.
#[inline]
pub fn register(registry: &mut SkiaTableRegistry) {
    registry.register(MediaPickerSkiaSystem::new());
}
