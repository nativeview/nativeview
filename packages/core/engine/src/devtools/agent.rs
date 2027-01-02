//! Host-agnostic DevTools protocol agent (`devtools` feature).
//!
//! Processes [`DevToolsRequest`] messages against any live [`NodeStore`] (Skia desktop, Web DOM,
//! headless/`SurfaceRuntime`, TUI) without requiring a specific layout engine, while allowing
//! layout-backed hosts to supply box-model edges, stacking reasons, warnings, and hit-testing.

use std::collections::BTreeMap;

use nativeview_abi::NodeId;
use nativeview_store::inspect::{OverrideLedger, read_node_tables};
use nativeview_store::{MAX_TREE_DEPTH, NodeStore, Transaction};
use nativeview_tables::tables::TextContent;

use super::a11y::compute_a11y_audit;
use super::component_page::{ComponentPageRequest, ComponentPageStatus};
use super::diagnostics::{
    ActiveAnimationInfo, ReactiveGraphWire, StepMs, TimeControlState, TimelineMs, TimelineSnapshot,
};
use super::origin::NodeOrigin;
use super::overrides::{apply_field_override, reset_overrides};
use super::plugin::PluginRegistry;
use super::types::{
    DevToolsRequest, DevToolsResponse, HitTestResult, NodeDetailInfo, OverlayFlags, TreeNodeInfo,
    TreeSnapshot, WarningEntry, WireTableSnapshot,
};
use super::{NodeDiagnostics, NodeHeatInfo, primary_table_name, test_id_of, truncate_preview};
use crate::semantics::{SemanticStyleOracle, StaticSemanticOracle};
use crate::{LayoutRect, StoreBackend, StoreWireReplica, Viewport};

/// Mutable scene-store adapter passed to [`DevToolsAgent::handle`].
pub trait DevToolsStore {
    /// Borrows the current committed [`NodeStore`].
    fn store(&self) -> &NodeStore;

