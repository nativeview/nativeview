//! Shared domain model and `#[widget_action]` handlers for `nativeview-example-widgets-demo`.

use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_codec::NvCodec;
use nativeview_widgets::{
    current_wall_ns, widget_action, LiveActivitySegment, LiveActivitySummary, WidgetDomain,
    WidgetOutboxStore, WidgetRuntime, WidgetStateSnapshot,
};

pub const KIND_TODOS: &str = "todos";
pub const KIND_FOCUS: &str = "focus";
pub const KIND_STATUS: &str = "status";
pub const KIND_CELESTIAL: &str = "celestial";

/// Active visual phase of the Daytime / Moon Live Activity demo (`kind = "celestial"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, NvCodec)]
pub enum CelestialMode {
    #[default]
    Daytime,
    Moon,
}

impl CelestialMode {
    /// Returns the opposite phase (`Daytime <-> Moon`).
    #[inline]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Daytime => Self::Moon,
            Self::Moon => Self::Daytime,
        }
    }
}

/// One checklist item rendered in the `"todos"` widget.
#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub struct DemoTodo {
    pub id: u32,
    pub title: String,
    pub done: bool,
}

/// Canonical domain state folded across `widget-state.nv` + `outbox/*.nv-op`.
#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub struct DemoDomain {
    pub todos: Vec<DemoTodo>,
    pub focus_start_s: i64,
    pub focus_end_s: i64,
    pub cpu_pct: u8,
    pub battery_pct: u8,
    pub sample_tick: u32,
    pub celestial_mode: CelestialMode,
    pub celestial_rev: u64,
}

impl Default for DemoDomain {
    fn default() -> Self {
        let now_s = current_epoch_s();
        Self {
            todos: vec![
                DemoTodo {
                    id: 1,
                    title: "iOS WidgetKit".to_owned(),
                    done: true,
                },
                DemoTodo {
                    id: 2,
                    title: "Android APK".to_owned(),
                    done: false,
                },
                DemoTodo {
                    id: 3,
                    title: "Dark theme".to_owned(),
                    done: false,
                },
            ],
            focus_start_s: now_s,
            focus_end_s: now_s + 25 * 60,
            cpu_pct: 42,
            battery_pct: 84,
            sample_tick: 1,
            celestial_mode: CelestialMode::Daytime,
            celestial_rev: 1,
        }
    }
}

/// Deterministic local widget mutations persisted in the HLC outbox.
#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub enum DemoWidgetOp {
    ToggleTodo { id: u32, done: bool },
    ResetTodos,
    ExtendFocus { extra_s: i64 },
    RefreshMetrics,
    ToggleCelestial,
}

impl WidgetDomain for DemoDomain {
    type Op = DemoWidgetOp;

    fn apply(&mut self, op: &Self::Op) {
        match op {
            DemoWidgetOp::ToggleTodo { id, done } => {
                if let Some(item) = self.todos.iter_mut().find(|t| t.id == *id) {
                    item.done = *done;
                }
            }
            DemoWidgetOp::ResetTodos => {
                for item in &mut self.todos {
                    item.done = false;
                }
            }
            DemoWidgetOp::ExtendFocus { extra_s } => {
                let now_s = current_epoch_s();
                if self.focus_end_s <= now_s {
                    self.focus_start_s = now_s;
                    self.focus_end_s = now_s.saturating_add(*extra_s);
                } else {
                    self.focus_end_s = self.focus_end_s.saturating_add(*extra_s);
                }
            }
            DemoWidgetOp::RefreshMetrics => {
                self.sample_tick = self.sample_tick.wrapping_add(1);
                let phase = (self.sample_tick % 5) as u8;
                self.cpu_pct = 28 + phase * 14;
                self.battery_pct = 92u8.saturating_sub(phase * 6);
            }
            DemoWidgetOp::ToggleCelestial => {
                self.celestial_mode = self.celestial_mode.toggled();
                self.celestial_rev = self.celestial_rev.wrapping_add(1).max(1);
            }
        }
    }
}

#[widget_action(name = "demo.v1.toggle_todo", reload = "todos")]
pub fn toggle_todo(id: u32, #[toggle_value] done: bool) -> DemoWidgetOp {
    DemoWidgetOp::ToggleTodo { id, done }
}

#[widget_action(name = "demo.v1.reset_todos", reload = "todos")]
pub fn reset_todos() -> DemoWidgetOp {
    DemoWidgetOp::ResetTodos
}

#[widget_action(name = "demo.v1.extend_focus", reload = "focus")]
pub fn extend_focus(extra_s: i64) -> DemoWidgetOp {
    DemoWidgetOp::ExtendFocus { extra_s }
}

