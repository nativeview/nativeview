//! Transport-driven reactive controller ([`DevToolsState`]) for the Elements & Styles DevTools UI.
//!
//! Communicates with the inspected host exclusively via [`DevToolsTransport`] (`DevToolsRequest` /
//! `DevToolsResponse`), so the same state machine drives Mode B (in-process docked drawer) and
//! Mode A (detached pop-out window / remote WebSocket client) with zero observer effect.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use nativeview_engine::devtools::{
    A11yAuditSnapshot, DevToolsPluginMeta, DevToolsRequest, DevToolsResponse, DevToolsTransport,
    NodeDetailInfo, PluginSurfaceFrame, ReactiveGraphWire, TimelineSnapshot, TreeSnapshot,
    WarningEntry, WireValue,
};
use nativeview_reactive::{LocalSignal, untrack};

use crate::a11y::OsA11yTreeSnapshot;
use crate::dock::DevToolsDockMode;
use crate::perf::PerfMemorySnapshot;
use crate::reactivity::{ReactiveFilter, ReactiveNodeRef, ReactiveValueMap};
use crate::remote::{ReconnectFn, RemoteConnectionInfo};
use crate::source::edit::{SourceEditing, SourceFn};

/// Overlay flag bit for Box Model rings (`InspectorFlags::BOX_MODEL`).
pub const OVERLAY_BOX_MODEL: u8 = 1 << 0;
/// Overlay flag bit for Paint Flashes (`InspectorFlags::PAINT_FLASHES`).
pub const OVERLAY_PAINT_FLASHES: u8 = 1 << 1;
/// Overlay flag bit for Stacking Context badges (`InspectorFlags::STACKING`).
pub const OVERLAY_STACKING: u8 = 1 << 2;
/// Overlay flag bit for Layout Warnings (`InspectorFlags::LAYOUT_WARNINGS`).
pub const OVERLAY_WARNINGS: u8 = 1 << 3;
/// Overlay flag bit for interactive Picker Mode (`InspectorFlags::PICKER_MODE`).
pub const OVERLAY_PICKER: u8 = 1 << 4;

/// Shared UI-thread [`DevToolsTransport`] handle.
pub type SharedTransport = Rc<RefCell<dyn DevToolsTransport>>;

/// Closure-backed [`DevToolsTransport`] adapter for in-process Mode B docks and tests.
pub struct FnTransport<F>(pub F);

impl<F> DevToolsTransport for FnTransport<F>
where
    F: FnMut(&DevToolsRequest) -> DevToolsResponse,
{
    fn send(&mut self, request: &DevToolsRequest) -> DevToolsResponse {
        (self.0)(request)
    }
}

/// Top-level DevTools panel tab.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DevToolsTab {
    /// Element + `#[component]` tree & Styles/Box-Model inspector.
    #[default]
    Elements,
    /// Reactivity causality graph (`Signal -> Memo -> Effect -> Node`) & flushes.
    Reactivity,
    /// Live semantic Accessibility tree & WCAG audit findings.
    A11y,
    /// Animation scrubber, time controls, & recomposition flame timeline.
    Timeline,
    /// Layout anomalies (`ZERO_SIZE`, `OVERFLOW_CLIP`, `OFFSCREEN`).
    Warnings,
    /// Runtime-registered NativeView plugin tab identified by `DevToolsPluginMeta::id`.
    Plugin(String),
}

/// Optional host-level UI callbacks wired by the shell hosting [`crate::devtools_view`].
#[derive(Clone, Default)]
pub struct DevToolsCallbacks {
    /// Invoked when the user switches dock mode (`Right` / `Bottom` / `Detached` pop-out).
    pub on_dock_change: Option<Rc<dyn Fn(DevToolsDockMode)>>,
    /// Invoked when the user clicks the DevTools close (`×`) button.
    pub on_close: Option<Rc<dyn Fn()>>,
    /// Asks `nv dev` about the source, where the transport reaches only the app.
    pub source: Option<SourceFn>,
    /// Invoked when the user clicks Connect / Reconnect in the detached remote header bar.
    pub on_reconnect: Option<ReconnectFn>,
    /// Initial detached remote endpoint metadata shown on Frame 1.
    pub initial_remote: Option<RemoteConnectionInfo>,
    /// `true` when the host forwards `HotPatchMsg::DevStatus` into [`DevToolsState::report_dev_status`].
    pub has_dev_status_channel: bool,
    /// Optional poller returning queued `HotPatchMsg::DevStatus` messages from a WS transport.
    pub poll_dev_statuses: Option<Rc<dyn Fn() -> Vec<String>>>,
}

