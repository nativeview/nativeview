//! Interactive Elements & Styles DevTools UI (`nativeview-devtools`).
//!
//! Renders completely inside its own isolated `ReactiveSurface` / `NodeStore` and communicates
//! with the inspected application solely through [`nativeview_engine::devtools::DevToolsTransport`],
//! eliminating observer effect and sharing one UI across:
//! - **Mode B (default)**: docked right or bottom inside the app window ([`DevToolsDockMode::Right`]
//!   / [`DevToolsDockMode::Bottom`]).
//! - **Mode A**: detached pop-out OS window or browser tab ([`DevToolsDockMode::Detached`]).

pub mod a11y;
mod box_model;
pub mod dock;
pub mod inspector;
mod inspector_pane;
pub mod palette;
pub mod perf;
mod plugin;
mod pressable;
pub mod reactivity;
pub mod remote;
#[cfg(feature = "skia")]
pub mod skia_dock;
mod source;
pub mod state;
mod tables_view;
mod timeline_pane;
mod toolbar;
mod tree_pane;
mod warnings_pane;

use nativeview_abi::{InteractionEvent, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Overflow;
use nativeview_ui::{Theme, ThemeProvider};
use nativeview_view::{view, AnyView, IntoAnyView, Node, Show, View};

pub use dock::{
    DevToolsDockMode, DockSplitRects, DEFAULT_DOCK_BOTTOM_HEIGHT, DEFAULT_DOCK_RIGHT_WIDTH,
    DOCK_DIVIDER_THICKNESS, MIN_APP_EXTENT, MIN_PANEL_EXTENT,
};
pub use nativeview_view::devtools::{kit, PluginSurfaceView, PluginUiContext, ViewDevToolsPlugin};
pub use palette::DevToolsPalette;
#[cfg(not(target_arch = "wasm32"))]
pub use remote::ws_transport::{SharedWsTransport, WsDevToolsTransport};
pub use remote::{ConnectionStatus, ReconnectFn, RemoteConnectionInfo};
#[cfg(not(target_arch = "wasm32"))]
pub use source::async_source::async_source_callback;
pub use source::edit::{SourceFn, SourceReply};
#[cfg(feature = "skia")]
pub use skia_dock::{
    run_detached_devtools_window, run_detached_devtools_window_with_callbacks, DockedSkiaSession,
};
pub use state::{
    DevToolsCallbacks, DevToolsState, DevToolsTab, FieldEditDraft, FnTransport, SharedTransport,
    OVERLAY_BOX_MODEL, OVERLAY_PAINT_FLASHES, OVERLAY_PICKER, OVERLAY_STACKING, OVERLAY_WARNINGS,
};

pub(crate) const MONO_FONT: &str = "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace";

/// Top-level Elements & Styles DevTools panel view backed by [`DevToolsState`].
pub fn devtools_view(state: DevToolsState) -> impl View {
    let s_theme = state.clone();
    let s_pal = state.clone();
    let pal = move || {
        if s_pal.dark_mode.get() {
            DevToolsPalette::from_theme(&Theme::DARK)
        } else {
            DevToolsPalette::from_theme(&Theme::LIGHT)
        }
    };
    let s_tab_el = state.clone();
    let s_tab_r = state.clone();
    let s_tab_a = state.clone();
    let s_tab_t = state.clone();
    let s_tab_warn = state.clone();
    let s_tab_plug = state.clone();
    let s_split_dir = state.clone();

    let s_tree = state.clone();
    let s_insp = state.clone();
    let s_react = state.clone();
    let s_a11y = state.clone();
    let s_tl = state.clone();
    let s_warn = state.clone();
    let s_plug = state.clone();

    let s_key = state.clone();
    let root = Node::new()
        .test_id("nv-devtools-root")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .width_pct(100.0)
                .height_pct(100.0)
                .overflow(Overflow::Hidden)
                .bg(p.bg)
                .text_color(p.text)
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if !cx.event().is_composing()
                && cx.event().key() == nativeview_abi::key_names::ESCAPE
                && untrack(|| s_key.editing.get().is_some())
            {
                cx.prevent_default();
                s_key.cancel_edit();
            }
        })
        .child(remote::connection_bar::connection_bar_view(state.clone(), pal))
        .child(toolbar::toolbar_view(state.clone(), pal))
        .child(Show::new(
            move || s_tab_el.active_tab.get() == DevToolsTab::Elements,
            move || {
                let s_dir = s_split_dir.clone();
                let s_t = s_tree.clone();
                let s_i = s_insp.clone();
                Node::new()
                    .test_id("nv-devtools-elements-split")
                    .style(move || {
                        let p = pal();
                        let horizontal = !matches!(s_dir.dock_mode.get(), DevToolsDockMode::Right);
                        let base = TypedStyle::new()
                            .flex_grow(1.0)
                            .flex_shrink(1.0)
                            .flex_basis_px(0.0)
                            .min_height_px(0.0)
                            .min_width_px(0.0)
                            .overflow(Overflow::Hidden)
                            .gap(1.0)
                            .bg(p.border);
                        if horizontal {
                            base.flex_row()
                        } else {
                            base.flex_col()
                        }
                    })
                    .child(tree_pane::tree_pane_view(s_t, pal))
                    .child(inspector_pane::inspector_pane_view(s_i, pal))
            },
        ))
        .child(Show::new(
            move || s_tab_r.active_tab.get() == DevToolsTab::Reactivity,
            move || reactivity::view::reactivity_pane_view(s_react.clone(), pal),
        ))
        .child(Show::new(
            move || s_tab_a.active_tab.get() == DevToolsTab::A11y,
            move || a11y::view::a11y_pane_view(s_a11y.clone(), pal),
        ))
        .child(Show::new(
            move || s_tab_t.active_tab.get() == DevToolsTab::Timeline,
            move || timeline_pane::timeline_pane_view(s_tl.clone(), pal),
        ))
        .child(Show::new(
            move || s_tab_warn.active_tab.get() == DevToolsTab::Warnings,
            move || warnings_pane::warnings_pane_view(s_warn.clone(), pal),
        ))
        .child(Show::new(
            move || matches!(s_tab_plug.active_tab.get(), DevToolsTab::Plugin(_)),
            move || plugin::pane::plugin_pane_view(s_plug.clone(), pal),
        ));

    let root_view = root.into_any_view();
    view! {
        ThemeProvider(theme: move || {
            if s_theme.dark_mode.get() {
                Theme::DARK
            } else {
                Theme::LIGHT
            }
        }) {
            {root_view}
        }
    }
}

/// Convenience builder creating an isolated [`ReactiveRuntimeApp`] hosting [`devtools_view`] plus
/// a handle to its reactive [`DevToolsState`] for host-driven `on_external_pick` / `refresh` calls.
pub fn build_devtools_app(
    surface_id: SurfaceId,
    transport: SharedTransport,
    initial_dock: DevToolsDockMode,
    callbacks: DevToolsCallbacks,
) -> (ReactiveRuntimeApp, DevToolsState) {
    let state_slot: std::rc::Rc<std::cell::RefCell<Option<DevToolsState>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_for_view = std::rc::Rc::clone(&state_slot);
    let app = ReactiveRuntimeApp::from_view(surface_id, move || -> AnyView {
        match slot_for_view.borrow().clone() {
            Some(st) => devtools_view(st).into_any_view(),
            None => Node::new().into_any_view(),
        }
    });
    // Allocate signals inside `ScopeId::ROOT` without pre-reconciling Frame 1 so any host
    // (`Skia`, `Web`, `Headless`) receives a complete Frame-1 keyframe on first render.
    let state = app
        .surface()
        .in_root_scope(|| DevToolsState::new(transport, initial_dock, callbacks));
    *state_slot.borrow_mut() = Some(state.clone());
    (app, state)
}