#[widget_action(name = "demo.v1.refresh_metrics", reload = "status")]
pub fn refresh_metrics() -> DemoWidgetOp {
    DemoWidgetOp::RefreshMetrics
}

#[widget_action(name = "demo.v1.toggle_celestial", reload = "celestial")]
pub fn toggle_celestial() -> DemoWidgetOp {
    DemoWidgetOp::ToggleCelestial
}

/// Builds the structured OS [`LiveActivitySummary`] (used by Android 16+ `Notification.ProgressStyle`
/// Live Updates and host accessibility summaries) for `mode`.
pub fn celestial_summary(mode: CelestialMode) -> LiveActivitySummary {
    use nativeview_widgets::{LiveActivityAction, LiveActivityPoint};
    match mode {
        CelestialMode::Daytime => LiveActivitySummary {
            title: "Daytime — 82% done".to_owned(),
            subtitle: Some("Sunset at 6:44 PM".to_owned()),
            short_critical_text: Some("2h 26m".to_owned()),
            progress: Some(0.82),
            accent_rgba: Some(0xF59E_0BFF),
            segments: vec![
                LiveActivitySegment {
                    length: 82,
                    color_rgba: 0x3B82_F6FF,
                },
                LiveActivitySegment {
                    length: 18,
                    color_rgba: 0xF59E_0BFF,
                },
            ],
            points: vec![
                LiveActivityPoint {
                    position: 0.5,
                    color_rgba: Some(0xFBBF_24FF),
                },
                LiveActivityPoint {
                    position: 0.85,
                    color_rgba: Some(0xF973_16FF),
                },
            ],
            styled_by_progress: Some(true),
            tracker_icon_uri: None,
            start_icon_uri: None,
            end_icon_uri: None,
            timer: None,
            url: Some("nvwidgets://celestial/daytime".to_owned()),
            actions: vec![LiveActivityAction {
                id: "toggle_mode".to_owned(),
                label: "Switch to Moon".to_owned(),
                url: None,
                foreground: false,
            }],
        },
        CelestialMode::Moon => LiveActivitySummary {
            title: "Almost full — 80.4% lit".to_owned(),
            subtitle: Some("Full moon in 4 days".to_owned()),
            short_critical_text: Some("9h 7m".to_owned()),
            progress: Some(0.804),
            accent_rgba: Some(0xC7D2_FEFF),
            segments: vec![
                LiveActivitySegment {
                    length: 80,
                    color_rgba: 0x6366_F1FF,
                },
                LiveActivitySegment {
                    length: 20,
                    color_rgba: 0xCBD5_E1FF,
                },
            ],
            points: vec![LiveActivityPoint {
                position: 0.5,
                color_rgba: Some(0xA5B4_FCFF),
            }],
            styled_by_progress: Some(true),
            tracker_icon_uri: None,
            start_icon_uri: None,
            end_icon_uri: None,
            timer: None,
            url: Some("nvwidgets://celestial/moon".to_owned()),
            actions: vec![LiveActivityAction {
                id: "toggle_mode".to_owned(),
                label: "Switch to Daytime".to_owned(),
                url: None,
                foreground: false,
            }],
        },
    }
}

/// Returns current wall-clock Unix epoch seconds (clamped to >= 1_700_000_000 for sanity).
#[inline]
pub fn current_epoch_s() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(1_700_000_000)
}

/// Folds and drains the current domain state from the configured shared container.
///
/// Seeds `widget-state.nv` once on first access and drains committed `outbox/*.nv-op` files
/// into `widget-state.nv` so `ExtendFocus` evaluates wall time once without drifting on later
/// reads and `outbox/` never fills past `MAX_PENDING_OPS`.
pub fn load_current_domain() -> DemoDomain {
    let Some(dir) = WidgetRuntime::container_dir() else {
        return DemoDomain::default();
    };
    let store = WidgetOutboxStore::new(dir);
    let now_ns = current_wall_ns();
    let mut snapshot = match store.read_snapshot::<DemoDomain>() {
        Ok(Some(snap)) => snap,
        Ok(None) => {
            let seed = WidgetStateSnapshot {
                snapshot_version: 1,
                domain: DemoDomain::default(),
                ..Default::default()
            };
            let _ = store.publish_snapshot(&seed);
            seed
        }
        Err(_) => WidgetStateSnapshot {
            snapshot_version: 1,
            domain: DemoDomain::default(),
            ..Default::default()
        },
    };
    if store.drain_into_snapshot(&mut snapshot, now_ns).is_ok() {
        return snapshot.domain;
    }
    store
        .fold_state::<DemoDomain>(now_ns)
        .map(|folded| folded.domain)
        .unwrap_or(snapshot.domain)
}