/// Active inline field editor draft (`table`, `field`, `raw_text`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldEditDraft {
    /// Canonical table name (e.g. `"nv.visual"`).
    pub table: String,
    /// Field name (e.g. `"background"`).
    pub field: String,
    /// Current user-edited string value.
    pub draft: String,
}

/// Reactive state machine driving [`crate::DevToolsView`].
#[derive(Clone)]
pub struct DevToolsState {
    transport: SharedTransport,
    callbacks: DevToolsCallbacks,
    pub(crate) source: SourceEditing,
    /// Current dock mode (`Right` = Mode B default, `Bottom` = Mode B, `Detached` = Mode A).
    pub dock_mode: LocalSignal<DevToolsDockMode>,
    /// Active top tab (`Elements` or `Warnings`).
    pub active_tab: LocalSignal<DevToolsTab>,
    /// Dark/light DevTools UI theme toggle (default `true` = dark).
    pub dark_mode: LocalSignal<bool>,
    /// Search filter applied to the Elements tree.
    pub search_query: LocalSignal<String>,
    /// Latest [`TreeSnapshot`] fetched from the inspected host.
    pub tree: LocalSignal<Option<TreeSnapshot>>,
    /// Set of collapsed `NodeId` raw values in the tree pane.
    pub collapsed: LocalSignal<BTreeSet<u32>>,
    /// Currently selected `NodeId` raw value.
    pub selected_id: LocalSignal<Option<u32>>,
    /// The latest explicit reveal and its generation, independent of host selection.
    pub(crate) tree_reveal: LocalSignal<(u64, Option<u32>)>,
    /// Currently hovered `NodeId` raw value.
    pub hovered_id: LocalSignal<Option<u32>>,
    /// Full [`NodeDetailInfo`] for `selected_id`.
    pub detail: LocalSignal<Option<NodeDetailInfo>>,
    /// Whether to include compile-time default fields in `GetNodeDetail`.
    pub show_defaults: LocalSignal<bool>,
    /// Active host `InspectorFlags` bitmask.
    pub overlay_flags: LocalSignal<u8>,
    /// Latest [`WarningEntry`] list from `GetWarnings`.
    pub warnings: LocalSignal<Vec<WarningEntry>>,
    /// Latest [`ReactiveGraphWire`] snapshot (`Signal -> Memo -> Effect -> Node`).
    pub reactivity: LocalSignal<ReactiveGraphWire>,
    /// Latest [`A11yAuditSnapshot`] (semantic tree + WCAG audit findings).
    pub a11y: LocalSignal<A11yAuditSnapshot>,
    /// Latest [`TimelineSnapshot`] (time control, animations, & flush flame).
    pub timeline: LocalSignal<TimelineSnapshot>,
    /// Runtime-registered DevTools plugins reported by `ListPlugins`.
    pub plugins: LocalSignal<Vec<DevToolsPluginMeta>>,
    /// Latest `NV02` surface frame for the active `DevToolsTab::Plugin` tab.
    pub plugin_frame: LocalSignal<Option<PluginSurfaceFrame>>,
    /// Plugin-supplied node-inspector sections `(plugin_id, title, frame)` for `selected_id`.
    pub node_plugin_frames: LocalSignal<Vec<(String, String, PluginSurfaceFrame)>>,
    /// Inline field currently being edited in the Styles pane.
    pub editing: LocalSignal<Option<FieldEditDraft>>,
    /// Monotonic counter bumping controlled `Input` widgets when programmatic drafts open.
    pub edit_gen: LocalSignal<u32>,
    /// Most recent error message from the transport / override parser.
    pub status_error: LocalSignal<Option<String>>,
    /// Short transient confirmation text (e.g. `"set #12 nv.visual.background"`).
    pub status_note: LocalSignal<Option<String>>,
    /// Detached remote WebSocket connection metadata (URL, status, RTT).
    pub remote_info: LocalSignal<RemoteConnectionInfo>,
    /// Editable target URL draft bound to the detached connection bar input.
    pub remote_url_draft: LocalSignal<String>,
    /// Monotonic counter bumping the controlled remote URL `Input`.
    pub remote_url_gen: LocalSignal<u32>,
    /// Search filter applied to property/token rows in the Styles Inspector.
    pub style_filter: LocalSignal<String>,
    /// Optional live value previews for Signals/Memos (`nv.reactive_values` plugin).
    pub reactive_values: LocalSignal<ReactiveValueMap>,
    /// Active filter chip in the Reactive Graph Panel.
    pub reactive_filter: LocalSignal<ReactiveFilter>,
    /// Selected Signal / Memo / Effect in the Reactive Graph Panel.
    pub selected_reactive: LocalSignal<Option<ReactiveNodeRef>>,
    /// Frame/layout/paint/GPU waterfall & texture/font atlas memory diagnostics.
    pub perf: LocalSignal<PerfMemorySnapshot>,
    /// Selected frame index in the Performance waterfall.
    pub selected_frame: LocalSignal<Option<u64>>,
    /// Live or projected OS accessibility tree snapshot for side-by-side comparison.
    pub os_a11y: LocalSignal<OsA11yTreeSnapshot>,
    /// When `true`, filters the A11y comparison table to divergent rows only.
    pub a11y_diffs_only: LocalSignal<bool>,
}

