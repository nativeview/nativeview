//! Playgrounds of the diagram modules (`graph-layout`), in the `pg_diagrams` chunk.

mod graph_layout;

use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_view::define_split_view;

define_split_view!(
    pg_diagrams_split,
    "pg_diagrams",
    || graph_layout::ModuleGraphLayoutDemo::new(),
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
        PlaygroundMeta::new("module-graph-layout", "Graph Layout", graph_layout::source())
            .with_description("Choose a service: its callers appear on the left, the services it calls on the right.")
            .with_default_height(280),
        pg_diagrams_split,
    );
}
