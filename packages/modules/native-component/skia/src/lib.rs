//! Skia rendering leaf for [`nativeview-native-component`](https://docs.rs/nativeview-native-component)
//! in [Native View Engine](https://docs.rs/nativeview).
//!
//! Because the Skia GPU/CPU backend renders directly to a canvas without OS widgets, this leaf
//! realizes `nv.native_component` rows through an app-registered painter map
//! (`name` → `Fn(&[u8], &PluginCanvas<'_>) -> bool`) plugged into [`SkiaTableRegistry`]. Any
//! component name without a registered painter renders the shared translucent magenta placeholder
//! (fill, dashed stroke, and label) and logs a single warning per name.
//!
//! ![Native View Engine Backends Pipeline](https://nativeview.org/assets/docs/backends-pipeline.svg)
//!
//! ## Quick Start
//!
//! Register custom Skia painters for component names and install the system on a
//! [`SkiaTableRegistry`]:
//!
//! ```rust
//! use nativeview_backend_skia::SkiaTableRegistry;
//! use nativeview_native_component_skia::{register, NativeComponentSkiaSystem};
//!
//! let system = NativeComponentSkiaSystem::new().with_painter("SparklineView", |_props, canvas| {
//!     // Draw custom Skia geometry using `canvas.canvas()`, `canvas.width()`, and `canvas.height()`.
//!     canvas.width() > 0.0 && canvas.height() > 0.0
//! });
//!
//! let mut registry = SkiaTableRegistry::new();
//! register(&mut registry, system);
//! ```
//!
//! ## Key Types & Functions
//!
//! - [`NativeComponentSkiaSystem`] — [`SkiaTableSystem`] implementation dispatching
//!   `nv.native_component` rows to registered [`NativePainter`] callbacks or the shared placeholder.
//! - [`NativePainter`] — thread-safe callback type receiving encoded `NvBinValue` props and a
//!   [`PluginCanvas`].
//! - [`register`] — convenience helper to install [`NativeComponentSkiaSystem`] on a
//!   [`SkiaTableRegistry`].

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use nativeview_backend_skia::{
    CompositorTableSystem, PluginCanvas, PluginTextStyle, SkiaTableRegistry, SkiaTableSystem,
};
use nativeview_native_component::{
    placeholder_label, NativeComponent, NativeComponentProps, NATIVE_COMPONENT_MAX_NAME_BYTES,
    NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA, NATIVE_COMPONENT_PLACEHOLDER_STROKE_RGBA,
};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSlot};
use skia_safe::{Color, Paint, PaintStyle, PathEffect, Rect};

/// Paints one registered component from its encoded `NvBinValue` props; returns whether it drew.
pub type NativePainter = Arc<dyn Fn(&[u8], &PluginCanvas<'_>) -> bool + Send + Sync>;

/// [`SkiaTableSystem`] of `nv.native_component`: component name → painter registry.
///
/// # Examples
///
/// ```rust
/// use nativeview_native_component_skia::NativeComponentSkiaSystem;
///
/// let _system = NativeComponentSkiaSystem::new()
///     .with_painter("CustomBadge", |_props, _canvas| true);
/// ```
#[derive(Default)]
pub struct NativeComponentSkiaSystem {
    painters: HashMap<String, NativePainter>,
    warned: Mutex<HashSet<String>>,
}

impl NativeComponentSkiaSystem {
    /// An empty registry: every component paints the placeholder until registered.
    pub fn new() -> Self {
        Self::default()
    }

    /// Paints component `name` with `painter`.
    pub fn with_painter(
        mut self,
        name: impl Into<String>,
        painter: impl Fn(&[u8], &PluginCanvas<'_>) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.painters.insert(name.into(), Arc::new(painter));
        self
    }
}

fn color(word: u32) -> Color {
    let c = Rgba(word);
    Color::from_argb(c.a(), c.r(), c.g(), c.b())
}

/// Paints the shared placeholder for `name` into `target`.
fn paint_placeholder(name: &str, target: &PluginCanvas<'_>) {
    let (w, h) = (target.width(), target.height());
    let canvas = target.canvas();
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_style(PaintStyle::Fill).set_color(color(NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA as u32));
    canvas.draw_rect(Rect::from_wh(w, h), &paint);
    paint
        .set_style(PaintStyle::Stroke)
        .set_stroke_width(1.0)
        .set_color(color(NATIVE_COMPONENT_PLACEHOLDER_STROKE_RGBA as u32))
        .set_path_effect(PathEffect::dash(&[4.0, 3.0], 0.0));
    canvas.draw_rect(Rect::from_xywh(0.5, 0.5, (w - 1.0).max(0.0), (h - 1.0).max(0.0)), &paint);
    let style = PluginTextStyle { color: Rgba(NATIVE_COMPONENT_PLACEHOLDER_STROKE_RGBA as u32), ..PluginTextStyle::default() };
    target.draw_text(&placeholder_label(name), 4.0, 4.0, style);
}

impl CompositorTableSystem for NativeComponentSkiaSystem {
    fn slot(&self) -> TableSlot {
        NativeComponent::slot()
    }
}

impl SkiaTableSystem for NativeComponentSkiaSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let Some(row) = store.try_row::<NativeComponent>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }
        let name = row.component();
        let painter = (name.len() <= NATIVE_COMPONENT_MAX_NAME_BYTES as usize)
            .then(|| self.painters.get(name))
            .flatten();
        if let Some(painter) = painter {
            let props = store.resource::<NativeComponentProps>(row.props()).unwrap_or_default();
            return painter(props, target);
        }
        if self.warned.lock().unwrap_or_else(|e| e.into_inner()).insert(name.to_owned()) {
            eprintln!("nativeview-native-component: {}", placeholder_label(name));
        }
        paint_placeholder(name, target);
        true
    }
}

/// Installs the `native-component` Skia leaf (with its painter registry) on a renderer's table registry.
///
/// # Examples
///
/// ```rust
/// use nativeview_backend_skia::SkiaTableRegistry;
/// use nativeview_native_component_skia::{register, NativeComponentSkiaSystem};
///
/// let mut registry = SkiaTableRegistry::new();
/// register(&mut registry, NativeComponentSkiaSystem::new());
/// ```
pub fn register(registry: &mut SkiaTableRegistry, system: NativeComponentSkiaSystem) {
    registry.register(system);
}