impl DevToolsState {
    /// Creates a new [`DevToolsState`] bound to `transport`, starting in Mode B (`Right` docked)
    /// by default, and performs an initial tree + warnings refresh.
    pub fn new(
        transport: SharedTransport,
        initial_dock: DevToolsDockMode,
        callbacks: DevToolsCallbacks,
    ) -> Self {
        let initial_remote = callbacks.initial_remote.clone().unwrap_or_default();
        let initial_url = initial_remote.url.clone();
        let state = Self {
            transport,
            callbacks,
            source: SourceEditing::new(),
            dock_mode: LocalSignal::new(initial_dock),
            active_tab: LocalSignal::new(DevToolsTab::Elements),
            dark_mode: LocalSignal::new(true),
            search_query: LocalSignal::new(String::new()),
            tree: LocalSignal::new(None),
            collapsed: LocalSignal::new(BTreeSet::new()),
            selected_id: LocalSignal::new(None),
            tree_reveal: LocalSignal::new((0, None)),
            hovered_id: LocalSignal::new(None),
            detail: LocalSignal::new(None),
            show_defaults: LocalSignal::new(false),
            overlay_flags: LocalSignal::new(0),
            warnings: LocalSignal::new(Vec::new()),
            reactivity: LocalSignal::new(ReactiveGraphWire::default()),
            a11y: LocalSignal::new(A11yAuditSnapshot::default()),
            timeline: LocalSignal::new(TimelineSnapshot::default()),
            plugins: LocalSignal::new(Vec::new()),
            plugin_frame: LocalSignal::new(None),
            node_plugin_frames: LocalSignal::new(Vec::new()),
            editing: LocalSignal::new(None),
            edit_gen: LocalSignal::new(0),
            status_error: LocalSignal::new(None),
            status_note: LocalSignal::new(None),
            remote_info: LocalSignal::new(initial_remote),
            remote_url_draft: LocalSignal::new(initial_url),
            remote_url_gen: LocalSignal::new(0),
            style_filter: LocalSignal::new(String::new()),
            reactive_values: LocalSignal::new(ReactiveValueMap::default()),
            reactive_filter: LocalSignal::new(ReactiveFilter::All),
            selected_reactive: LocalSignal::new(None),
            perf: LocalSignal::new(PerfMemorySnapshot::default()),
            selected_frame: LocalSignal::new(None),
            os_a11y: LocalSignal::new(OsA11yTreeSnapshot::default()),
            a11y_diffs_only: LocalSignal::new(false),
        };
        state.refresh();
        state
    }

    /// Sends one [`DevToolsRequest`] over the bound [`DevToolsTransport`].
    pub fn request(&self, req: &DevToolsRequest) -> DevToolsResponse {
        match self.transport.try_borrow_mut() {
            Ok(mut t) => t.send(req),
            Err(_) => DevToolsResponse::Error {
                code: 503,
                message: "devtools transport busy (re-entrant call)".to_owned(),
            },
        }
    }

