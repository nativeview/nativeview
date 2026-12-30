//! DevTools Component Page toggle, ancestor component stack switcher, and surroundings controls
//! (Auto/Light/Dark polarity, High Contrast, Dynamic Type text scale, Preview width, and
//! opt-in Interactive mode).

mod controls;

use nativeview_engine::devtools::{
    ComponentInfo, ComponentPageRequest, ComponentPageStatus, ComponentPageSurroundings,
    ComponentQuery, ComponentUse, DevToolsRequest, DevToolsResponse, SourceRequest,
};
use nativeview_reactive::{LocalSignal, untrack};

use crate::state::DevToolsState;
pub(crate) use controls::component_page_controls_view;

/// Internal primitive/provider wrappers skipped when choosing the default component target in an
/// ancestor stack (e.g. `App > Button > Pressable > Pressable` defaults to `Button`, while still
/// letting the user pick any entry from the stack switcher).
const INTERNAL_WRAPPER_COMPONENTS: &[&str] = &[
    "Pressable",
    "FocusScope",
    "Portal",
    "Overlay",
    "ThemeProvider",
    "UiProvider",
    "ScopedTheme",
    "TraitScope",
    "RecipeThemeProvider",
    "PresentationPolicyProvider",
];

/// Chooses the default component index in `components` (outermost-first stack): walks inward-out
/// skipping internal low-level wrappers so clicking a `Button` opens `Button` rather than
/// `Pressable`, falling back to the innermost entry when every component is a wrapper.
pub(crate) fn default_component_index(components: &[ComponentUse]) -> Option<usize> {
    if components.is_empty() {
        return None;
    }
    components
        .iter()
        .rposition(|c| !INTERNAL_WRAPPER_COMPONENTS.contains(&c.name.as_str()))
        .or_else(|| Some(components.len() - 1))
}

/// Reactive Component Page overlay & surroundings state embedded in [`super::edit::SourceEditing`].
#[derive(Clone, Copy)]
pub(crate) struct ComponentPageControlState {
    pub(crate) open: LocalSignal<bool>,
    pub(crate) status: LocalSignal<Option<ComponentPageStatus>>,
    pub(crate) surroundings: LocalSignal<ComponentPageSurroundings>,
    pub(crate) selected_target_idx: LocalSignal<Option<usize>>,
}

impl ComponentPageControlState {
    pub(crate) fn new() -> Self {
        Self {
            open: LocalSignal::new(false),
            status: LocalSignal::new(None),
            surroundings: LocalSignal::new(ComponentPageSurroundings::default()),
            selected_target_idx: LocalSignal::new(None),
        }
    }
}

impl DevToolsState {
    /// Whether the currently selected node sits inside a component whose Component Page can open.
    pub fn can_open_component_page(&self) -> bool {
        self.has_source()
            && self.source.component_page.status.with(Option::is_some)
            && self
                .detail
                .with(|d| d.as_ref().is_some_and(|d| !d.components.is_empty()))
    }

    /// Whether the in-app Component Page overlay is currently open.
    pub fn component_page_open(&self) -> bool {
        self.source.component_page.open.get()
    }

    /// Active surroundings applied to the Component Page overlay.
    pub fn component_page_surroundings(&self) -> ComponentPageSurroundings {
        self.source.component_page.surroundings.get()
    }

    /// Latest status returned by the app for the Component Page overlay.
    pub fn component_page_status(&self) -> Option<ComponentPageStatus> {
        self.source.component_page.status.get()
    }

    /// Index into `detail.components` currently targeted by the Component Page controls.
    pub fn selected_component_page_target_index(&self) -> Option<usize> {
        let explicit = self.source.component_page.selected_target_idx.get();
        self.detail.with(|d| {
            let comps = &d.as_ref()?.components;
            explicit
                .filter(|&i| i < comps.len())
                .or_else(|| default_component_index(comps))
        })
    }

    /// Queries the app's live Component Page status so in-app closes (Escape / Close button),
    /// interactive toggles, or deferred open errors reflect in DevTools immediately.
    pub fn sync_component_page_status(&self) -> bool {
        match self.request(&DevToolsRequest::SetComponentPage(
            ComponentPageRequest::Status,
        )) {
            DevToolsResponse::ComponentPage(status) => {
                self.source.component_page.open.set(status.open);
                self.source
                    .component_page
                    .surroundings
                    .set(status.surroundings);
                self.source.component_page.status.set(Some(status.clone()));
                status.open
            }
            DevToolsResponse::Error { message, .. } => {
                // A passive status probe also discovers apps built without
                // component support. Surface errors for an active session.
                if untrack(|| self.component_page_open()) {
                    self.status_error.set(Some(message));
                }
                self.source.component_page.open.set(false);
                self.source.component_page.status.set(None);
                false
            }
            _ => untrack(|| self.source.component_page.open.get()),
        }
    }

