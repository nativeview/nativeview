//! Runtime DevTools plugin (`nv.tv`) for Focus & TV spatial navigation inspection, D-Pad
//! simulation, and focus transition logging (`devtools` feature).

mod inspect;
mod ui;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_engine::devtools::{
    DevToolsPluginMeta, PluginActionDesc, PluginParamDesc, PluginValue,
};
use nativeview_view::devtools::ViewDevToolsPlugin;

pub use inspect::{TvFocusableNodeInfo, TvStoreFocusSummary, inspect_tv_focus_nodes};

use crate::action::{FocusDirection, RemoteAction};

/// Default bounded capacity of a [`TvDevToolsRecorder`] focus-history ring buffer.
pub const DEFAULT_TV_LOG_CAPACITY: usize = 256;

/// D-Pad / remote control action simulated or logged by the Focus & TV DevTools plugin.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TvDpadAction {
    /// Directional move upward.
    Up = 0,
    /// Directional move downward.
    Down = 1,
    /// Directional move leftward.
    Left = 2,
    /// Directional move rightward.
    Right = 3,
    /// Primary confirmation / OK / Enter action.
    Select = 4,
    /// Back / Escape / Cancel action.
    Back = 5,
}

impl TvDpadAction {
    /// Canonical display name (`"Up"`, `"Down"`, `"Left"`, `"Right"`, `"Select"`, `"Back"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Up => "Up",
            Self::Down => "Down",
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Select => "Select",
            Self::Back => "Back",
        }
    }

    /// Parses a case-insensitive D-Pad direction or action name.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "up" | "arrowup" => Some(Self::Up),
            "down" | "arrowdown" => Some(Self::Down),
            "left" | "arrowleft" => Some(Self::Left),
            "right" | "arrowright" => Some(Self::Right),
            "select" | "ok" | "enter" => Some(Self::Select),
            "back" | "escape" | "goback" => Some(Self::Back),
            _ => None,
        }
    }

    /// Converts this D-Pad action into the corresponding [`RemoteAction`].
    #[inline]
    pub const fn to_remote_action(self) -> RemoteAction {
        match self {
            Self::Up => RemoteAction::Move(FocusDirection::Up),
            Self::Down => RemoteAction::Move(FocusDirection::Down),
            Self::Left => RemoteAction::Move(FocusDirection::Left),
            Self::Right => RemoteAction::Move(FocusDirection::Right),
            Self::Select => RemoteAction::Select,
            Self::Back => RemoteAction::Back,
        }
    }

    /// Returns the cardinal [`FocusDirection`] for directional actions, or `None` for `Select`/`Back`.
    #[inline]
    pub const fn direction(self) -> Option<FocusDirection> {
        self.to_remote_action().direction()
    }
}

/// Outcome returned by an optional host D-Pad handler installed on [`TvDevToolsRecorder`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TvDpadOutcome {
    /// Node focused prior to the action.
    pub from_node: Option<u32>,
    /// Node focused after the action.
    pub to_node: Option<u32>,
    /// Whether spatial focus wrapped around an axis edge.
    pub wrapped: bool,
    /// Whether focus was confined inside a modal focus trap.
    pub trapped: bool,
}

/// One recorded D-Pad action / focus transition in [`TvDevToolsRecorder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TvFocusLogEntry {
    /// Monotonic 1-based sequence number.
    pub seq: u64,
    /// D-Pad or remote action executed.
    pub action: TvDpadAction,
    /// Previously focused `NodeId` raw value, if any.
    pub from_node: Option<u32>,
    /// Newly focused `NodeId` raw value, if any.
    pub to_node: Option<u32>,
    /// Whether focus wrapped across an edge.
    pub wrapped: bool,
    /// Whether focus was trapped inside a modal scope.
    pub trapped: bool,
    /// Timestamp in milliseconds.
    pub timestamp_ms: u64,
}

impl TvFocusLogEntry {
    pub(crate) fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            ("seq", PluginValue::Int(self.seq as i64)),
            ("action", PluginValue::str(self.action.as_str())),
            (
                "from_node",
                self.from_node
                    .map_or(PluginValue::Null, |n| PluginValue::Int(i64::from(n))),
            ),
            (
                "to_node",
                self.to_node
                    .map_or(PluginValue::Null, |n| PluginValue::Int(i64::from(n))),
            ),
            ("wrapped", PluginValue::Bool(self.wrapped)),
            ("trapped", PluginValue::Bool(self.trapped)),
            ("timestamp_ms", PluginValue::Int(self.timestamp_ms as i64)),
        ])
    }
}

type DpadHandlerFn = Box<dyn FnMut(TvDpadAction) -> TvDpadOutcome + Send>;

struct TvRecorderInner {
    capacity: usize,
    next_seq: u64,
    version: u64,
    current_focus: Option<u32>,
    entries: VecDeque<TvFocusLogEntry>,
    dpad_handler: Option<DpadHandlerFn>,
}

/// Thread-safe bounded ring buffer logging TV D-Pad actions and focus transitions for DevTools.
pub struct TvDevToolsRecorder {
    inner: Mutex<TvRecorderInner>,
}

