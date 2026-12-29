//! Runtime DevTools plugin (`nv.gestures`) for live `GestureTable` inspection and recognizer
//! state-transition tracing (`devtools` feature).

mod inspect;
mod ui;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_abi::{NodeId, NvGesturePhase, TimestampMs};
use nativeview_engine::devtools::{
    DevToolsPluginMeta, PluginActionDesc, PluginValue,
};
use nativeview_engine::ext::gesture::GestureState;
use nativeview_view::devtools::ViewDevToolsPlugin;

pub use inspect::{
    GestureGroupSnapshot, GestureLeafSnapshot, GestureNodeSnapshot, GestureRelationSnapshot,
    inspect_gesture_node, inspect_gesture_nodes,
};

/// Default bounded capacity of a [`GestureDevToolsRecorder`] ring buffer.
pub const DEFAULT_GESTURE_LOG_CAPACITY: usize = 256;

/// Recognizer lifecycle state shown in the Gestures DevTools transition log.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GestureLogState {
    /// Recognizer is idle / waiting for qualifying input (`GestureState::Undetermined`).
    #[default]
    Possible = 0,
    /// Qualifying contact began; activation threshold not yet met.
    Began = 1,
    /// Continuous recognizer emitted an incremental update while active.
    Changed = 2,
    /// Recognizer activated / recognized (`GestureState::Active`).
    Recognized = 3,
    /// Recognizer completed cleanly (`GestureState::End`).
    Ended = 4,
    /// Recognizer was interrupted or preempted (`GestureState::Cancelled`).
    Cancelled = 5,
    /// Recognizer failed before activating (`GestureState::Failed`).
    Failed = 6,
}

impl GestureLogState {
    /// Canonical display name rendered in badges and wire snapshots.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Possible => "Possible",
            Self::Began => "Began",
            Self::Changed => "Changed",
            Self::Recognized => "Recognized",
            Self::Ended => "Ended",
            Self::Cancelled => "Cancelled",
            Self::Failed => "Failed",
        }
    }

    /// Returns `true` for live/in-flight states (`Began`, `Changed`, `Recognized`).
    #[inline]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Began | Self::Changed | Self::Recognized)
    }

    /// Parses a case-insensitive state name (accepting both UI and `GestureState` aliases).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("possible") || s.eq_ignore_ascii_case("undetermined") {
            Some(Self::Possible)
        } else if s.eq_ignore_ascii_case("began") || s.eq_ignore_ascii_case("begin") {
            Some(Self::Began)
        } else if s.eq_ignore_ascii_case("changed") || s.eq_ignore_ascii_case("update") {
            Some(Self::Changed)
        } else if s.eq_ignore_ascii_case("recognized") || s.eq_ignore_ascii_case("active") {
            Some(Self::Recognized)
        } else if s.eq_ignore_ascii_case("ended") || s.eq_ignore_ascii_case("end") {
            Some(Self::Ended)
        } else if s.eq_ignore_ascii_case("cancelled") || s.eq_ignore_ascii_case("canceled") {
            Some(Self::Cancelled)
        } else if s.eq_ignore_ascii_case("failed") || s.eq_ignore_ascii_case("fail") {
            Some(Self::Failed)
        } else {
            None
        }
    }
}

impl From<GestureState> for GestureLogState {
    #[inline]
    fn from(s: GestureState) -> Self {
        match s {
            GestureState::Undetermined => Self::Possible,
            GestureState::Began => Self::Began,
            GestureState::Active => Self::Recognized,
            GestureState::End => Self::Ended,
            GestureState::Cancelled => Self::Cancelled,
            GestureState::Failed => Self::Failed,
        }
    }
}

impl From<NvGesturePhase> for GestureLogState {
    #[inline]
    fn from(p: NvGesturePhase) -> Self {
        match p {
            NvGesturePhase::Undetermined => Self::Possible,
            NvGesturePhase::Began => Self::Began,
            NvGesturePhase::Active => Self::Recognized,
            NvGesturePhase::Update => Self::Changed,
            NvGesturePhase::End => Self::Ended,
            NvGesturePhase::Failed => Self::Failed,
            NvGesturePhase::Cancelled => Self::Cancelled,
        }
    }
}