    /// Executes `f` inside a live [`Transaction`] and commits any resulting mutations into the host.
    fn edit(&mut self, f: &mut dyn FnMut(&mut Transaction<'_>)) -> Result<(), String>;
}

impl<B: StoreBackend> DevToolsStore for StoreWireReplica<B> {
    #[inline]
    fn store(&self) -> &NodeStore {
        StoreWireReplica::store(self)
    }

    #[inline]
    fn edit(&mut self, f: &mut dyn FnMut(&mut Transaction<'_>)) -> Result<(), String> {
        self.edit_and_commit(|tx| f(tx))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// Host-supplied read callbacks passed into [`DevToolsAgent::handle`].
pub struct DevToolsContext<'a> {
    /// Current surface logical viewport and HiDPI scale.
    pub viewport: Viewport,
    /// Active post-scene `InspectorFlags` bitmask.
    pub overlay_flags: OverlayFlags,
    /// Currently selected/pinned node in the host overlay.
    pub selected_node: Option<NodeId>,
    /// Currently hovered node in the host overlay.
    pub hovered_node: Option<NodeId>,
    /// Returns the laid-out border box for a node, if available.
    pub layout_of: &'a dyn Fn(NodeId) -> Option<LayoutRect>,
    /// What the host's style cascade says about a node, so that a node which a rule hides is judged
    /// as hidden.
    pub styles: &'a dyn SemanticStyleOracle,
    /// Returns the host's effective solid background, if available.
    pub background_of: &'a dyn Fn(&NodeStore, NodeId) -> Option<nativeview_store::Rgba>,
    /// Returns box-model edges, warnings, and stacking reasons for a node, if available.
    pub diagnostics_of: &'a dyn Fn(&NodeStore, NodeId, Option<LayoutRect>) -> NodeDiagnostics,
    /// Performs pointer hit-testing in logical surface coordinates against `store`.
    pub hit_test: &'a dyn Fn(&NodeStore, f32, f32) -> Option<NodeId>,
    /// Returns dirty/recomposition heat stats for a node, if tracked.
    pub heat_of: &'a dyn Fn(NodeId) -> NodeHeatInfo,
    /// Returns where each node comes from, with the places of its fields when the flag is set. An app
    /// in a library of its own is asked once per call.
    pub origins_of: &'a dyn Fn(&[NodeId], bool) -> Vec<NodeOrigin>,
    /// Returns the live reactivity causality graph (`Signal -> Memo -> Effect -> Node`) and flushes.
    pub reactivity_graph: &'a dyn Fn() -> ReactiveGraphWire,
    /// Returns active animations/transitions reported by the host motion clock.
    pub animations: &'a dyn Fn() -> Vec<ActiveAnimationInfo>,
    /// Handles a live in-app Component Page overlay request.
    pub component_page: &'a dyn Fn(&ComponentPageRequest) -> Result<ComponentPageStatus, String>,
}

impl DevToolsContext<'_> {
    fn origin_of(&self, node: NodeId, fields: bool) -> NodeOrigin {
        (self.origins_of)(&[node], fields).pop().unwrap_or_default()
    }
}

/// Read-only [`DevToolsStore`] wrapper for hosts serving non-mutating queries (`GetTree`,
/// `GetNodeDetail`, `HitTest`, `GetWarnings`, `SetOverlay`, `SetForcedPseudo`).
pub struct ReadOnlyStore<'a>(pub &'a NodeStore);

impl DevToolsStore for ReadOnlyStore<'_> {
    #[inline]
    fn store(&self) -> &NodeStore {
        self.0
    }

    #[inline]
    fn edit(&mut self, _: &mut dyn FnMut(&mut Transaction<'_>)) -> Result<(), String> {
        Err("read-only store".into())
    }
}

impl DevToolsContext<'static> {
    /// Minimal no-op context for mutation-only requests (`SetFieldOverride`, `ResetOverrides`).
    #[inline]
    pub fn noop(viewport: Viewport) -> Self {
        Self {
            viewport,
            overlay_flags: OverlayFlags::EMPTY,
            selected_node: None,
            hovered_node: None,
            layout_of: &|_| None,
            styles: &StaticSemanticOracle,
            background_of: &|_, _| None,
            diagnostics_of: &|_, _, _| NodeDiagnostics::default(),
            hit_test: &|_, _, _| None,
            heat_of: &|_| NodeHeatInfo::default(),
            origins_of: &|nodes, _| vec![NodeOrigin::default(); nodes.len()],
            reactivity_graph: &ReactiveGraphWire::default,
            animations: &Vec::new,
            component_page: &|_| Err("component page is unavailable on this host".to_owned()),
        }
    }
}

/// Side effects requested by [`DevToolsAgent::handle`] for the host shell to apply.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct DevToolsEffects {
    /// Updated `InspectorFlags` bitmask to apply to the host overlay.
    pub overlay_flags: Option<OverlayFlags>,
    /// Updated selected/pinned node in the host overlay.
    pub selected_node: Option<Option<NodeId>>,
    /// Updated hovered node in the host overlay.
    pub hovered_node: Option<Option<NodeId>>,
    /// True when the agent mutated `NodeStore` (override set/reset) and the host should repaint.
    pub mutated_store: bool,
    /// Updated forced pseudo-state `(node, pseudo_mask)` if changed.
    pub forced_pseudo: Option<(NodeId, u8)>,
    /// Updated animation/frame playback control state if changed.
    pub time_control: Option<TimeControlState>,
    /// Optional single-frame scrub step in milliseconds requested by `SetTimeControl`.
    pub step_ms: Option<StepMs>,
    /// True when the in-app Component Page overlay opened, closed, or changed surroundings.
    pub component_page_changed: bool,
}

/// Stateful per-surface DevTools agent tracking ephemeral overrides, forced pseudo-states, and
/// timeline playback controls.
#[derive(Debug, Default)]
pub struct DevToolsAgent {
    overrides: OverrideLedger,
    forced_pseudo: BTreeMap<NodeId, u8>,
    time_control: TimeControlState,
    pub(crate) plugins: PluginRegistry,
}

