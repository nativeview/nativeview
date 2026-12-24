//! Runtime plugin tab host rendering any [`nativeview_engine::devtools::DevToolsPlugin`]'s
//! `NV02` NativeView UI surface via [`PluginSurfaceView`].

use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Overflow;
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::{Node, View};

use crate::palette::DevToolsPalette;
use crate::state::{DevToolsState, DevToolsTab};

/// Hosts the active runtime plugin's NativeView UI surface inside the DevTools tab viewport.
pub(crate) fn plugin_pane_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    let s_ev = state.clone();
    Node::new()
        .test_id("nv-devtools-plugin-pane")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .flex_basis_px(0.0)
                .min_height_px(0.0)
                .min_width_px(0.0)
                .width_pct(100.0)
                .overflow(Overflow::Hidden)
                .bg(p.bg)
        })
        .child(PluginSurfaceView::new(
            "nv-devtools-plugin-surface",
            state.plugin_frame,
            move |ev| {
                if let DevToolsTab::Plugin(id) = untrack(|| s_ev.active_tab.get()) {
                    s_ev.dispatch_plugin_event(&id, ev);
                }
            },
        ))
}