/// Typed pointer/contact identifier recorded in [`GestureTransitionEntry`] (`0` for trackpad or
/// synthetic transitions).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GesturePointerId(pub u32);

impl GesturePointerId {
    /// Returns the raw `u32` pointer identifier.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the raw `u32` pointer identifier.
    #[inline(always)]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl From<u32> for GesturePointerId {
    #[inline(always)]
    fn from(v: u32) -> Self {
        Self(v)
    }
}

impl core::fmt::Display for GesturePointerId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// One recorded recognizer state transition in [`GestureDevToolsRecorder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GestureTransitionEntry {
    /// Monotonic 1-based sequence number.
    pub seq: u64,
    /// Target scene [`NodeId`].
    pub node_id: NodeId,
    /// Recognizer kind label (e.g. `"Tap"`, `"Pan"`, `"LongPress"`).
    pub recognizer_kind: String,
    /// State prior to transition.
    pub from_state: GestureLogState,
    /// State after transition.
    pub to_state: GestureLogState,
    /// Pointer / contact identifier (`0` for trackpad or synthetic).
    pub pointer_id: GesturePointerId,
    /// Optional human-readable detail (e.g. `"dx=18.0 dy=2.0"`, `"count=2"`).
    pub detail: String,
    /// Event timestamp in milliseconds.
    pub timestamp_ms: TimestampMs,
}

impl GestureTransitionEntry {
    fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            ("seq", PluginValue::Int(self.seq as i64)),
            ("node_id", PluginValue::Int(i64::from(self.node_id.raw()))),
            (
                "recognizer_kind",
                PluginValue::str(self.recognizer_kind.clone()),
            ),
            ("from_state", PluginValue::str(self.from_state.as_str())),
            ("to_state", PluginValue::str(self.to_state.as_str())),
            ("pointer_id", PluginValue::Int(i64::from(self.pointer_id.raw()))),
            ("detail", PluginValue::str(self.detail.clone())),
            ("timestamp_ms", PluginValue::Int(self.timestamp_ms.raw() as i64)),
        ])
    }
}

#[derive(Debug)]
struct RecorderInner {
    capacity: usize,
    next_seq: u64,
    version: u64,
    entries: VecDeque<GestureTransitionEntry>,
}

impl nativeview_abi::RevDequeState for RecorderInner {
    type Entry = GestureTransitionEntry;
    fn deque_and_rev_mut(&mut self) -> (&mut VecDeque<GestureTransitionEntry>, &mut u64) {
        (&mut self.entries, &mut self.version)
    }
}

/// Thread-safe bounded ring buffer recording gesture recognizer state transitions for DevTools.
#[derive(Debug)]
pub struct GestureDevToolsRecorder {
    inner: Mutex<RecorderInner>,
}