    fn is_node_inside_component_page(&self, node_id: u32) -> bool {
        let overlay_root = untrack(|| {
            self.source
                .component_page
                .status
                .with(|st| st.as_ref().and_then(|s| s.overlay_root))
        });
        if overlay_root == Some(node_id) {
            return true;
        }
        untrack(|| {
            self.tree.with(|snap| {
                let Some(snap) = snap.as_ref() else {
                    return false;
                };
                let mut cur = node_id;
                for _ in 0..128 {
                    let Some(node) = snap.nodes.iter().find(|n| n.node_id.raw() == cur) else {
                        return false;
                    };
                    if overlay_root == Some(node.node_id.raw())
                        || node.test_id.as_deref() == Some("nv-comp-page-overlay")
                    {
                        return true;
                    }
                    if node.parent_id.is_null() || node.parent_id.raw() == cur {
                        return false;
                    }
                    cur = node.parent_id.raw();
                }
                false
            })
        })
    }

    /// Called after node selection changes in DevTools: keeps the Component Page open when
    /// selecting a preview node inside the overlay (so variants can be inspected and live-edited),
    /// syncs with in-app close state, and switches or closes cleanly when selecting outside.
    pub(crate) fn on_selection_changed_for_component_page(&self) {
        if !untrack(|| self.source.component_page.open.get()) {
            self.source.component_page.selected_target_idx.set(None);
            return;
        }
        if !self.sync_component_page_status() {
            self.source.component_page.selected_target_idx.set(None);
            return;
        }
        if untrack(|| self.selected_id.get())
            .is_some_and(|id| self.is_node_inside_component_page(id))
        {
            return;
        }
        self.source.component_page.selected_target_idx.set(None);
        let has_comp = untrack(|| {
            self.detail
                .with(|d| d.as_ref().is_some_and(|d| !d.components.is_empty()))
        });
        if has_comp {
            self.open_component_page();
        } else {
            self.close_component_page();
        }
    }

    /// Picks a specific ancestor index from `detail.components` (`0` = outermost) and switches
    /// the Component Page to it immediately when open.
    pub fn select_component_page_target(&self, index: usize) {
        self.source
            .component_page
            .selected_target_idx
            .set(Some(index));
        if untrack(|| self.source.component_page.open.get()) {
            self.open_component_page();
        }
    }

    /// Toggles the in-app Component Page overlay for the targeted component in the selected stack.
    pub fn toggle_component_page(&self) {
        let live_open = if untrack(|| self.source.component_page.open.get()) {
            self.sync_component_page_status()
        } else {
            false
        };
        if live_open {
            self.close_component_page();
        } else {
            self.open_component_page();
        }
    }

    /// Opens the in-app Component Page overlay for the targeted component in the selected stack.
    pub fn open_component_page(&self) {
        let target = untrack(|| {
            let explicit = self.source.component_page.selected_target_idx.get();
            self.detail.with(|d| {
                let d = d.as_ref()?;
                let idx = explicit
                    .filter(|&i| i < d.components.len())
                    .or_else(|| default_component_index(&d.components))?;
                let comp = d.components.get(idx)?;
                Some((
                    d.node_id.raw(),
                    idx as u16,
                    comp.name.clone(),
                    comp.defined.clone(),
                ))
            })
        });
        let Some((node_id, stack_idx, comp_name, defined)) = target else {
            self.status_error.set(Some(
                "Select a node inside a component to open its Component Page".into(),
            ));
            return;
        };

        let surroundings = untrack(|| self.source.component_page.surroundings.get());
        if untrack(|| self.has_source()) {
            let query = match defined.clone() {
                Some(place) => ComponentQuery::Place(place),
                None => ComponentQuery::Name(comp_name),
            };
            let state = self.clone();
            let def_for_open = defined.clone();
            self.ask_raw_source(SourceRequest::Component(query), move |resp| {
                let meta = match resp {
                    DevToolsResponse::Component(info) => Some(info),
                    _ => None,
                };
                state.send_open_component_page(
                    Some(node_id),
                    def_for_open,
                    Some(stack_idx),
                    surroundings,
                    meta,
                );
            });
        } else {
            self.send_open_component_page(
                Some(node_id),
                defined,
                Some(stack_idx),
                surroundings,
                None,
            );
        }
    }

