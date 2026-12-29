//! Structured Console / Log Stream DevTools plugin (`nv.console`, behind `devtools`).
//!
//! Provides [`DevToolsConsoleLog`] (thread-safe bounded ring buffer with zero `serde_json`),
//! process-wide convenience [`devtools_console()`], and [`console_devtools_plugin`] exposing
//! both an interactive NativeView tab and headless `snapshot()` / `invoke()` actions for
//! `nv debug plugin` and `nv mcp`.

use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::{ColorRgba, FlexAlign, NodeId, TimestampMs};
use nativeview_engine::devtools::{DevToolsPluginMeta, PluginActionDesc, PluginValue};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;

use crate::control::{For, Show};
use crate::devtools::kit::{
    DtPalette, dt_badge, dt_button, dt_chip, dt_empty, dt_kv, dt_scroll_pane, dt_section,
    dt_toolbar,
};
use crate::devtools::{PluginUiContext, ViewDevToolsPlugin};
use crate::{IntoAnyView, Node, Text, View};

/// Default bounded capacity of a [`DevToolsConsoleLog`] ring buffer.
pub const DEFAULT_CONSOLE_CAPACITY: usize = 512;

/// Severity level for a structured [`ConsoleLogEntry`].
#[repr(u8)]
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, nativeview_abi::ReprEnum,
)]
pub enum ConsoleLogLevel {
    /// Verbose trace diagnostic.
    Trace = 0,
    /// Debug diagnostic.
    Debug = 1,
    /// Informational runtime event.
    #[default]
    Info = 2,
    /// Non-fatal warning.
    Warn = 3,
    /// Error / failure condition.
    Error = 4,
}

impl ConsoleLogLevel {
    /// Lowercase canonical name used in wire snapshots and action parameters.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }

    /// Short uppercase label rendered in UI badges.
    #[inline]
    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::Trace => "TRACE",
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }

    /// Parses a case-insensitive level string (`"all"` maps to [`Self::Trace`]).
    /// Accepts every [`Self::as_str`] name plus the aliases `all`, `dbg`, `warning(s)` and
    /// `err(ors)`.
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("all") {
            return Some(Self::Trace);
        }
        if trimmed.eq_ignore_ascii_case("dbg") {
            return Some(Self::Debug);
        }
        if trimmed.eq_ignore_ascii_case("warning") || trimmed.eq_ignore_ascii_case("warnings") {
            return Some(Self::Warn);
        }
        if trimmed.eq_ignore_ascii_case("err") || trimmed.eq_ignore_ascii_case("errors") {
            return Some(Self::Error);
        }
        Self::ALL
            .into_iter()
            .find(|level| level.as_str().eq_ignore_ascii_case(trimmed))
    }
}

/// One structured entry recorded in a [`DevToolsConsoleLog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleLogEntry {
    /// Monotonic 1-based sequence number.
    pub seq: u64,
    /// Severity level.
    pub level: ConsoleLogLevel,
    /// Logical subsystem or module target (e.g. `"router"`, `"http"`, `"app"`).
    pub target: String,
    /// Log message text.
    pub message: String,
    /// Optional inspected node associated with this log entry.
    pub node_id: Option<NodeId>,
    /// Wall-clock timestamp in milliseconds since Unix epoch (or caller-supplied timestamp).
    pub timestamp_ms: TimestampMs,
}

impl ConsoleLogEntry {
    fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            ("seq", PluginValue::Int(self.seq as i64)),
            ("level", PluginValue::str(self.level.as_str())),
            ("target", PluginValue::str(self.target.clone())),
            ("message", PluginValue::str(self.message.clone())),
            (
                "node_id",
                self.node_id.map_or(PluginValue::Null, |id| {
                    PluginValue::Int(i64::from(id.raw()))
                }),
            ),
            (
                "timestamp_ms",
                PluginValue::Int(self.timestamp_ms.raw() as i64),
            ),
        ])
    }
}