impl std::fmt::Debug for TvDevToolsRecorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f.debug_struct("TvDevToolsRecorder")
            .field("capacity", &g.capacity)
            .field("len", &g.entries.len())
            .field("current_focus", &g.current_focus)
            .finish()
    }
}

impl Default for TvDevToolsRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl TvDevToolsRecorder {
    /// Creates a new recorder with [`DEFAULT_TV_LOG_CAPACITY`] (`256`).
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_TV_LOG_CAPACITY)
    }

    /// Creates an [`Arc`]-wrapped recorder with [`DEFAULT_TV_LOG_CAPACITY`].
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    /// Creates a new recorder bounded to `capacity.max(1)` entries.
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            inner: Mutex::new(TvRecorderInner {
                capacity: cap,
                next_seq: 0,
                version: 0,
                current_focus: None,
                entries: VecDeque::with_capacity(cap.min(64)),
                dpad_handler: None,
            }),
        }
    }

    /// Installs an optional host callback invoked whenever DevTools triggers a simulated D-Pad
    /// button or `send_dpad` action.
    pub fn set_dpad_handler<F>(&self, handler: F)
    where
        F: FnMut(TvDpadAction) -> TvDpadOutcome + Send + 'static,
    {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.dpad_handler = Some(Box::new(handler));
    }

    /// Updates the currently focused `NodeId` raw value tracked by the recorder.
    pub fn set_current_focus(&self, node_id: Option<u32>) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.current_focus = node_id;
        g.version = g.version.wrapping_add(1);
    }

    /// Returns the currently tracked focused `NodeId` raw value, if any.
    pub fn current_focus(&self) -> Option<u32> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current_focus
    }

    /// Records a directional D-Pad or focus transition entry and returns its sequence number.
    pub fn record_transition(
        &self,
        action: TvDpadAction,
        from_node: Option<u32>,
        to_node: Option<u32>,
        wrapped: bool,
        trapped: bool,
        timestamp_ms: u64,
    ) -> u64 {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.current_focus = to_node;
        Self::push_entry(&mut g, action, from_node, to_node, wrapped, trapped, timestamp_ms).seq
    }

    /// Executes a D-Pad action using the installed host handler if present, or otherwise simulates
    /// traversal across `focusables`, records the transition, and returns the logged entry.
    pub fn dispatch_dpad(
        &self,
        action: TvDpadAction,
        focusables: &[TvFocusableNodeInfo],
    ) -> TvFocusLogEntry {
        let ts = now_epoch_ms();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let outcome = if let Some(handler) = g.dpad_handler.as_mut() {
            handler(action)
        } else {
            simulate_dpad_step(action, g.current_focus, focusables)
        };
        g.current_focus = outcome.to_node;
        Self::push_entry(
            &mut g,
            action,
            outcome.from_node,
            outcome.to_node,
            outcome.wrapped,
            outcome.trapped,
            ts,
        )
    }

    fn push_entry(
        g: &mut TvRecorderInner,
        action: TvDpadAction,
        from_node: Option<u32>,
        to_node: Option<u32>,
        wrapped: bool,
        trapped: bool,
        timestamp_ms: u64,
    ) -> TvFocusLogEntry {
        g.next_seq = g.next_seq.wrapping_add(1).max(1);
        g.version = g.version.wrapping_add(1);
        let entry = TvFocusLogEntry {
            seq: g.next_seq,
            action,
            from_node,
            to_node,
            wrapped,
            trapped,
            timestamp_ms,
        };
        if g.entries.len() >= g.capacity {
            g.entries.pop_front();
        }
        g.entries.push_back(entry.clone());
        entry
    }

    /// Clears all recorded focus history entries.
    pub fn clear(&self) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.entries.clear();
        g.version = g.version.wrapping_add(1);
    }

    /// Number of retained history entries.
    pub fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .len()
    }

    /// Returns `true` when no history entries are retained.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Maximum ring-buffer capacity.
    pub fn capacity(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).capacity
    }

    /// Monotonic version counter bumped on every state/log mutation.
    pub fn version(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).version
    }

    /// Returns a cloned snapshot of all retained focus history entries.
    pub fn entries(&self) -> Vec<TvFocusLogEntry> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .iter()
            .cloned()
            .collect()
    }
}