impl Default for GestureDevToolsRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl GestureDevToolsRecorder {
    /// Creates a recorder with [`DEFAULT_GESTURE_LOG_CAPACITY`] (`256`).
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_GESTURE_LOG_CAPACITY)
    }

    /// Creates an [`Arc`]-wrapped recorder with [`DEFAULT_GESTURE_LOG_CAPACITY`].
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    /// Creates a recorder bounded to `capacity.max(1)` entries.
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            inner: Mutex::new(RecorderInner {
                capacity: cap,
                next_seq: 0,
                version: 0,
                entries: VecDeque::with_capacity(cap.min(64)),
            }),
        }
    }

    /// Records a recognizer state transition and returns its monotonic sequence number.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &self,
        node_id: u32,
        recognizer_kind: impl Into<String>,
        from_state: GestureLogState,
        to_state: GestureLogState,
        pointer_id: u32,
        detail: impl Into<String>,
        timestamp_ms: u64,
    ) -> u64 {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.next_seq = guard.next_seq.wrapping_add(1).max(1);
        guard.version = guard.version.wrapping_add(1);
        let seq = guard.next_seq;
        if guard.entries.len() >= guard.capacity {
            guard.entries.pop_front();
        }
        guard.entries.push_back(GestureTransitionEntry {
            seq,
            node_id: NodeId::from_raw_or_null(node_id),
            recognizer_kind: recognizer_kind.into(),
            from_state,
            to_state,
            pointer_id: GesturePointerId(pointer_id),
            detail: detail.into(),
            timestamp_ms: TimestampMs(timestamp_ms),
        });
        seq
    }

    /// Convenience wrapper accepting core [`GestureState`] values directly.
    #[allow(clippy::too_many_arguments)]
    pub fn record_gesture_state(
        &self,
        node_id: NodeId,
        recognizer_kind: impl Into<String>,
        from_state: GestureState,
        to_state: GestureState,
        pointer_id: u32,
        detail: impl Into<String>,
        timestamp_ms: u64,
    ) -> u64 {
        self.record(
            node_id.raw(),
            recognizer_kind,
            GestureLogState::from(from_state),
            GestureLogState::from(to_state),
            pointer_id,
            detail,
            timestamp_ms,
        )
    }

    /// Clears all recorded transition entries.
    pub fn clear(&self) {
        nativeview_abi::clear_rev_mutex(&self.inner);
    }

    /// Current number of retained entries.
    pub fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .len()
    }

    /// Returns `true` when no transition entries are stored.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Maximum ring-buffer capacity.
    pub fn capacity(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).capacity
    }

    /// Monotonic mutation counter bumped on every append or clear.
    pub fn version(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).version
    }

    /// Clones all retained transitions (optionally restricted to active in-flight states).
    pub fn entries_filtered(&self, active_only: bool) -> Vec<GestureTransitionEntry> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .iter()
            .filter(|e| !active_only || e.to_state.is_active())
            .cloned()
            .collect()
    }
}

use nativeview_view::devtools::{plugin_arg as arg_lookup, plugin_param as param};

fn gestures_plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: "nv.gestures".into(),
        title: "Gestures".into(),
        category: "input".into(),
        has_ui: true,
        has_node_inspector: true,
        actions: vec![
            PluginActionDesc {
                name: "list_nodes".into(),
                description: "List all connected nodes with attached GestureTable graphs.".into(),
                params: vec![],
            },
            PluginActionDesc {
                name: "clear_log".into(),
                description: "Clear all recorded gesture recognizer state transitions.".into(),
                params: vec![],
            },
            PluginActionDesc {
                name: "record_transition".into(),
                description: "Record a recognizer state transition into the DevTools log.".into(),
                params: vec![
                    param("node_id", "int", true, "Target NodeId raw value."),
                    param("recognizer_kind", "string", true, "Recognizer kind (Tap, Pan, LongPress, etc.)."),
                    param("from_state", "string", true, "Previous state: Possible|Began|Changed|Recognized|Ended|Cancelled|Failed."),
                    param("to_state", "string", true, "New state: Possible|Began|Changed|Recognized|Ended|Cancelled|Failed."),
                    param("pointer_id", "int", false, "Pointer / contact id (defaults to 0)."),
                    param("detail", "string", false, "Optional transition detail text."),
                    param("timestamp_ms", "int", false, "Timestamp in milliseconds (defaults to 0)."),
                ],
            },
        ],
    }
}