/// Per-level entry counts currently retained in a [`DevToolsConsoleLog`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConsoleLevelCounts {
    /// Number of `Trace` entries.
    pub trace: usize,
    /// Number of `Debug` entries.
    pub debug: usize,
    /// Number of `Info` entries.
    pub info: usize,
    /// Number of `Warn` entries.
    pub warn: usize,
    /// Number of `Error` entries.
    pub error: usize,
}

impl ConsoleLevelCounts {
    /// Total entries across all severity levels.
    #[inline]
    pub const fn total(self) -> usize {
        self.trace + self.debug + self.info + self.warn + self.error
    }
}

#[derive(Debug)]
struct ConsoleLogInner {
    capacity: usize,
    next_seq: u64,
    version: u64,
    entries: VecDeque<ConsoleLogEntry>,
}

impl nativeview_abi::RevDequeState for ConsoleLogInner {
    type Entry = ConsoleLogEntry;
    fn deque_and_rev_mut(&mut self) -> (&mut VecDeque<ConsoleLogEntry>, &mut u64) {
        (&mut self.entries, &mut self.version)
    }
}

/// Thread-safe bounded ring buffer storing structured runtime console logs for DevTools.
#[derive(Debug)]
pub struct DevToolsConsoleLog {
    inner: Mutex<ConsoleLogInner>,
}

impl Default for DevToolsConsoleLog {
    fn default() -> Self {
        Self::new()
    }
}

impl DevToolsConsoleLog {
    /// Creates a new [`DevToolsConsoleLog`] with [`DEFAULT_CONSOLE_CAPACITY`] (`512`).
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_CONSOLE_CAPACITY)
    }

    /// Creates an [`Arc`]-wrapped [`DevToolsConsoleLog`] with [`DEFAULT_CONSOLE_CAPACITY`].
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    /// Creates a new [`DevToolsConsoleLog`] bounded to `capacity.max(1)` entries.
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            inner: Mutex::new(ConsoleLogInner {
                capacity: cap,
                next_seq: 0,
                version: 0,
                entries: VecDeque::with_capacity(cap.min(64)),
            }),
        }
    }

    /// Maximum number of retained log entries before oldest entries are evicted.
    pub fn capacity(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capacity
    }

    /// Current number of retained log entries.
    pub fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .len()
    }

    /// Returns `true` when no log entries are currently stored.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Monotonic mutation counter bumped on every append or clear.
    pub fn version(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).version
    }

    /// Appends a structured log entry stamped with the current Unix time in milliseconds.
    pub fn log(
        &self,
        level: ConsoleLogLevel,
        target: impl Into<String>,
        message: impl Into<String>,
        node_id: Option<NodeId>,
    ) -> u64 {
        self.log_with_timestamp(level, target, message, node_id, now_epoch_ms())
    }

    /// Appends a structured log entry with an explicit `timestamp_ms`.
    pub fn log_with_timestamp(
        &self,
        level: ConsoleLogLevel,
        target: impl Into<String>,
        message: impl Into<String>,
        node_id: Option<NodeId>,
        timestamp_ms: u64,
    ) -> u64 {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.next_seq = guard.next_seq.wrapping_add(1).max(1);
        guard.version = guard.version.wrapping_add(1);
        let seq = guard.next_seq;
        if guard.entries.len() >= guard.capacity {
            guard.entries.pop_front();
        }
        guard.entries.push_back(ConsoleLogEntry {
            seq,
            level,
            target: target.into(),
            message: message.into(),
            node_id,
            timestamp_ms: TimestampMs(timestamp_ms),
        });
        seq
    }

    /// Appends a [`ConsoleLogLevel::Trace`] entry.
    pub fn trace(&self, target: impl Into<String>, message: impl Into<String>) -> u64 {
        self.log(ConsoleLogLevel::Trace, target, message, None)
    }

    /// Appends a [`ConsoleLogLevel::Debug`] entry.
    pub fn debug(&self, target: impl Into<String>, message: impl Into<String>) -> u64 {
        self.log(ConsoleLogLevel::Debug, target, message, None)
    }

    /// Appends a [`ConsoleLogLevel::Info`] entry.
    pub fn info(&self, target: impl Into<String>, message: impl Into<String>) -> u64 {
        self.log(ConsoleLogLevel::Info, target, message, None)
    }

    /// Appends a [`ConsoleLogLevel::Warn`] entry.
    pub fn warn(&self, target: impl Into<String>, message: impl Into<String>) -> u64 {
        self.log(ConsoleLogLevel::Warn, target, message, None)
    }

    /// Appends a [`ConsoleLogLevel::Error`] entry.
    pub fn error(&self, target: impl Into<String>, message: impl Into<String>) -> u64 {
        self.log(ConsoleLogLevel::Error, target, message, None)
    }

    /// Clears all retained log entries.
    pub fn clear(&self) {
        nativeview_abi::clear_rev_mutex(&self.inner);
    }

    /// Returns a cloned snapshot of all retained entries (oldest first).
    pub fn entries(&self) -> Vec<ConsoleLogEntry> {
        nativeview_abi::clone_deque_entries(&nativeview_abi::lock_unpoison(&self.inner).entries)
    }

    /// Returns a cloned snapshot of retained entries with `entry.level >= min_level`.
    pub fn entries_filtered(&self, min_level: ConsoleLogLevel) -> Vec<ConsoleLogEntry> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .iter()
            .filter(|e| e.level >= min_level)
            .cloned()
            .collect()
    }

    /// Computes per-level counts across all retained entries.
    pub fn counts(&self) -> ConsoleLevelCounts {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut c = ConsoleLevelCounts::default();
        for e in &guard.entries {
            match e.level {
                ConsoleLogLevel::Trace => c.trace += 1,
                ConsoleLogLevel::Debug => c.debug += 1,
                ConsoleLogLevel::Info => c.info += 1,
                ConsoleLogLevel::Warn => c.warn += 1,
                ConsoleLogLevel::Error => c.error += 1,
            }
        }
        c
    }
}

