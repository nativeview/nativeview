//! Opt-in reactivity causality graph & recomposition timeline (`devtools` feature).
//!
//! Captures live `Signal` (`Flat` / `Local` / `Trigger`) → `Memo` → `Effect` → `NodeId` edges and
//! a bounded ring buffer of recent reactive flushes (including trigger causes, executed effects,
//! pass counts, cycle flags, and flush durations) with zero overhead when `devtools` is disabled.

use std::collections::{BTreeMap, VecDeque};

use nativeview_abi::NodeId;

use crate::ids::{DepId, EffectId, ObserverId};
use crate::runtime::{try_with_runtime, RuntimeCore};

/// Maximum number of recent reactive flushes retained in the timeline ring buffer.
pub const MAX_FLUSH_TRACE_ENTRIES: usize = 64;

/// Kind of reactive dependency node (`Signal`, `LocalSignal`, `Trigger`, or `Memo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, nativeview_abi::ReprEnum)]
#[repr(u8)]
pub enum ReactiveDepKind {
    /// Flat `StateSlab`-backed `Signal<T>`.
    FlatSignal = 0,
    /// Heap-arena `LocalSignal<T>`.
    LocalSignal = 1,
    /// Value-less `Trigger`.
    Trigger = 2,
    /// Glitch-free Push-Pull `Memo<T>`.
    Memo = 3,
}

impl ReactiveDepKind {
    /// Concise human-readable kind name.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FlatSignal => "Signal",
            Self::LocalSignal => "LocalSignal",
            Self::Trigger => "Trigger",
            Self::Memo => "Memo",
        }
    }
}

/// Stable reference to a reactive dependency slot (`kind` + dense slot `index`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReactiveDepRef {
    /// Dependency kind.
    pub kind: ReactiveDepKind,
    /// Dense slot index within its runtime table.
    pub index: u32,
}

impl ReactiveDepRef {
    #[inline]
    pub(crate) const fn from_dep(dep: DepId) -> Self {
        match dep {
            DepId::Flat(id) => Self {
                kind: ReactiveDepKind::FlatSignal,
                index: id.index,
            },
            DepId::Local(id) => Self {
                kind: ReactiveDepKind::LocalSignal,
                index: id.index,
            },
            DepId::Trigger(id) => Self {
                kind: ReactiveDepKind::Trigger,
                index: id.index,
            },
            DepId::Memo(id) => Self {
                kind: ReactiveDepKind::Memo,
                index: id.index,
            },
        }
    }
}

/// Observer target (`Memo` or `Effect`) subscribed to a dependency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReactiveSubRef {
    /// `true` for a subscriber `Memo`, `false` for an `Effect`.
    pub is_memo: bool,
    /// Dense slot index of the subscriber.
    pub index: u32,
}

impl ReactiveSubRef {
    #[inline]
    pub(crate) const fn from_obs(obs: ObserverId) -> Self {
        match obs {
            ObserverId::Memo(id) => Self {
                is_memo: true,
                index: id.index,
            },
            ObserverId::Effect(id) => Self {
                is_memo: false,
                index: id.index,
            },
        }
    }
}

/// Snapshot of one live reactive signal/trigger source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactiveSignalInfo {
    /// Signal kind (`FlatSignal`, `LocalSignal`, or `Trigger`).
    pub kind: ReactiveDepKind,
    /// Dense slot index.
    pub index: u32,
    /// Monotonic write version counter.
    pub version: u64,
    /// Owning scope index (`0` for root or flat slab).
    pub owner_scope: u32,
    /// Direct subscriber `Memo`s and `Effect`s.
    pub subscribers: Vec<ReactiveSubRef>,
}

/// Snapshot of one live Push-Pull `Memo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactiveMemoInfo {
    /// Dense memo slot index.
    pub index: u32,
    /// Evaluation state discriminant (`0=Clean, 1=Check, 2=Dirty, 3=Evaluating`).
    pub state: u8,
    /// Monotonic value-change version counter.
    pub version: u64,
    /// Owning scope index.
    pub owner_scope: u32,
    /// Upstream dependencies read during the last evaluation.
    pub deps: Vec<ReactiveDepRef>,
    /// Downstream subscriber `Memo`s and `Effect`s.
    pub subscribers: Vec<ReactiveSubRef>,
}