/// Builds the Gestures DevTools plugin (`"nv.gestures"`) with live `GestureTable` inspection,
/// interactive transition log UI, node-attached `Elements` inspector section, and headless actions.
pub fn gestures_devtools_plugin(recorder: Arc<GestureDevToolsRecorder>) -> ViewDevToolsPlugin {
    let active_only = Rc::new(Cell::new(false));
    let nodes_cache: Rc<RefCell<Vec<GestureNodeSnapshot>>> = Rc::new(RefCell::new(Vec::new()));

    let sync_nodes = Rc::clone(&nodes_cache);
    let (ui_rec, ui_active, ui_nodes) = (
        Arc::clone(&recorder),
        Rc::clone(&active_only),
        Rc::clone(&nodes_cache),
    );
    let (snap_rec, snap_active) = (Arc::clone(&recorder), Rc::clone(&active_only));
    let act_rec = Arc::clone(&recorder);

    ViewDevToolsPlugin::new(gestures_plugin_meta(), move |ctx| {
        ui::build_gestures_tab(ctx, Arc::clone(&ui_rec), Rc::clone(&ui_active), Rc::clone(&ui_nodes))
    })
    .with_on_sync(move |pctx| {
        *sync_nodes.borrow_mut() = inspect_gesture_nodes(pctx.store);
    })
    .with_node_section_inspect(move |node_id, pctx, ui_ctx| {
        let snap = inspect_gesture_node(pctx.store, node_id)?;
        Some(ui::build_gesture_node_section(snap, ui_ctx))
    })
    .with_snapshot(move |pctx| {
        let nodes = inspect_gesture_nodes(pctx.store);
        let active = snap_active.get();
        let transitions = snap_rec.entries_filtered(active);
        PluginValue::map([
            ("node_count", PluginValue::Int(nodes.len() as i64)),
            (
                "nodes",
                PluginValue::list(nodes.iter().map(GestureNodeSnapshot::to_plugin_value)),
            ),
            (
                "transition_count",
                PluginValue::Int(transitions.len() as i64),
            ),
            (
                "transitions",
                PluginValue::list(transitions.iter().map(GestureTransitionEntry::to_plugin_value)),
            ),
            ("active_only", PluginValue::Bool(active)),
        ])
    })
    .with_action_handler(move |action, args, pctx| match action {
        "list_nodes" => {
            let nodes = inspect_gesture_nodes(pctx.store);
            Ok(PluginValue::map([
                ("count", PluginValue::Int(nodes.len() as i64)),
                (
                    "nodes",
                    PluginValue::list(nodes.iter().map(GestureNodeSnapshot::to_plugin_value)),
                ),
            ]))
        }
        "clear_log" => {
            act_rec.clear();
            Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
        }
        "record_transition" => {
            let node_raw = arg_lookup(args, "node_id")
                .and_then(PluginValue::as_i64)
                .ok_or_else(|| "missing required int argument `node_id`".to_owned())?;
            let node_id =
                u32::try_from(node_raw).map_err(|_| "`node_id` must fit in u32".to_owned())?;
            let kind = arg_lookup(args, "recognizer_kind")
                .and_then(PluginValue::as_str)
                .ok_or_else(|| "missing required string argument `recognizer_kind`".to_owned())?;
            let from_raw = arg_lookup(args, "from_state")
                .and_then(PluginValue::as_str)
                .ok_or_else(|| "missing required string argument `from_state`".to_owned())?;
            let to_raw = arg_lookup(args, "to_state")
                .and_then(PluginValue::as_str)
                .ok_or_else(|| "missing required string argument `to_state`".to_owned())?;
            let from_state = GestureLogState::parse(from_raw)
                .ok_or_else(|| format!("invalid `from_state`: `{from_raw}`"))?;
            let to_state = GestureLogState::parse(to_raw)
                .ok_or_else(|| format!("invalid `to_state`: `{to_raw}`"))?;
            let pointer_id = arg_lookup(args, "pointer_id")
                .and_then(PluginValue::as_i64)
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(0);
            let detail = arg_lookup(args, "detail")
                .and_then(PluginValue::as_str)
                .unwrap_or("");
            let timestamp_ms = arg_lookup(args, "timestamp_ms")
                .and_then(PluginValue::as_i64)
                .and_then(|v| u64::try_from(v).ok())
                .unwrap_or(0);
            let seq = act_rec.record(
                node_id,
                kind,
                from_state,
                to_state,
                pointer_id,
                detail,
                timestamp_ms,
            );
            Ok(PluginValue::map([
                ("seq", PluginValue::Int(seq as i64)),
                ("count", PluginValue::Int(act_rec.len() as i64)),
            ]))
        }
        other => Err(format!("unknown nv.gestures action `{other}`")),
    })
}