static GLOBAL_CONSOLE: OnceLock<Arc<DevToolsConsoleLog>> = OnceLock::new();

/// Returns the process-global shared [`DevToolsConsoleLog`] instance.
pub fn devtools_console() -> &'static Arc<DevToolsConsoleLog> {
    GLOBAL_CONSOLE.get_or_init(DevToolsConsoleLog::shared)
}

use super::plugin::{plugin_arg as arg_lookup, plugin_param as param};
use nativeview_abi::now_epoch_ms;

fn console_plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: "nv.console".into(),
        title: "Console".into(),
        category: "diagnostics".into(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "log".into(),
                description: "Append a structured log entry to the DevTools console stream.".into(),
                params: vec![
                    param(
                        "level",
                        "string",
                        true,
                        "Severity: trace | debug | info | warn | error.",
                    ),
                    param(
                        "target",
                        "string",
                        false,
                        "Subsystem target (defaults to \"app\").",
                    ),
                    param("message", "string", true, "Log message text."),
                    param("node_id", "int", false, "Optional NodeId raw value."),
                ],
            },
            PluginActionDesc {
                name: "filter".into(),
                description: "Set the minimum severity level displayed and returned in snapshots."
                    .into(),
                params: vec![param(
                    "min_level",
                    "string",
                    true,
                    "Minimum level: all | trace | debug | info | warn | error.",
                )],
            },
            PluginActionDesc {
                name: "clear".into(),
                description: "Clear all retained entries in the DevTools console log.".into(),
                params: vec![],
            },
        ],
    }
}

fn level_colors(level: ConsoleLogLevel, p: DtPalette) -> (ColorRgba, ColorRgba) {
    match level {
        ConsoleLogLevel::Error => (p.error, p.error_bg),
        ConsoleLogLevel::Warn => (p.warn, p.warn_bg),
        ConsoleLogLevel::Info => (p.accent_fg, p.accent),
        ConsoleLogLevel::Debug => (p.tag, p.bg_elevated),
        ConsoleLogLevel::Trace => (p.text_muted, p.bg_elevated),
    }
}