impl DevToolsAgent {
    /// Creates an empty agent with zero eager allocations.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the forced pseudo-state bitmask (`PSEUDO_*`) currently active on `node`.
    #[inline]
    pub fn forced_pseudo_of(&self, node: NodeId) -> u8 {
        self.forced_pseudo.get(&node).copied().unwrap_or(0)
    }

    /// Borrows the active [`OverrideLedger`].
    #[inline]
    pub fn overrides(&self) -> &OverrideLedger {
        &self.overrides
    }

    /// Returns the current animation/frame [`TimeControlState`].
    #[inline]
    pub fn time_control(&self) -> TimeControlState {
        self.time_control
    }

    /// Clears all session overrides, forced pseudo-states, and time controls (e.g. on full reload).
    pub fn reset_session(&mut self) {
        self.overrides.clear();
        self.forced_pseudo.clear();
        self.time_control = TimeControlState::default();
    }

    /// Decodes a binary `NV_DEVTOOLS` request, executes it, and encodes the binary response.
    pub fn handle_bytes<S: DevToolsStore + ?Sized>(
        &mut self,
        raw_req: &[u8],
        store_host: &mut S,
        ctx: &DevToolsContext<'_>,
    ) -> (Vec<u8>, DevToolsEffects) {
        let (resp, effects) = match DevToolsRequest::from_bytes(raw_req) {
            Ok(req) => self.handle(&req, store_host, ctx),
            Err(err) => (
                DevToolsResponse::Error {
                    code: 400,
                    message: format!("invalid devtools request: {err}"),
                },
                DevToolsEffects::default(),
            ),
        };
        let bytes = resp.to_bytes().unwrap_or_else(|e| {
            DevToolsResponse::Error {
                code: 500,
                message: format!("failed to encode devtools response: {e}"),
            }
            .to_bytes()
            .unwrap_or_default()
        });
        (bytes, effects)
    }

