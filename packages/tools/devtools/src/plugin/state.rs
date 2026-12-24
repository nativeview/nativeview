//! Runtime DevTools plugin state transitions on [`DevToolsState`].

use nativeview_engine::devtools::{
    DevToolsRequest, DevToolsResponse, PluginSurfaceFrame, PluginUiEvent,
};
use nativeview_reactive::untrack;

use crate::state::{DevToolsState, DevToolsTab};

impl DevToolsState {
    /// Refreshes the list of runtime-registered DevTools plugins (`ListPlugins`) and polls the
    /// active plugin tab if one is open.
    pub fn refresh_plugins(&self) {
        if let DevToolsResponse::PluginList(list) = self.request(&DevToolsRequest::ListPlugins) {
            let active = untrack(|| self.active_tab.get());
            if let DevToolsTab::Plugin(ref active_id) = active
                && !list.iter().any(|p| p.id == *active_id && p.has_ui)
            {
                self.active_tab.set(DevToolsTab::Elements);
                self.plugin_frame.set(None);
            }
            self.plugins.set(list);
        }
        if let DevToolsTab::Plugin(_) = untrack(|| self.active_tab.get()) {
            self.poll_active_plugin();
        }
    }

    /// Switches to a runtime plugin's NativeView UI tab and mounts its Frame 0 `NV02` surface.
    pub fn select_plugin_tab(&self, plugin_id: &str) {
        self.active_tab.set(DevToolsTab::Plugin(plugin_id.to_owned()));
        let dark_mode = untrack(|| self.dark_mode.get());
        match self.request(&DevToolsRequest::MountPluginUi {
            plugin_id: plugin_id.to_owned(),
            dark_mode,
        }) {
            DevToolsResponse::PluginFrame(frame) => {
                self.status_error.set(None);
                self.plugin_frame.set(Some(frame));
            }
            DevToolsResponse::Error { message, .. } => {
                self.status_error.set(Some(message));
                self.plugin_frame.set(None);
            }
            _ => {}
        }
    }

    /// Polls the currently active plugin tab for incremental `NV02` updates.
    pub fn poll_active_plugin(&self) {
        let DevToolsTab::Plugin(plugin_id) = untrack(|| self.active_tab.get()) else {
            return;
        };
        let dark_mode = untrack(|| self.dark_mode.get());
        let selected_node = untrack(|| self.selected_id.get());
        if let DevToolsResponse::PluginFrame(frame) = self.request(&DevToolsRequest::PollPluginUi {
            plugin_id,
            dark_mode,
            selected_node,
        }) && (frame.reset || !frame.nv02_bytes.is_empty())
        {
            self.plugin_frame.set(Some(frame));
        }
    }

    /// Forwards a mirrored UI interaction event from [`nativeview_view::devtools::PluginSurfaceView`]
    /// back to the plugin's isolated `ReactiveSurface` and applies the resulting `NV02` delta.
    pub fn dispatch_plugin_event(&self, plugin_id: &str, event: PluginUiEvent) {
        let dark_mode = untrack(|| self.dark_mode.get());
        if let DevToolsResponse::PluginFrame(frame) =
            self.request(&DevToolsRequest::DispatchPluginUiEvent {
                plugin_id: plugin_id.to_owned(),
                event,
                dark_mode,
            })
            && (frame.reset || !frame.nv02_bytes.is_empty())
        {
            self.plugin_frame.set(Some(frame));
        }
    }

    /// Refreshes any plugin-supplied node inspector sections attached to `node_id`.
    pub fn refresh_node_plugin_sections(&self, node_id: u32) {
        let plugins = untrack(|| self.plugins.get());
        let dark_mode = untrack(|| self.dark_mode.get());
        let mut sections: Vec<(String, String, PluginSurfaceFrame)> = Vec::new();
        for p in plugins.into_iter().filter(|p| p.has_node_inspector) {
            if let DevToolsResponse::PluginFrame(frame) =
                self.request(&DevToolsRequest::RenderPluginNodeSection {
                    plugin_id: p.id.clone(),
                    node_id,
                    dark_mode,
                })
                && !frame.nv02_bytes.is_empty()
            {
                sections.push((p.id, p.title, frame));
            }
        }
        self.node_plugin_frames.set(sections);
    }
}