    /// Refreshes the element tree, layout warnings, and (if selected) full node details.
    pub fn refresh(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        let started = std::time::Instant::now();
        match self.request(&DevToolsRequest::GetTree {
            root: None,
            max_depth: 0,
        }) {
            DevToolsResponse::Tree(snap) => {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let rtt_us = started.elapsed().as_micros() as u64;
                    let mut info = untrack(|| self.remote_info.get());
                    if !info.url.is_empty()
                        || untrack(|| self.dock_mode.get()) == DevToolsDockMode::Detached
                    {
                        info.last_rtt_us = Some(rtt_us.max(1));
                        info.status = crate::remote::ConnectionStatus::Connected;
                        self.remote_info.set(info);
                    }
                }
                self.source_refreshed();
                self.overlay_flags.set(snap.overlay_flags.bits());
                let cur_sel = untrack(|| self.selected_id.get());
                let next_sel = self.apply_tree_refresh_selection(snap, cur_sel);
                self.status_error.set(None);
                if next_sel != cur_sel {
                    self.selected_id.set(next_sel);
                }
                if let Some(id) = next_sel {
                    self.fetch_detail(id);
                } else {
                    self.detail.set(None);
                    self.editing.set(None);
                }
            }
            DevToolsResponse::Error { code, message } => {
                if code == 503 {
                    self.mark_remote_disconnected(message.clone());
                }
                self.status_error.set(Some(message));
            }
            _ => {}
        }

