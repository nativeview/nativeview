//! DevTools component provenance and reactivity causality helpers of [`ReactiveSurface`]
//! (`feature = "devtools"`).

use nativeview_engine::devtools::{
    FlushTraceWire, ReactiveDepRefWire, ReactiveEffectWire, ReactiveGraphWire, ReactiveMemoWire,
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
                    duration_us: f.duration_us,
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