    /// Executes one decoded [`DevToolsRequest`] against `store_host` and `ctx`.
    pub fn handle<S: DevToolsStore + ?Sized>(
        &mut self,
        req: &DevToolsRequest,
        store_host: &mut S,
        ctx: &DevToolsContext<'_>,
    ) -> (DevToolsResponse, DevToolsEffects) {
        {
            let store = store_host.store();
            self.overrides.prune_dead(store);
            self.forced_pseudo.retain(|&id, _| store.is_live(id));
        }

        let mut effects = DevToolsEffects::default();
        if let Some(resp) = self.handle_plugin_request(req, store_host.store(), ctx) {
            return (resp, effects);
        }
        let resp = match req {
            DevToolsRequest::GetTree { root, max_depth } => {
                self.handle_get_tree(store_host.store(), ctx, *root, *max_depth)
            }
            DevToolsRequest::GetNodeDetail {
                node_id,
                include_defaults,
            } => self.handle_node_detail(store_host.store(), ctx, *node_id, *include_defaults),
            DevToolsRequest::HitTest { x, y, select } => {
                self.handle_hit_test(store_host.store(), ctx, *x, *y, *select, &mut effects)
            }
            DevToolsRequest::GetWarnings => self.handle_get_warnings(store_host.store(), ctx),
            DevToolsRequest::SetOverlay {
                flags,
                selected,
                hovered,
            } => {
                effects.overlay_flags = flags.map(OverlayFlags);
                effects.selected_node = selected.map(|o| o.and_then(NodeId::from_raw));
                effects.hovered_node = hovered.map(|o| o.and_then(NodeId::from_raw));
                DevToolsResponse::Ack {
                    ok: true,
                    message: "overlay updated".to_owned(),
                }
            }
            DevToolsRequest::SetFieldOverride {
                node_id,
                table,
                field,
                value,
                raw_text,
            } => apply_field_override(
                &mut self.overrides,
                store_host,
                *node_id,
                table,
                field,
                value,
                raw_text.as_deref(),
                &mut effects,
            ),
            DevToolsRequest::Source(_) => super::source::not_in_the_app(),
            DevToolsRequest::SetComponentPage(cp_req) => match (ctx.component_page)(cp_req) {
                Ok(status) => {
                    if !matches!(cp_req, ComponentPageRequest::Status) {
                        effects.component_page_changed = true;
                    }
                    DevToolsResponse::ComponentPage(status)
                }
                Err(message) => DevToolsResponse::Error { code: 400, message },
            },
            DevToolsRequest::ResetOverrides { node_id } => reset_overrides(
                &mut self.overrides,
                store_host,
                node_id.map(NodeId::from_raw_or_null),
                &mut effects,
            ),
            DevToolsRequest::SetForcedPseudo {
                node_id,
                pseudo_mask,
            } => {
                let Some(id) = NodeId::from_raw(*node_id) else {
                    return (
                        DevToolsResponse::Error {
                            code: 400,
                            message: "invalid node id 0".to_owned(),
                        },
                        effects,
                    );
                };
                if !store_host.store().is_live(id) {
                    return (
                        DevToolsResponse::Error {
                            code: 404,
                            message: format!("node {node_id} is not live"),
                        },
                        effects,
                    );
                }
                if *pseudo_mask == 0 {
                    self.forced_pseudo.remove(&id);
                } else {
                    self.forced_pseudo.insert(id, *pseudo_mask);
                }
                effects.forced_pseudo = Some((id, *pseudo_mask));
                DevToolsResponse::Ack {
                    ok: true,
                    message: format!("forced pseudo=0x{pseudo_mask:02x} on node {node_id}"),
                }
            }
            DevToolsRequest::GetReactivityGraph => {
                DevToolsResponse::ReactivityGraph((ctx.reactivity_graph)())
            }
            DevToolsRequest::GetA11yAudit => {
                DevToolsResponse::A11yAudit(compute_a11y_audit(store_host.store(), ctx))
            }
            DevToolsRequest::GetTimeline => {
                let graph = (ctx.reactivity_graph)();
                let animations = (ctx.animations)();
                DevToolsResponse::Timeline(TimelineSnapshot {
                    time_control: self.time_control,
                    animations,
                    flushes: graph.flushes,
                })
            }
            DevToolsRequest::SetTimeControl {
                paused,
                time_scale,
                step_ms,
            } => {
                if let Some(p) = *paused {
                    self.time_control.paused = p;
                }
                if let Some(scale) = *time_scale {
                    if !scale.is_finite() || scale <= 0.0 {
                        return (
                            DevToolsResponse::Error {
                                code: 400,
                                message: format!("invalid time_scale {scale}"),
                            },
                            effects,
                        );
                    }
                    self.time_control.time_scale = scale.clamp(0.05, 8.0);
                }
                if let Some(ms) = *step_ms {
                    if !ms.is_finite() || ms < 0.0 {
                        return (
                            DevToolsResponse::Error {
                                code: 400,
                                message: format!("invalid step_ms {ms}"),
                            },
                            effects,
                        );
                    }
                    self.time_control.elapsed_ms =
                        TimelineMs(self.time_control.elapsed_ms.raw() + f64::from(ms));
                    effects.step_ms = Some(StepMs(ms));
                }
                effects.time_control = Some(self.time_control);
                DevToolsResponse::Ack {
                    ok: true,
                    message: format!(
                        "time paused={} scale={:.2}x elapsed={:.1}ms",
                        self.time_control.paused,
                        self.time_control.time_scale,
                        self.time_control.elapsed_ms.raw()
                    ),
                }
            }
            DevToolsRequest::ListPlugins
            | DevToolsRequest::GetPluginSnapshot { .. }
            | DevToolsRequest::InvokePluginAction { .. }
            | DevToolsRequest::MountPluginUi { .. }
            | DevToolsRequest::PollPluginUi { .. }
            | DevToolsRequest::DispatchPluginUiEvent { .. }
            | DevToolsRequest::RenderPluginNodeSection { .. } => unreachable!(),
        };
        (resp, effects)
    }