fn render_console_row(
    entry: ConsoleLogEntry,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> impl View {
    let p_now = pal();
    let (fg, bg) = level_colors(entry.level, p_now);
    let node_badge = entry
        .node_id
        .map(|id| dt_badge(format!("#{}", id.raw()), p_now.tag, p_now.bg_elevated));

    let mut row = Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .bg(p.bg_elevated)
        })
        .child(dt_badge(entry.level.badge_label(), fg, bg))
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_shrink(0.0)
                        .text_color(p.tag)
                        .font_size(10.0)
                        .font_weight(600)
                })
                .child(Text(entry.target)),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                        .text_color(p.text)
                        .font_size(11.0)
                })
                .child(Text(entry.message)),
        );
    if let Some(nb) = node_badge {
        row = row.child(nb);
    }
    row
}

/// Builds the structured Console / Log Stream DevTools plugin (`"nv.console"`).
///
/// Pass [`Arc::clone(devtools_console())`](devtools_console) to bind the process-global console,
/// or a dedicated [`Arc<DevToolsConsoleLog>`] for an isolated surface or test.
pub fn console_devtools_plugin(log: Arc<DevToolsConsoleLog>) -> ViewDevToolsPlugin {
    let min_level = Rc::new(Cell::new(ConsoleLogLevel::Trace));
    let (ui_log, ui_min) = (Arc::clone(&log), Rc::clone(&min_level));
    let (snap_log, snap_min) = (Arc::clone(&log), Rc::clone(&min_level));
    let (act_log, act_min) = (Arc::clone(&log), Rc::clone(&min_level));

    ViewDevToolsPlugin::new(console_plugin_meta(), move |ctx: PluginUiContext| {
        let pal = move || ctx.palette();
        let ui_rev = LocalSignal::new(0u64);
        let filter_sig = LocalSignal::new(ui_min.get());

        let make_chip = |tid: &'static str, label: &'static str, lvl: ConsoleLogLevel| {
            let shared_a = Rc::clone(&ui_min);
            let shared_b = Rc::clone(&ui_min);
            dt_chip(
                tid,
                label,
                move || {
                    let _ = (ctx.refresh_tick.get(), ui_rev.get(), filter_sig.get());
                    shared_a.get() == lvl
                },
                pal,
                move || {
                    shared_b.set(lvl);
                    filter_sig.set(lvl);
                    ui_rev.set(ui_rev.with_untracked(|v| v.wrapping_add(1)));
                },
            )
        };

        let clear_log = Arc::clone(&ui_log);
        let toolbar = dt_toolbar(
            pal,
            vec![
                make_chip("console-filter-all", "All", ConsoleLogLevel::Trace),
                make_chip("console-filter-error", "Errors", ConsoleLogLevel::Error),
                make_chip("console-filter-warn", "Warnings", ConsoleLogLevel::Warn),
                make_chip("console-filter-info", "Info", ConsoleLogLevel::Info),
                dt_button("console-clear", "Clear", pal, move || {
                    clear_log.clear();
                    ui_rev.set(ui_rev.with_untracked(|v| v.wrapping_add(1)));
                }),
            ],
        )
        .into_any_view();

        let counts_log = Arc::clone(&ui_log);
        let summary_section = dt_section(
            "Level Counts",
            pal,
            vec![
                Node::new()
                    .test_id("console-counts-summary")
                    .style(move || TypedStyle::new().text_color(pal().text).font_size(11.0))
                    .child(Text(move || {
                        let _ = (ctx.refresh_tick.get(), ui_rev.get());
                        let c = counts_log.counts();
                        format!(
                            "Errors: {}  Warnings: {}  Info: {}  Debug: {}  Total: {}",
                            c.error,
                            c.warn,
                            c.info,
                            c.debug,
                            c.total()
                        )
                    }))
                    .into_any_view(),
                dt_kv("Capacity", ui_log.capacity().to_string(), pal),
            ],
        )
        .into_any_view();

        let (show_log, show_min) = (Arc::clone(&ui_log), Rc::clone(&ui_min));
        let (list_log, list_min) = (Arc::clone(&ui_log), Rc::clone(&ui_min));
        let log_stream = dt_section(
            "Log Stream",
            pal,
            vec![
                Show::new(
                    move || {
                        let _ = (ctx.refresh_tick.get(), ui_rev.get(), filter_sig.get());
                        !show_log.entries_filtered(show_min.get()).is_empty()
                    },
                    move || {
                        let (each_log, each_min) = (Arc::clone(&list_log), Rc::clone(&list_min));
                        For::new(
                            move || {
                                let _ = (ctx.refresh_tick.get(), ui_rev.get(), filter_sig.get());
                                each_log.entries_filtered(each_min.get())
                            },
                            |e| e.seq,
                            move |item| render_console_row(item.get(), pal),
                        )
                    },
                )
                .fallback(move || dt_empty("No console entries matching current filter.", pal))
                .into_any_view(),
            ],
        )
        .into_any_view();

        dt_scroll_pane(pal, vec![toolbar, summary_section, log_stream]).into_any_view()
    })
    .with_snapshot(move |_ctx| {
        let min = snap_min.get();
        let c = snap_log.counts();
        let entries: Vec<PluginValue> = snap_log
            .entries_filtered(min)
            .into_iter()
            .map(|e| e.to_plugin_value())
            .collect();
        PluginValue::map([
            ("total", PluginValue::Int(c.total() as i64)),
            ("capacity", PluginValue::Int(snap_log.capacity() as i64)),
            ("min_level", PluginValue::str(min.as_str())),
            (
                "counts",
                PluginValue::map([
                    ("trace", PluginValue::Int(c.trace as i64)),
                    ("debug", PluginValue::Int(c.debug as i64)),
                    ("info", PluginValue::Int(c.info as i64)),
                    ("warn", PluginValue::Int(c.warn as i64)),
                    ("error", PluginValue::Int(c.error as i64)),
                ]),
            ),
            ("entries", PluginValue::List(entries)),
        ])
    })
    .with_action_handler(move |action, args, _ctx| match action {
        "log" => {
            let level_str = arg_lookup(args, "level")
                .and_then(PluginValue::as_str)
                .ok_or_else(|| "missing required string argument `level`".to_owned())?;
            let level = ConsoleLogLevel::parse(level_str)
                .ok_or_else(|| format!("invalid log level `{level_str}`"))?;
            let message = arg_lookup(args, "message")
                .and_then(PluginValue::as_str)
                .ok_or_else(|| "missing required string argument `message`".to_owned())?;
            let target = arg_lookup(args, "target")
                .and_then(PluginValue::as_str)
                .unwrap_or("app");
            let node_id = match arg_lookup(args, "node_id") {
                None | Some(PluginValue::Null) => None,
                Some(v) => {
                    let raw = v
                        .as_i64()
                        .ok_or_else(|| "`node_id` must be an integer".to_owned())?;
                    u32::try_from(raw)
                        .map(|raw| Some(NodeId::from_raw_or_null(raw)))
                        .map_err(|_| "`node_id` must fit in u32".to_owned())?
                }
            };
            let seq = act_log.log(level, target, message, node_id);
            Ok(PluginValue::map([
                ("seq", PluginValue::Int(seq as i64)),
                ("total", PluginValue::Int(act_log.len() as i64)),
            ]))
        }
        "filter" => {
            let raw = arg_lookup(args, "min_level")
                .and_then(PluginValue::as_str)
                .ok_or_else(|| "missing required string argument `min_level`".to_owned())?;
            let level =
                ConsoleLogLevel::parse(raw).ok_or_else(|| format!("invalid min_level `{raw}`"))?;
            act_min.set(level);
            let matching = act_log.entries_filtered(level).len();
            Ok(PluginValue::map([
                ("min_level", PluginValue::str(level.as_str())),
                ("matching", PluginValue::Int(matching as i64)),
            ]))
        }
        "clear" => {
            act_log.clear();
            Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
        }
        other => Err(format!("unknown nv.console action `{other}`")),
    })
}
