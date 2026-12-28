//! DevTools component provenance and reactivity causality helpers of [`ReactiveSurface`]
//! (`feature = "devtools"`).

use nativeview_abi::NodeId;
use nativeview_engine::devtools::{
    ComponentPageRequest, ComponentPageStatus, ComponentUse, FlushTraceWire, NodeOrigin,
    ReactiveDepRefWire, ReactiveEffectWire, ReactiveGraphWire, ReactiveMemoWire,
    ReactiveSignalWire, ReactiveSubRefWire,
};

use crate::devtools::ComponentTrace;

use super::ReactiveSurface;

impl ReactiveSurface {
    /// Borrows the surface's [`ComponentTrace`] provenance index, if active.
    #[inline]
    pub fn component_trace(&self) -> Option<&ComponentTrace> {
        self.component_trace.as_deref()
    }

    /// Enables or disables component provenance tracking on this surface.
    pub fn set_component_trace_enabled(&mut self, enabled: bool) {
        if enabled {
            if self.component_trace.is_none() {
                self.component_trace = Some(Box::new(ComponentTrace::new()));
            }
        } else {
            self.component_trace = None;
        }
    }

    /// Shows what somebody edited in the source, on what is on screen and on what comes later. `edits`
    /// is all of it, as an encoded `Vec<nativeview_style_live::Edit>`: a place that is missing shows
    /// what the app was built with. The other surfaces of the process show it in their next frame.
    #[cfg(feature = "origins")]
    pub fn set_source_edits(&mut self, edits: &[u8]) -> Result<(), String> {
        // It knows which nodes show something that was applied once.
        self.component_trace
            .as_ref()
            .ok_or("this surface does not trace its components")?;
        crate::origins::receive_edits(edits)?;
        self.runtime.set_external_dirty(true);
        Ok(())
    }

    /// Takes any delayed live-template refusal recorded when a newly mounted branch/row or
    /// runtime reconcile rejected a standing `LiveTemplate` (signaling callers to trigger a
    /// Tier-2 rebuild rather than silently ignoring the mismatch).
    #[cfg(feature = "origins")]
    pub fn take_live_template_refusal(&mut self) -> Option<String> {
        let local = self
            .component_trace
            .as_deref_mut()
            .and_then(|trace| trace.live_templates.take_refusal());
        let global = crate::origins::template::take_standing_template_refusal();
        local.or(global)
    }

    /// Opens, updates surroundings of, queries, or closes the in-app Component Page overlay.
    ///
    /// Mounting/updating/closing applies on the next [`Self::reconcile`] pass (marking the runtime
    /// dirty immediately). Requires the `origins` feature.
    pub fn component_page(
        &self,
        req: &ComponentPageRequest,
    ) -> Result<ComponentPageStatus, String> {
        #[cfg(feature = "origins")]
        {
            let _enter = self.runtime.enter();
            let trace = self
                .component_trace
                .as_deref()
                .ok_or_else(|| "component tracing is disabled on this surface".to_owned())?;
            let status = trace.component_page.enqueue_request(trace, req)?;
            if !matches!(req, ComponentPageRequest::Status) {
                self.runtime.set_external_dirty(true);
            }
            Ok(status)
        }
        #[cfg(not(feature = "origins"))]
        {
            let _ = req;
            Err("Component Page requires building the app with the `origins` feature".to_owned())
        }
    }

    /// Where each of `nodes` comes from, see [`Self::origin_of`].
    pub fn origins_of(&self, nodes: &[NodeId], fields: bool) -> Vec<NodeOrigin> {
        nodes
            .iter()
            .map(|&node| self.origin_of(node, fields))
            .collect()
    }

    /// Where `node` comes from, with the places of its fields when `fields` is set. Places need the
    /// `origins` feature.
    pub fn origin_of(&self, node: NodeId, fields: bool) -> NodeOrigin {
        let frames = self
            .component_trace()
            .map(|t| t.frames_of(node))
            .unwrap_or_default();
        let origin = NodeOrigin {
            components: frames
                .into_iter()
                .map(|frame| {
                    let component = ComponentUse {
                        name: frame.name.to_owned(),
                        ..ComponentUse::default()
                    };
                    #[cfg(feature = "origins")]
                    let component = crate::origins::component_use(component, frame);
                    component
                })
                .collect(),
            ..NodeOrigin::default()
        };
        #[cfg(feature = "origins")]
        let origin = crate::origins::node_origin(origin, self.store(), node, fields);
        #[cfg(not(feature = "origins"))]
        let _ = fields;
        origin
    }

    /// Captures the live `Signal -> Memo -> Effect -> Node` causality graph and recent flush
    /// timeline for this surface in portable [`ReactiveGraphWire`] form.
    pub fn reactivity_graph_wire(&self) -> ReactiveGraphWire {
        let snap = self.runtime().devtools_graph_snapshot();
        ReactiveGraphWire {
            signals: snap
                .signals
                .into_iter()
                .map(|s| ReactiveSignalWire {
                    kind: s.kind as u8,
                    index: s.index,
                    version: s.version,
                    owner_scope: s.owner_scope,
                    subscribers: s
                        .subscribers
                        .into_iter()
                        .map(|sub| ReactiveSubRefWire {
                            is_memo: sub.is_memo,
                            index: sub.index,
                        })
                        .collect(),
                })
                .collect(),
            memos: snap
                .memos
                .into_iter()
                .map(|m| ReactiveMemoWire {
                    index: m.index,
                    state: m.state,
                    version: m.version,
                    owner_scope: m.owner_scope,
                    deps: m
                        .deps
                        .into_iter()
                        .map(|d| ReactiveDepRefWire {
                            kind: d.kind as u8,
                            index: d.index,
                        })
                        .collect(),
                    subscribers: m
                        .subscribers
                        .into_iter()
                        .map(|sub| ReactiveSubRefWire {
                            is_memo: sub.is_memo,
                            index: sub.index,
                        })
                        .collect(),
                })
                .collect(),
            effects: snap
                .effects
                .into_iter()
                .map(|e| ReactiveEffectWire {
                    index: e.index,
                    owner_scope: e.owner_scope,
                    scope_depth: e.scope_depth,
                    dirty: e.dirty,
                    run_count: e.run_count,
                    target_node: e.target_node,
                    deps: e
                        .deps
                        .into_iter()
                        .map(|d| ReactiveDepRefWire {
                            kind: d.kind as u8,
                            index: d.index,
                        })
                        .collect(),
                })
                .collect(),
            flushes: snap
                .flushes
                .into_iter()
                .map(|f| FlushTraceWire {
                    seq: f.seq,
                    passes: f.passes,
                    effects_run: f.effects_run,
                    cycle_detected: f.cycle_detected,
                    duration_us: nativeview_engine::devtools::FlushDurationUs(f.duration_us.raw()),
                    triggered_by: f
                        .triggered_by
                        .into_iter()
                        .map(|d| ReactiveDepRefWire {
                            kind: d.kind as u8,
                            index: d.index,
                        })
                        .collect(),
                    ran_effects: f.ran_effects,
                })
                .collect(),
            total_flushes: snap.total_flushes,
        }
    }
}