    fn handle_get_tree(
        &self,
        store: &NodeStore,
        ctx: &DevToolsContext<'_>,
        root: Option<u32>,
        max_depth: u16,
    ) -> DevToolsResponse {
        let root_id = match root {
            Some(raw) => match NodeId::from_raw(raw) {
                Some(id) if store.is_live(id) => id,
                _ => {
                    return DevToolsResponse::Error {
                        code: 404,
                        message: format!("root node {raw} is not live"),
                    };
                }
            },
            None => NodeId::ROOT,
        };
        let depth_cap = if max_depth == 0 {
            MAX_TREE_DEPTH
        } else {
            usize::from(max_depth).min(MAX_TREE_DEPTH)
        };

        let mut nodes = Vec::new();
        let mut stack: Vec<(NodeId, u16)> = vec![(root_id, 0)];
        while let Some((id, depth)) = stack.pop() {
            if !store.is_live(id) {
                continue;
            }
            let parent_id = store.parent(id).unwrap_or(NodeId::NULL);
            let children = store.children(id);
            let primary_table = primary_table_name(store, id);
            let test_id = test_id_of(store, id);
            let text_preview = store
                .try_row::<TextContent>(id)
                .map(|r| truncate_preview(r.text()))
                .filter(|s| !s.is_empty());
            let rect = (ctx.layout_of)(id);
            let diag = (ctx.diagnostics_of)(store, id, rect);
            let heat = (ctx.heat_of)(id);

            nodes.push(TreeNodeInfo {
                node_id: id,
                parent_id,
                depth,
                child_count: children.len() as u32,
                primary_table,
                component: None,
                test_id,
                text_preview,
                place: None,
                component_used: None,
                rect,
                warnings: diag.warnings,
                dirty_commits: heat.dirty_commits,
                has_overrides: self.overrides.has_overrides(id),
            });

            if usize::from(depth) < depth_cap {
                for &child in children.iter().rev() {
                    stack.push((child, depth.saturating_add(1)));
                }
            }
        }
        let ids: Vec<NodeId> = nodes
            .iter()
            .filter(|n| !n.node_id.is_null())
            .map(|n| n.node_id)
            .collect();
        let mut comp_chains: BTreeMap<u32, Vec<super::origin::ComponentUse>> = BTreeMap::new();
        for (node, origin) in nodes.iter_mut().zip((ctx.origins_of)(&ids, false)) {
            let parent_chain = comp_chains
                .get(&node.parent_id.raw())
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let prefix = parent_chain
                .iter()
                .zip(&origin.components)
                .take_while(|(a, b)| a.name == b.name && a.defined == b.defined && a.used == b.used)
                .count();
            if prefix < origin.components.len() {
                node.component_used = origin.components[prefix..]
                    .iter()
                    .find_map(|c| c.used.clone());
            }
            node.component = origin.component().map(str::to_owned);
            node.place = origin.place;
            comp_chains.insert(node.node_id.raw(), origin.components);
        }

        DevToolsResponse::Tree(TreeSnapshot {
            viewport_w: ctx.viewport.width,
            viewport_h: ctx.viewport.height,
            scale_factor: ctx.viewport.scale_factor,
            total_live_nodes: store.live_nodes().count() as u32,
            overlay_flags: ctx.overlay_flags,
            selected_node: ctx.selected_node.map(NodeId::raw),
            hovered_node: ctx.hovered_node.map(NodeId::raw),
            nodes,
        })
    }