    fn send_open_component_page(
        &self,
        node_id: Option<u32>,
        defined: Option<nativeview_engine::devtools::SourcePlace>,
        stack_index: Option<u16>,
        surroundings: ComponentPageSurroundings,
        meta: Option<ComponentInfo>,
    ) {
        match self.request(&DevToolsRequest::SetComponentPage(
            ComponentPageRequest::Open {
                node_id,
                defined,
                stack_index,
                surroundings,
                meta: meta.map(Box::new),
            },
        )) {
            DevToolsResponse::ComponentPage(status) => {
                self.source.component_page.open.set(status.open);
                self.source
                    .component_page
                    .surroundings
                    .set(status.surroundings);
                self.source.component_page.status.set(Some(status));
                self.status_error.set(None);
            }
            DevToolsResponse::Error { message, .. } => {
                self.source.component_page.open.set(false);
                self.source.component_page.status.set(None);
                self.status_error.set(Some(message));
            }
            _ => {
                self.source.component_page.open.set(false);
                self.source.component_page.status.set(None);
                self.status_error
                    .set(Some("Unexpected response opening Component Page".into()));
            }
        }
    }

    /// Closes the in-app Component Page overlay if open.
    pub fn close_component_page(&self) {
        match self.request(&DevToolsRequest::SetComponentPage(
            ComponentPageRequest::Close,
        )) {
            DevToolsResponse::ComponentPage(status) => {
                self.source.component_page.open.set(status.open);
                self.source.component_page.status.set(Some(status));
                self.status_error.set(None);
            }
            DevToolsResponse::Error { message, .. } => {
                self.source.component_page.open.set(false);
                self.status_error.set(Some(message));
            }
            _ => {
                self.source.component_page.open.set(false);
            }
        }
    }

    /// Updates Component Page surroundings without remounting the overlay.
    pub fn set_component_page_surroundings(&self, next: ComponentPageSurroundings) {
        let next = next.sanitized();
        self.source.component_page.surroundings.set(next);
        if untrack(|| self.source.component_page.open.get()) {
            match self.request(&DevToolsRequest::SetComponentPage(
                ComponentPageRequest::UpdateSurroundings(next),
            )) {
                DevToolsResponse::ComponentPage(status) => {
                    self.source.component_page.open.set(status.open);
                    self.source.component_page.status.set(Some(status));
                    self.status_error.set(None);
                }
                DevToolsResponse::Error { message, .. } => {
                    self.status_error.set(Some(message));
                }
                _ => {}
            }
        }
    }

    fn mutate_component_page_surroundings(
        &self,
        edit: impl FnOnce(&mut ComponentPageSurroundings),
    ) {
        if untrack(|| self.source.component_page.open.get()) {
            let _ = self.sync_component_page_status();
        }
        let mut s = untrack(|| self.source.component_page.surroundings.get());
        edit(&mut s);
        self.set_component_page_surroundings(s);
    }

    /// Sets Light/Dark/Auto polarity on the Component Page (`None` = inherit app polarity).
    pub fn set_component_page_dark(&self, dark: Option<bool>) {
        self.mutate_component_page_surroundings(|s| s.dark = dark);
    }

    /// Toggles Dark mode on/off (between `Some(true)` and `None` inherit).
    pub fn toggle_component_page_dark(&self) {
        self.mutate_component_page_surroundings(|s| {
            s.dark = if s.dark == Some(true) {
                None
            } else {
                Some(true)
            };
        });
    }

    /// Toggles WCAG High Contrast on the Component Page surroundings.
    pub fn toggle_component_page_high_contrast(&self) {
        self.mutate_component_page_surroundings(|s| {
            s.high_contrast = if s.high_contrast == Some(true) {
                None
            } else {
                Some(true)
            };
        });
    }

    /// Updates Dynamic Type text scale on the Component Page surroundings (`Some(scale)`).
    pub fn set_component_page_text_scale(&self, scale: f32) {
        self.mutate_component_page_surroundings(|s| s.text_scale = Some(scale));
    }

    /// Updates preview width in logical dp on the Component Page surroundings (`Some(width)`).
    pub fn set_component_page_preview_width(&self, width: f32) {
        self.mutate_component_page_surroundings(|s| s.preview_width = Some(width));
    }

    /// Toggles whether preview cells on the Component Page accept pointer/keyboard interaction.
    pub fn toggle_component_page_interactive(&self) {
        self.mutate_component_page_surroundings(|s| s.interactive = !s.interactive);
    }

    /// Resets all surroundings overrides back to inheriting the live app's environment.
    pub fn reset_component_page_surroundings(&self) {
        self.set_component_page_surroundings(ComponentPageSurroundings::default());
    }
}