fn simulate_dpad_step(
    action: TvDpadAction,
    current: Option<u32>,
    focusables: &[TvFocusableNodeInfo],
) -> TvDpadOutcome {
    let eligible: Vec<u32> = focusables
        .iter()
        .filter(|n| n.focusable && !n.disabled)
        .map(|n| n.node_id)
        .collect();
    match action {
        TvDpadAction::Select => TvDpadOutcome {
            from_node: current,
            to_node: current.or_else(|| eligible.first().copied()),
            wrapped: false,
            trapped: false,
        },
        TvDpadAction::Back => TvDpadOutcome {
            from_node: current,
            to_node: None,
            wrapped: false,
            trapped: false,
        },
        TvDpadAction::Right | TvDpadAction::Down => {
            if eligible.is_empty() {
                return TvDpadOutcome {
                    from_node: current,
                    to_node: current,
                    wrapped: false,
                    trapped: false,
                };
            }
            match current.and_then(|cur| eligible.iter().position(|&id| id == cur)) {
                None => TvDpadOutcome {
                    from_node: current,
                    to_node: Some(eligible[0]),
                    wrapped: false,
                    trapped: false,
                },
                Some(idx) if idx + 1 < eligible.len() => TvDpadOutcome {
                    from_node: current,
                    to_node: Some(eligible[idx + 1]),
                    wrapped: false,
                    trapped: false,
                },
                Some(_) => TvDpadOutcome {
                    from_node: current,
                    to_node: Some(eligible[0]),
                    wrapped: eligible.len() > 1,
                    trapped: false,
                },
            }
        }
        TvDpadAction::Left | TvDpadAction::Up => {
            if eligible.is_empty() {
                return TvDpadOutcome {
                    from_node: current,
                    to_node: current,
                    wrapped: false,
                    trapped: false,
                };
            }
            match current.and_then(|cur| eligible.iter().position(|&id| id == cur)) {
                None => TvDpadOutcome {
                    from_node: current,
                    to_node: Some(*eligible.last().unwrap()),
                    wrapped: false,
                    trapped: false,
                },
                Some(idx) if idx > 0 => TvDpadOutcome {
                    from_node: current,
                    to_node: Some(eligible[idx - 1]),
                    wrapped: false,
                    trapped: false,
                },
                Some(_) => TvDpadOutcome {
                    from_node: current,
                    to_node: Some(*eligible.last().unwrap()),
                    wrapped: eligible.len() > 1,
                    trapped: false,
                },
            }
        }
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn tv_plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: "nv.tv".into(),
        title: "Focus & TV".into(),
        category: "input".into(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "send_dpad".into(),
                description: "Simulate a directional D-Pad / TV remote action (Up/Down/Left/Right/Select/Back)."
                    .into(),
                params: vec![PluginParamDesc {
                    name: "direction".into(),
                    kind: "string".into(),
                    required: true,
                    description: "Action: Up | Down | Left | Right | Select | Back.".into(),
                }],
            },
            PluginActionDesc {
                name: "clear_log".into(),
                description: "Clear all recorded D-Pad and focus transition history entries.".into(),
                params: vec![],
            },
        ],
    }
}

fn arg_lookup<'a>(args: &'a [(String, PluginValue)], name: &str) -> Option<&'a PluginValue> {
    args.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

/// Builds the Focus & TV Spatial Navigation DevTools plugin (`"nv.tv"`).
pub fn tv_devtools_plugin(recorder: Arc<TvDevToolsRecorder>) -> ViewDevToolsPlugin {
    let store_summary: Rc<RefCell<TvStoreFocusSummary>> =
        Rc::new(RefCell::new(TvStoreFocusSummary::default()));

    let sync_summary = Rc::clone(&store_summary);
    let (ui_rec, ui_summary) = (Arc::clone(&recorder), Rc::clone(&store_summary));
    let snap_rec = Arc::clone(&recorder);
    let act_rec = Arc::clone(&recorder);

    ViewDevToolsPlugin::new(tv_plugin_meta(), move |ctx| {
        ui::build_tv_tab(ctx, Arc::clone(&ui_rec), Rc::clone(&ui_summary))
    })
    .with_on_sync(move |pctx| {
        *sync_summary.borrow_mut() = inspect_tv_focus_nodes(pctx.store);
    })
    .with_snapshot(move |pctx| {
        let summary = inspect_tv_focus_nodes(pctx.store);
        let history = snap_rec.entries();
        PluginValue::map([
            (
                "focused_node",
                snap_rec
                    .current_focus()
                    .map_or(PluginValue::Null, |n| PluginValue::Int(i64::from(n))),
            ),
            (
                "focusable_count",
                PluginValue::Int(summary.focusable_count as i64),
            ),
            (
                "focus_guide_count",
                PluginValue::Int(summary.focus_guide_count as i64),
            ),
            (
                "modal_trap_count",
                PluginValue::Int(summary.modal_trap_nodes.len() as i64),
            ),
            (
                "focusables",
                PluginValue::list(summary.nodes.iter().map(TvFocusableNodeInfo::to_plugin_value)),
            ),
            (
                "history",
                PluginValue::list(history.iter().map(TvFocusLogEntry::to_plugin_value)),
            ),
        ])
    })
    .with_action_handler(move |action, args, pctx| match action {
        "send_dpad" => {
            let dir_raw = arg_lookup(args, "direction")
                .and_then(PluginValue::as_str)
                .ok_or_else(|| "missing required string argument `direction`".to_owned())?;
            let dpad = TvDpadAction::parse(dir_raw)
                .ok_or_else(|| format!("invalid `direction`: `{dir_raw}`"))?;
            let summary = inspect_tv_focus_nodes(pctx.store);
            let entry = act_rec.dispatch_dpad(dpad, &summary.nodes);
            Ok(entry.to_plugin_value())
        }
        "clear_log" => {
            act_rec.clear();
            Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
        }
        other => Err(format!("unknown nv.tv action `{other}`")),
    })
}