    fn handle_node_detail(
        &self,
        store: &NodeStore,
        ctx: &DevToolsContext<'_>,
        raw_id: u32,
        include_defaults: bool,
    ) -> DevToolsResponse {
        let Some(id) = NodeId::from_raw(raw_id) else {
            return DevToolsResponse::Error {
                code: 400,
                message: "invalid node id 0".to_owned(),
            };
        };
        if !store.is_live(id) {
            return DevToolsResponse::Error {
                code: 404,
                message: format!("node {raw_id} is not live"),
            };
        }

        let parent_id = store.parent(id).unwrap_or(NodeId::NULL);
        let children = store.children(id).iter().map(|c| c.raw()).collect();
        let primary_table = primary_table_name(store, id);
        let test_id = test_id_of(store, id);
        let rect = (ctx.layout_of)(id);
        let diag = (ctx.diagnostics_of)(store, id, rect);
        let heat = (ctx.heat_of)(id);
        let mut origin = ctx.origin_of(id, true);
        let mut tables: Vec<WireTableSnapshot> = read_node_tables(store, id, include_defaults)
            .iter()
            .map(WireTableSnapshot::from)
            .collect();
        for table in &mut tables {
            for field in &mut table.fields {
                field.places = origin.take_places(table.key, &field.name);
            }
        }
        let overridden_fields = self
            .overrides
            .overridden_fields(id)
            .into_iter()
            .map(|(k, f)| (k.0, f))
            .collect();

        DevToolsResponse::NodeDetail(NodeDetailInfo {
            node_id: id,
            parent_id,
            children,
            primary_table,
            test_id,
            components: origin.components,
            place: origin.place,
            rect,
            box_edges: diag.box_edges,
            warnings: diag.warnings,
            stacking_reasons: diag.stacking_reasons,
            z_index: diag.z_index,
            dirty_commits: heat.dirty_commits,
            paint_reemits: heat.paint_reemits,
            layout_commits: heat.layout_commits,
            forced_pseudo: self.forced_pseudo_of(id),
            overridden_fields,
            tables,
        })
    }

    fn handle_hit_test(
        &self,
        store: &NodeStore,
        ctx: &DevToolsContext<'_>,
        x: f32,
        y: f32,
        select: bool,
        effects: &mut DevToolsEffects,
    ) -> DevToolsResponse {
        let hit = (ctx.hit_test)(store, x, y).filter(|&id| store.is_live(id));
        if select {
            effects.selected_node = Some(hit);
        }
        let mut ancestors = Vec::new();
        if let Some(mut cur) = hit {
            for _ in 0..MAX_TREE_DEPTH {
                ancestors.push(cur.raw());
                match store.parent(cur) {
                    Some(p) if p != cur => cur = p,
                    _ => break,
                }
            }
            ancestors.reverse();
        }
        let origin = hit.map_or_else(NodeOrigin::default, |id| ctx.origin_of(id, false));
        let rect = hit.and_then(|id| (ctx.layout_of)(id));
        DevToolsResponse::HitTest(HitTestResult {
            hit_node: hit.map(NodeId::raw),
            ancestors,
            components: origin.components,
            place: origin.place,
            rect,
        })
    }

    fn handle_get_warnings(
        &self,
        store: &NodeStore,
        ctx: &DevToolsContext<'_>,
    ) -> DevToolsResponse {
        let mut list = Vec::new();
        for id in store.live_nodes() {
            let rect = (ctx.layout_of)(id);
            let diag = (ctx.diagnostics_of)(store, id, rect);
            if diag.warnings != 0 {
                let test_id = test_id_of(store, id);
                list.push(WarningEntry {
                    node_id: id,
                    primary_table: primary_table_name(store, id),
                    component: None,
                    test_id,
                    place: None,
                    warnings: diag.warnings,
                    rect,
                });
            }
        }
        let ids: Vec<NodeId> = list
            .iter()
            .filter(|w| !w.node_id.is_null())
            .map(|w| w.node_id)
            .collect();
        for (entry, origin) in list.iter_mut().zip((ctx.origins_of)(&ids, false)) {
            entry.component = origin.component().map(str::to_owned);
            entry.place = origin.place;
        }
        DevToolsResponse::Warnings(list)
    }
}