        if let DevToolsResponse::Warnings(list) = self.request(&DevToolsRequest::GetWarnings) {
            self.warnings.set(list);
        }
        self.refresh_reactivity();
        self.refresh_a11y();
        self.refresh_timeline();
        self.refresh_plugins();
        self.sync_component_page_status();
    }

    /// Refreshes the live reactivity causality graph (`GetReactivityGraph`) and value previews.
    pub fn refresh_reactivity(&self) {
        if let DevToolsResponse::ReactivityGraph(g) =
            self.request(&DevToolsRequest::GetReactivityGraph)
        {
            self.reactivity.set(g);
        }
        self.refresh_reactive_values();
    }

    /// Refreshes the live semantic A11y tree, WCAG audit (`GetA11yAudit`), and OS a11y parity tree.
    pub fn refresh_a11y(&self) {
        if let DevToolsResponse::A11yAudit(a) = self.request(&DevToolsRequest::GetA11yAudit) {
            self.a11y.set(a);
        }
        self.refresh_os_a11y();
    }

    /// Refreshes the animation/recomposition timeline (`GetTimeline`) and perf/memory diagnostics.
    pub fn refresh_timeline(&self) {
        if let DevToolsResponse::Timeline(t) = self.request(&DevToolsRequest::GetTimeline) {
            self.timeline.set(t);
        }
        self.refresh_perf();
    }

    /// Sends a [`DevToolsRequest::SetTimeControl`] command and refreshes the Timeline snapshot.
    pub fn set_time_control(
        &self,
        paused: Option<bool>,
        time_scale: Option<f32>,
        step_ms: Option<f32>,
    ) {
        match self.request(&DevToolsRequest::SetTimeControl {
            paused,
            time_scale,
            step_ms,
        }) {
            DevToolsResponse::Ack { message, .. } => {
                self.status_error.set(None);
                self.status_note.set(Some(message));
                self.refresh_timeline();
            }
            DevToolsResponse::Error { message, .. } => {
                self.status_error.set(Some(message));
            }
            _ => {}
        }
    }

    /// Switches to the `Elements` tab and selects `node_id`.
    pub fn jump_to_node(&self, node_id: u32) {
        self.active_tab.set(DevToolsTab::Elements);
        self.select_node(node_id);
    }

    /// Fetches [`NodeDetailInfo`] for `node_id` without changing host overlay selection.
    pub fn fetch_detail(&self, node_id: u32) {
        let include_defaults = untrack(|| self.show_defaults.get());
        match self.request(&DevToolsRequest::GetNodeDetail {
            node_id,
            include_defaults,
        }) {
            DevToolsResponse::NodeDetail(d) => {
                self.detail.set(Some(d.clone()));
                self.status_error.set(None);
                self.read_source(d);
                self.refresh_node_plugin_sections(node_id);
            }
            DevToolsResponse::Error { code, message } => {
                self.detail.set(None);
                self.editing.set(None);
                if code == 503 {
                    self.mark_remote_disconnected(message.clone());
                }
                self.status_error.set(Some(message));
            }
            _ => {}
        }
    }

    /// Selects `node_id`, pins it in the host overlay, expands its ancestors, and loads its detail.
    pub fn select_node(&self, node_id: u32) {
        self.prepare_tree_reveal(node_id);
        self.pin_tree_row(node_id);
    }

    /// A pointer press already targets a visible row. Leave manual scroll alone.
    pub(crate) fn pin_tree_row(&self, node_id: u32) {
        self.clear_pending_focus();
        self.selected_id.set(Some(node_id));
        self.editing.set(None);
        // A tree selection updates the pin without opening the inspector
        // over the dock. Picker completion and toolbar toggles own the flags.
        let _ = self.request(&DevToolsRequest::SetOverlay {
            flags: None,
            selected: Some(Some(node_id)),
            hovered: None,
        });
        self.fetch_detail(node_id);
        self.on_selection_changed_for_component_page();
    }

    /// Highlights `node_id` (or clears hover on `None`) on the host overlay.
    pub fn hover_node(&self, node_id: Option<u32>) {
        if untrack(|| self.hovered_id.get()) == node_id {
            return;
        }
        self.hovered_id.set(node_id);
        let _ = self.request(&DevToolsRequest::SetOverlay {
            flags: None,
            selected: None,
            hovered: Some(node_id),
        });
    }

    /// Called by a host when the user picks an element directly on the app canvas.
    pub fn on_external_pick(&self, node_id: u32) {
        self.active_tab.set(DevToolsTab::Elements);
        self.refresh();
        self.clear_pending_focus();
        self.prepare_tree_reveal(node_id);
        self.selected_id.set(Some(node_id));
        self.editing.set(None);
        self.fetch_detail(node_id);
        self.on_selection_changed_for_component_page();
    }

    /// Performs a protocol [`DevToolsRequest::HitTest`] at logical `(x, y)` on the inspected app
    /// and selects the resulting node when hit.
    pub fn pick_at(&self, x: f32, y: f32) -> Option<u32> {
        if let DevToolsResponse::HitTest(hit) =
            self.request(&DevToolsRequest::HitTest { x, y, select: true })
            && let Some(id) = hit.hit_node
        {
            let cur_flags = untrack(|| self.overlay_flags.get());
            if cur_flags & OVERLAY_PICKER != 0 {
                let cleared = (cur_flags & !OVERLAY_PICKER) | OVERLAY_BOX_MODEL;
                let _ = self.request(&DevToolsRequest::SetOverlay {
                    flags: Some(cleared),
                    selected: Some(Some(id)),
                    hovered: Some(None),
                });
                self.overlay_flags.set(cleared);
            }
            self.on_external_pick(id);
            return Some(id);
        }
        None
    }

    /// Toggles one `InspectorFlags` bit (e.g. [`OVERLAY_BOX_MODEL`], [`OVERLAY_PICKER`]).
    pub fn toggle_overlay_flag(&self, bit: u8) {
        let next = untrack(|| self.overlay_flags.get()) ^ bit;
        let _ = self.request(&DevToolsRequest::SetOverlay {
            flags: Some(next),
            selected: None,
            hovered: None,
        });
        self.overlay_flags.set(next);
    }

    /// Toggles expand/collapse state of `node_id` in the Elements tree.
    pub fn toggle_collapse(&self, node_id: u32) {
        let mut set = untrack(|| self.collapsed.get());
        if !set.remove(&node_id) {
            set.insert(node_id);
        }
        self.collapsed.set(set);
    }

    /// Ensures every ancestor of `node_id` is expanded so `node_id` is visible in the tree.
    pub fn expand_ancestors(&self, node_id: u32) {
        let ancestors: Vec<u32> = untrack(|| {
            let mut out = Vec::new();
            let Some(tree) = self.tree.get() else {
                return out;
            };
            let parent_map: BTreeMap<u32, u32> = tree
                .nodes
                .iter()
                .map(|n| (n.node_id.raw(), n.parent_id.raw()))
                .collect();
            let mut cur = node_id;
            for _ in 0..128 {
                let Some(&p) = parent_map.get(&cur) else {
                    break;
                };
                if p == 0 || p == cur {
                    break;
                }
                out.push(p);
                cur = p;
            }
            out
        });
        if !ancestors.is_empty() {
            let mut set = untrack(|| self.collapsed.get());
            for a in ancestors {
                set.remove(&a);
            }
            self.collapsed.set_if_changed(set);
        }
    }

    /// Toggles whether compile-time default fields are fetched for `GetNodeDetail`.
    pub fn toggle_show_defaults(&self) {
        let next = !untrack(|| self.show_defaults.get());
        self.show_defaults.set(next);
        if let Some(id) = untrack(|| self.selected_id.get()) {
            self.fetch_detail(id);
        }
    }

    /// Opens inline editing for `(table, field)` pre-populated with `initial`.
    pub fn begin_edit(&self, table: String, field: String, initial: String) {
        self.editing.set(Some(FieldEditDraft {
            table,
            field,
            draft: initial,
        }));
        let next_gen = untrack(|| self.edit_gen.get()).wrapping_add(1);
        self.edit_gen.set(next_gen);
        self.status_error.set(None);
    }

    /// Updates the in-progress inline edit draft string.
    pub fn update_edit_draft(&self, draft: String) {
        if let Some(mut cur) = untrack(|| self.editing.get()) {
            cur.draft = draft;
            self.editing.set(Some(cur));
        }
    }

    /// Cancels inline field editing without clobbering unrelated transport errors.
    pub fn cancel_edit(&self) {
        if untrack(|| self.editing.get().is_some()) {
            self.editing.set(None);
            if matches!(
                untrack(|| self.remote_info.get().status),
                crate::remote::ConnectionStatus::Connected
            ) {
                self.status_error.set(None);
            }
        }
    }

    /// Applies an ephemeral live [`DevToolsRequest::SetFieldOverride`] on the selected node.
    pub fn apply_override(&self, table: &str, field: &str, raw_text: &str) -> bool {
        let Some(node_id) = untrack(|| self.selected_id.get()) else {
            return false;
        };
        match self.request(&DevToolsRequest::SetFieldOverride {
            node_id,
            table: table.to_owned(),
            field: field.to_owned(),
            value: WireValue::None,
            raw_text: Some(raw_text.to_owned()),
        }) {
            DevToolsResponse::Ack { ok: true, message } => {
                self.editing.set(None);
                self.status_error.set(None);
                self.status_note.set(Some(message));
                self.refresh();
                true
            }
            DevToolsResponse::Error { message, .. } => {
                self.status_error.set(Some(message));
                false
            }
            DevToolsResponse::Ack { ok: false, message } => {
                self.status_error.set(Some(message));
                false
            }
            _ => false,
        }
    }

    /// Reverts ephemeral overrides for the selected node (or all nodes when `all == true`).
    pub fn reset_overrides(&self, all: bool) {
        let node_id = if all {
            None
        } else {
            untrack(|| self.selected_id.get())
        };
        match self.request(&DevToolsRequest::ResetOverrides { node_id }) {
            DevToolsResponse::Ack { message, .. } => {
                self.editing.set(None);
                self.status_error.set(None);
                self.status_note.set(Some(message));
                self.refresh();
            }
            DevToolsResponse::Error { message, .. } => {
                self.status_error.set(Some(message));
            }
            _ => {}
        }
    }

    /// Toggles a forced pseudo-state bit (`PSEUDO_*`) on the currently selected node.
    pub fn toggle_forced_pseudo(&self, bit: u8) {
        let Some(detail) = untrack(|| self.detail.get()) else {
            return;
        };
        let next = detail.forced_pseudo ^ bit;
        match self.request(&DevToolsRequest::SetForcedPseudo {
            node_id: detail.node_id.raw(),
            pseudo_mask: next,
        }) {
            DevToolsResponse::Ack { message, .. } => {
                self.status_error.set(None);
                self.status_note.set(Some(message));
                self.fetch_detail(detail.node_id.raw());
            }
            DevToolsResponse::Error { message, .. } => {
                self.status_error.set(Some(message));
            }
            _ => {}
        }
    }

    /// Switches between Mode B (`Right` / `Bottom`) and Mode A (`Detached`) and notifies the host.
    pub fn set_dock_mode(&self, mode: DevToolsDockMode) {
        self.dock_mode.set(mode);
        if let Some(cb) = self.callbacks.on_dock_change.as_ref() {
            cb(mode);
        }
    }

    /// Requests closing the DevTools UI.
    pub fn close(&self) {
        self.cancel_source();
        if let Some(cb) = self.callbacks.on_close.as_ref() {
            cb();
        }
    }

    pub(crate) fn source_fn(&self) -> Option<SourceFn> {
        self.callbacks.source.clone()
    }

    pub(crate) fn reconnect_fn(&self) -> Option<ReconnectFn> {
        self.callbacks.on_reconnect.clone()
    }

    pub(crate) fn has_close_callback(&self) -> bool {
        self.callbacks.on_close.is_some()
    }

    pub(crate) fn callbacks(&self) -> &DevToolsCallbacks {
        &self.callbacks
    }
}
