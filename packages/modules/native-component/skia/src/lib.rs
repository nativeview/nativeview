//! Skia leaf of `nativeview-native-component`: Skia has no native widgets, so its component factory
//! is an app-registered painter (`name` → `Fn(props, canvas)`). Unregistered names paint the shared
//! placeholder (fill, dashed border, label) and log once.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use nativeview_backend_skia::{PluginCanvas, PluginTextStyle, SkiaTableRegistry, SkiaTableSystem};
use nativeview_native_component::{
    placeholder_label, NativeComponent, NativeComponentProps, NATIVE_COMPONENT_MAX_NAME_BYTES,
    NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA, NATIVE_COMPONENT_PLACEHOLDER_STROKE_RGBA,
};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSlot};
use skia_safe::{Color, Paint, PaintStyle, PathEffect, Rect};

/// Paints one registered component from its encoded `NvBinValue` props; returns whether it drew.
pub type NativePainter = Arc<dyn Fn(&[u8], &PluginCanvas<'_>) -> bool + Send + Sync>;

/// [`SkiaTableSystem`] of `nv.native_component`: component name → painter registry.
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

impl SkiaTableSystem for NativeComponentSkiaSystem {
    fn slot(&self) -> TableSlot {
        NativeComponent::slot()
    }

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

/// Installs the `native-component` skia leaf (with its painter registry) on a renderer's table registry.
pub fn register(registry: &mut SkiaTableRegistry, system: NativeComponentSkiaSystem) {
    registry.register(system);
}