/// Snapshot of one live `Effect` and its optional bound target `NodeId`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactiveEffectInfo {
    /// Dense effect slot index.
    pub index: u32,
    /// Owning scope index.
    pub owner_scope: u32,
    /// Scope nesting depth.
    pub scope_depth: u32,
    /// Whether this effect is currently dirty.
    pub dirty: bool,
    /// Cumulative number of times this effect has executed.
    pub run_count: u32,
    /// Target `NodeId` raw value if bound by `nativeview-view` (e.g. reactive style/text effect).
    pub target_node: Option<u32>,
    /// Upstream dependencies read during the last execution.
    pub deps: Vec<ReactiveDepRef>,
}

/// Zero-cost `#[repr(transparent)]` reactive flush duration in microseconds.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FlushDurationUs(pub u32);

impl FlushDurationUs {
    /// Zero duration (`0 µs`).
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u32` duration in microseconds.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl From<u32> for FlushDurationUs {
    #[inline(always)]
    fn from(v: u32) -> Self {
        Self(v)
    }
}

impl core::fmt::Display for FlushDurationUs {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Single recorded reactive flush in the recomposition timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlushTraceEntry {
    /// Monotonic flush sequence number (1-based).
    pub seq: u64,
    /// Synchronous wave passes executed.
    pub passes: u16,
    /// Number of effect executions that ran (excluding early-cutoff skips).
    pub effects_run: u32,
    /// `true` if something started over more than `MAX_FLUSH_ROUNDS` times and was stopped.
    pub cycle_detected: bool,
    /// Wall-clock flush duration in microseconds (`0` on `wasm32`).
    pub duration_us: FlushDurationUs,
    /// Signal/trigger writes that triggered this flush.
    pub triggered_by: Vec<ReactiveDepRef>,
    /// Effect indices that ran during this flush (in execution order).
    pub ran_effects: Vec<u32>,
}

/// Complete live reactivity causality graph and recent flush timeline.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReactiveGraphSnapshot {
    /// Live signal & trigger sources.
    pub signals: Vec<ReactiveSignalInfo>,
    /// Live push-pull memos.
    pub memos: Vec<ReactiveMemoInfo>,
    /// Live effects (with optional bound `NodeId`s).
    pub effects: Vec<ReactiveEffectInfo>,
    /// Recent flush timeline entries (oldest to newest, capped at [`MAX_FLUSH_TRACE_ENTRIES`]).
    pub flushes: Vec<FlushTraceEntry>,
    /// Total cumulative flushes observed by this runtime.
    pub total_flushes: u64,
}

#[derive(Default)]
pub(crate) struct ReactiveDevToolsState {
    next_flush_seq: u64,
    pending_causes: Vec<ReactiveDepRef>,
    effect_runs: BTreeMap<u32, u32>,
    effect_target_node: BTreeMap<u32, NodeId>,
    /// Effects run so far in the current flush.
    ran_effects: Vec<u32>,
    flushes: VecDeque<FlushTraceEntry>,
    /// Lists for the timeline entries to come, so that recording a flush allocates nothing: made
    /// for a whole timeline with the first flush, then taken back from the oldest entry.
    spare_lists: Vec<(Vec<ReactiveDepRef>, Vec<u32>)>,
    /// Effects every list has room for: the most that ran in one flush so far.
    effect_capacity: usize,
}

/// Causes kept of one flush.
const MAX_FLUSH_CAUSES: usize = 32;

impl ReactiveDevToolsState {
    pub(crate) fn record_cause(&mut self, dep: DepId) {
        let r = ReactiveDepRef::from_dep(dep);
        if self.pending_causes.len() < MAX_FLUSH_CAUSES && !self.pending_causes.contains(&r) {
            self.pending_causes.push(r);
        }
    }

    pub(crate) fn bump_effect_run(&mut self, effect_index: u32) {
        self.ran_effects.push(effect_index);
        let entry = self.effect_runs.entry(effect_index).or_insert(0);
        *entry = entry.saturating_add(1);
    }

    pub(crate) fn bind_effect_node(&mut self, effect_index: u32, node_id: NodeId) {
        if !node_id.is_null() {
            self.effect_target_node.insert(effect_index, node_id);
        }
    }

    pub(crate) fn dispose_effect(&mut self, effect_index: u32) {
        self.effect_runs.remove(&effect_index);
        self.effect_target_node.remove(&effect_index);
    }

    pub(crate) fn finish_flush(
        &mut self,
        passes: u16,
        effects_run: u32,
        cycle_detected: bool,
        duration_us: u32,
    ) {
        if self.next_flush_seq == 0 {
            self.flushes.reserve_exact(MAX_FLUSH_TRACE_ENTRIES);
            self.spare_lists.resize_with(MAX_FLUSH_TRACE_ENTRIES, || (Vec::with_capacity(MAX_FLUSH_CAUSES), Vec::new()));
        }
        if self.ran_effects.len() > self.effect_capacity {
            // The next flushes of this size must not grow a list each.
            self.effect_capacity = self.ran_effects.len().next_power_of_two();
            let recorded = self.flushes.iter_mut().map(|entry| &mut entry.ran_effects);
            for list in recorded.chain(self.spare_lists.iter_mut().map(|(_, effects)| effects)) {
                list.reserve_exact(self.effect_capacity - list.len());
            }
        }
        self.next_flush_seq = self.next_flush_seq.saturating_add(1);
        if self.flushes.len() >= MAX_FLUSH_TRACE_ENTRIES {
            self.recycle_oldest();
        }
        let (mut triggered_by, mut ran_effects) = self.spare_lists.pop().unwrap_or_default();
        triggered_by.append(&mut self.pending_causes);
        ran_effects.append(&mut self.ran_effects);
        self.flushes.push_back(FlushTraceEntry {
            seq: self.next_flush_seq,
            passes,
            effects_run,
            cycle_detected,
            duration_us: FlushDurationUs(duration_us),
            triggered_by,
            ran_effects,
        });
    }

    fn recycle_oldest(&mut self) {
        if let Some(mut entry) = self.flushes.pop_front() {
            entry.triggered_by.clear();
            entry.ran_effects.clear();
            self.spare_lists.push((entry.triggered_by, entry.ran_effects));
        }
    }

    pub(crate) fn clear_timeline(&mut self) {
        while !self.flushes.is_empty() {
            self.recycle_oldest();
        }
        self.pending_causes.clear();
    }
}

/// Associates `effect_id` with the target [`NodeId`] it updates in `NodeStore`.
///
/// No-op if no [`crate::ReactiveRuntime`] is currently entered on this thread.
#[inline]
pub fn bind_effect_node(effect_id: EffectId, node_id: NodeId) {
    let _ = try_with_runtime(|rt| {
        if rt.id != effect_id.runtime_id {
            return;
        }
        rt.core
            .borrow_mut()
            .devtools
            .bind_effect_node(effect_id.index, node_id);
    });
}

pub(crate) fn snapshot_graph(core: &RuntimeCore) -> ReactiveGraphSnapshot {
    let mut signals = Vec::new();
    let mut scratch = Vec::new();

    for (idx, slot) in core.flat_deps.iter().enumerate() {
        if !slot.live {
            continue;
        }
        scratch.clear();
        slot.subs.copy_into(&mut scratch);
        signals.push(ReactiveSignalInfo {
            kind: ReactiveDepKind::FlatSignal,
            index: idx as u32,
            version: slot.version,
            owner_scope: 0,
            subscribers: scratch.iter().copied().map(ReactiveSubRef::from_obs).collect(),
        });
    }
    for (idx, entry) in core.local_entries.iter().enumerate() {
        if !entry.live {
            continue;
        }
        scratch.clear();
        entry.subs.copy_into(&mut scratch);
        signals.push(ReactiveSignalInfo {
            kind: ReactiveDepKind::LocalSignal,
            index: idx as u32,
            version: entry.version,
            owner_scope: entry.owner_scope.index,
            subscribers: scratch.iter().copied().map(ReactiveSubRef::from_obs).collect(),
        });
    }
    for (idx, trig) in core.triggers.iter().enumerate() {
        if !trig.live {
            continue;
        }
        scratch.clear();
        trig.subs.copy_into(&mut scratch);
        signals.push(ReactiveSignalInfo {
            kind: ReactiveDepKind::Trigger,
            index: idx as u32,
            version: trig.version,
            owner_scope: trig.owner_scope.index,
            subscribers: scratch.iter().copied().map(ReactiveSubRef::from_obs).collect(),
        });
    }

    let mut memos = Vec::new();
    for (idx, m) in core.memos.iter().enumerate() {
        if !m.live {
            continue;
        }
        scratch.clear();
        m.subs.copy_into(&mut scratch);
        let state = m.state.as_u8();
        memos.push(ReactiveMemoInfo {
            index: idx as u32,
            state,
            version: m.version,
            owner_scope: m.owner_scope.index,
            deps: m.deps.iter().map(|&(d, _)| ReactiveDepRef::from_dep(d)).collect(),
            subscribers: scratch.iter().copied().map(ReactiveSubRef::from_obs).collect(),
        });
    }

    let mut effects = Vec::new();
    for (idx, e) in core.effects.iter().enumerate() {
        if !e.live {
            continue;
        }
        let u_idx = idx as u32;
        effects.push(ReactiveEffectInfo {
            index: u_idx,
            owner_scope: e.owner_scope.index,
            scope_depth: e.scope_depth,
            dirty: e.dirty,
            run_count: core.devtools.effect_runs.get(&u_idx).copied().unwrap_or(0),
            target_node: core.devtools.effect_target_node.get(&u_idx).map(|n| n.raw()),
            deps: e.deps.iter().map(|&(d, _)| ReactiveDepRef::from_dep(d)).collect(),
        });
    }

    ReactiveGraphSnapshot {
        signals,
        memos,
        effects,
        flushes: core.devtools.flushes.iter().cloned().collect(),
        total_flushes: core.devtools.next_flush_seq,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use crate::{create_effect, FlushMode, Memo, ReactiveRuntime, Signal};

    use super::*;

    #[test]
    fn causality_graph_captures_signal_memo_effect_node_and_flush_history() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
        let observed = Rc::new(Cell::new(0i32));
        let obs_clone = Rc::clone(&observed);

        let sig = rt.run(|| {
            let count = Signal::new(2i32);
            let doubled = Memo::new(move || count.get() * 2);
            let eid = create_effect(move || {
                obs_clone.set(doubled.get());
            });
            bind_effect_node(eid, NodeId::from_raw_or_null(42));
            count
        });
        assert_eq!(observed.get(), 4);

        rt.run(|| sig.set(10));
        assert_eq!(observed.get(), 20);

        let snap = rt.devtools_graph_snapshot();
        assert_eq!(snap.signals.len(), 1);
        assert_eq!(snap.memos.len(), 1);
        assert_eq!(snap.effects.len(), 1);
        assert_eq!(snap.signals[0].kind, ReactiveDepKind::FlatSignal);
        assert_eq!(snap.signals[0].subscribers, vec![ReactiveSubRef { is_memo: true, index: 0 }]);
        assert_eq!(
            snap.memos[0].deps,
            vec![ReactiveDepRef {
                kind: ReactiveDepKind::FlatSignal,
                index: snap.signals[0].index,
            }]
        );
        assert_eq!(snap.memos[0].subscribers, vec![ReactiveSubRef { is_memo: false, index: 0 }]);
        assert_eq!(snap.effects[0].target_node, Some(42));
        assert_eq!(snap.effects[0].run_count, 2);
        assert!(snap.flushes.len() >= 2);
        let last = snap.flushes.last().expect("flush entry");
        assert_eq!(last.effects_run, 1);
        assert!(!last.cycle_detected);
        assert!(last.triggered_by.contains(&ReactiveDepRef {
            kind: ReactiveDepKind::FlatSignal,
            index: snap.signals[0].index,
        }));
        assert_eq!(last.ran_effects, vec![0]);

        rt.devtools_clear_timeline();
        assert!(rt.devtools_graph_snapshot().flushes.is_empty());
    }
    #[test]
    fn a_full_timeline_drops_the_oldest_flush_and_keeps_each_entrys_own_lists() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
        let (a, b) = rt.run(|| {
            let (a, b) = (Signal::new(0i32), Signal::new(0i32));
            create_effect(move || { let _ = a.get(); });
            create_effect(move || { let _ = b.get(); });
            (a, b)
        });
        rt.devtools_clear_timeline();
        rt.run(|| {
            for i in 1..=(MAX_FLUSH_TRACE_ENTRIES as i32 + 5) {
                if i % 2 == 0 { a.set(i) } else { b.set(i) }
            }
        });
        let flushes = rt.devtools_graph_snapshot().flushes;
        assert_eq!(flushes.len(), MAX_FLUSH_TRACE_ENTRIES);
        for pair in flushes.windows(2) {
            assert_eq!(pair[1].seq, pair[0].seq + 1);
            assert_eq!((pair[0].ran_effects.len(), pair[0].triggered_by.len()), (1, 1));
            assert_ne!(pair[0].ran_effects, pair[1].ran_effects, "the effects take turns");
            assert_ne!(pair[0].triggered_by, pair[1].triggered_by);
        }
    }
}
