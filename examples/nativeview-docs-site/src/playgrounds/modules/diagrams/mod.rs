//! Playgrounds of the diagram modules (`gpu-canvas`, `graph-layout`), in the `pg_diagrams` chunk.

mod gpu_canvas;
mod graph_layout;

use crate::playgrounds::source::demo_source;
use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_view::{AnyView, define_split_view};

const GRAPH_LAYOUT: u8 = 0;
const GPU_CANVAS: u8 = 1;

define_split_view!(
    pg_diagrams_split,
    "pg_diagrams",
    |kind: u8| match kind {
        GRAPH_LAYOUT => AnyView::new(graph_layout::ModuleGraphLayoutDemo::new()),
        GPU_CANVAS => AnyView::new(gpu_canvas::ModuleGpuCanvasDemo::new()),
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_diagrams", |reg| {
            reg.register(nativeview_canvas_web::CanvasWebSystem::new());
        });
        let _ = cx;
    }
);

pub(super) fn register(reg: &mut PlaygroundRegistry) {
    reg.register_split(
        PlaygroundMeta::new("module-graph-layout", "Graph Layout", demo_source(graph_layout::FILE))
            .with_description("Choose a service: its callers appear on the left, the services it calls on the right.")
            .with_default_height(280),
        || pg_diagrams_split(GRAPH_LAYOUT),
    );
    reg.register_split(
        PlaygroundMeta::new("module-gpu-canvas", "GPU Canvas", demo_source(gpu_canvas::FILE))
            .with_description("Drag and zoom the seat map of a hall, and tap the seats you want.")
            .with_default_height(300),
        || pg_diagrams_split(GPU_CANVAS),
    );
}
