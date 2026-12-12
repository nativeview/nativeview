//! Opt-in NativeView DevTools inspector plugin for `nativeview-widgets` (`nv.widgets`).

use std::sync::{Arc, Mutex};

use nativeview_engine::devtools::{
    DevToolsPluginMeta, PluginActionDesc, PluginParamDesc, PluginValue,
    register_global_devtools_plugin,
};
use nativeview_reactive::LocalSignal;
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar,
};
use nativeview_view::devtools::ViewDevToolsPlugin;
use nativeview_view::{AnyView, IntoAnyView, Match, Node};

use crate::{ActiveWidgetInfo, WidgetFamily, WidgetReloadPolicy, WidgetTimelineMeta};

/// Stable DevTools plugin identifier for home-screen widget timeline inspection.
pub const WIDGETS_PLUGIN_ID: &str = "nv.widgets";

/// Snapshot of one registered widget timeline recorded in [`WidgetsDevToolsState`].
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetTimelineSnapshot {
    /// Registered widget kind identifier (e.g. `"todos"`).
    pub kind: String,
    /// Target presentation family.
    pub family: WidgetFamily,
    /// Timeline entries and reload policy.
    pub meta: WidgetTimelineMeta,
}

type ReloadHook = Arc<dyn Fn(Option<&str>) + Send + Sync>;

#[derive(Default)]
struct StateInner {
    timelines: Vec<WidgetTimelineSnapshot>,
    active_widgets: Vec<ActiveWidgetInfo>,
    reload_count: u64,
    last_reloaded_kind: Option<String>,
    on_reload: Option<ReloadHook>,
}

/// Shared state connecting registered widget timelines and reload triggers to `nv.widgets`.
#[derive(Default)]
pub struct WidgetsDevToolsState {
    inner: Mutex<StateInner>,
}

impl WidgetsDevToolsState {
    /// Creates an empty widgets DevTools state container.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or updates the latest timeline produced for `(kind, family)`.
    pub fn record_timeline(
        &self,
        kind: impl Into<String>,
        family: WidgetFamily,
        meta: WidgetTimelineMeta,
    ) {
        let kind = kind.into();
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = st
            .timelines
            .iter_mut()
            .find(|t| t.kind == kind && t.family == family)
        {
            slot.meta = meta;
        } else {
            st.timelines.push(WidgetTimelineSnapshot { kind, family, meta });
        }
    }

    /// Replaces the list of active pinned widget instances reported by the OS host.
    pub fn set_active_widgets(&self, widgets: Vec<ActiveWidgetInfo>) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active_widgets = widgets;
    }

    /// Installs an optional host callback invoked whenever `Reload All Timelines` is triggered.
    pub fn set_reload_handler(&self, f: impl Fn(Option<&str>) + Send + Sync + 'static) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).on_reload = Some(Arc::new(f));
    }

    /// Triggers a timeline reload (all kinds when `kind` is `None`).
    pub fn trigger_reload(&self, kind: Option<&str>) -> u64 {
        let (count, hook) = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.reload_count = st.reload_count.saturating_add(1);
            st.last_reloaded_kind = kind.map(str::to_owned);
            (st.reload_count, st.on_reload.clone())
        };
        if let Some(cb) = hook {
            cb(kind);
        }
        count
    }

    /// Returns how many times timeline reloads have been triggered through DevTools.
    #[must_use]
    pub fn reload_count(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reload_count
    }
}

fn reload_policy_label(policy: WidgetReloadPolicy) -> String {
    match policy {
        WidgetReloadPolicy::AtEnd => "AtEnd".to_owned(),
        WidgetReloadPolicy::AfterEpochS(ts) => format!("AfterEpochS({ts})"),
        WidgetReloadPolicy::Never => "Never".to_owned(),
    }
}

fn build_snapshot(state: &WidgetsDevToolsState) -> PluginValue {
    let st = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    PluginValue::map([
        ("reload_count", PluginValue::Int(st.reload_count as i64)),
        (
            "last_reloaded_kind",
            st.last_reloaded_kind
                .as_deref()
                .map(PluginValue::str)
                .unwrap_or(PluginValue::Null),
        ),
        (
            "timelines",
            PluginValue::list(st.timelines.iter().map(|t| {
                PluginValue::map([
                    ("kind", PluginValue::str(&t.kind)),
                    ("family", PluginValue::str(format!("{:?}", t.family))),
                    ("entry_count", PluginValue::Int(t.meta.entries.len() as i64)),
                    (
                        "reload_policy",
                        PluginValue::str(reload_policy_label(t.meta.reload_policy)),
                    ),
                    (
                        "entries",
                        PluginValue::list(t.meta.entries.iter().map(|e| {
                            PluginValue::map([
                                ("effective_epoch_s", PluginValue::Int(e.effective_epoch_s)),
                                ("relevance_score", PluginValue::Float(f64::from(e.relevance_score))),
                                ("state_bytes", PluginValue::Int(e.state_bytes.len() as i64)),
                            ])
                        })),
                    ),
                ])
            })),
        ),
        (
            "active_widgets",
            PluginValue::list(st.active_widgets.iter().map(|w| {
                PluginValue::map([
                    ("kind", PluginValue::str(&w.kind)),
                    ("family", PluginValue::Int(i64::from(w.family))),
                    ("instance_id", PluginValue::str(&w.instance_id)),
                    (
                        "config_id",
                        w.config_id
                            .as_deref()
                            .map(PluginValue::str)
                            .unwrap_or(PluginValue::Null),
                    ),
                ])
            })),
        ),
    ])
}

/// Builds the interactive NativeView DevTools plugin (`nv.widgets`) backed by `state`.
pub fn widgets_devtools_plugin(state: Arc<WidgetsDevToolsState>) -> ViewDevToolsPlugin {
    let meta = DevToolsPluginMeta {
        id: WIDGETS_PLUGIN_ID.to_owned(),
        title: "Widgets".to_owned(),
        category: "os".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![PluginActionDesc {
            name: "reload_all".into(),
            description: "Request the OS widget host to reload widget timelines".into(),
            params: vec![PluginParamDesc {
                name: "kind".into(),
                kind: "string".into(),
                required: false,
                description: "Optional widget kind (omit to reload all kinds)".into(),
            }],
        }],
    };

    let s_ui = Arc::clone(&state);
    let s_snap = Arc::clone(&state);
    let s_act = Arc::clone(&state);

    ViewDevToolsPlugin::new(meta, move |ctx| {
        let rev = LocalSignal::new(0u64);
        let pal = move || ctx.palette();
        let bump = move || rev.set(rev.get().wrapping_add(1));

        let s1 = Arc::clone(&s_ui);
        let s_body = Arc::clone(&s_ui);

        let toolbar = dt_toolbar(
            pal,
            vec![dt_button(
                "nv-widgets-reload-all",
                "Reload All Timelines",
                pal,
                move || {
                    let _ = s1.trigger_reload(None);
                    bump();
                },
            )],
        )
        .into_any_view();

        let body = Match::new(
            move || (ctx.refresh_tick.get(), rev.get()),
            move |_: &(u64, u64)| {
                let p = pal();
                let st = s_body.inner.lock().unwrap_or_else(|e| e.into_inner());
                let reload_count = st.reload_count;
                let timelines = st.timelines.clone();
                let active = st.active_widgets.clone();
                drop(st);

                let tl_rows: Vec<AnyView> = if timelines.is_empty() {
                    vec![dt_empty("No widget timelines registered yet.", pal)]
                } else {
                    timelines
                        .iter()
                        .map(|t| {
                            dt_kv(
                                format!("{} ({:?})", t.kind, t.family),
                                format!(
                                    "{} entries • {}",
                                    t.meta.entries.len(),
                                    reload_policy_label(t.meta.reload_policy)
                                ),
                                pal,
                            )
                        })
                        .collect()
                };
                let active_rows: Vec<AnyView> = if active.is_empty() {
                    vec![dt_empty("No active OS widget instances reported.", pal)]
                } else {
                    active
                        .iter()
                        .map(|w| {
                            dt_kv(
                                format!("{}#{}", w.kind, w.instance_id),
                                format!("family={}", w.family),
                                pal,
                            )
                        })
                        .collect()
                };

                Node::new()
                    .child(
                        dt_section(
                            "Widget Timelines",
                            pal,
                            vec![
                                dt_badge(
                                    format!("reloads: {reload_count}"),
                                    p.accent_fg,
                                    p.accent,
                                ),
                                Node::new().children(tl_rows).into_any_view(),
                            ],
                        )
                        .into_any_view(),
                    )
                    .child(dt_section("Active Widgets", pal, active_rows).into_any_view())
                    .into_any_view()
            },
        )
        .into_any_view();

        dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
    })
    .with_snapshot(move |_| build_snapshot(&s_snap))
    .with_action_handler(move |action, args, _| {
        let arg_str = |k: &str| {
            args.iter()
                .find(|(name, _)| name == k)
                .and_then(|(_, v)| v.as_str())
        };
        match action {
            "reload_all" => {
                let count = s_act.trigger_reload(arg_str("kind"));
                Ok(PluginValue::map([(
                    "reload_count",
                    PluginValue::Int(count as i64),
                )]))
            }
            other => Err(format!("unknown widgets action `{other}`")),
        }
    })
}

/// Registers the `nv.widgets` DevTools plugin globally on the current UI thread.
pub fn register_widgets_devtools(state: Arc<WidgetsDevToolsState>) {
    register_global_devtools_plugin(WIDGETS_PLUGIN_ID, move || {
        Box::new(widgets_devtools_plugin(Arc::clone(&state)))
    });
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use nativeview_engine::Viewport;
    use nativeview_engine::devtools::{DevToolsPlugin, PluginInspectContext, PluginValue};
    use nativeview_store::NodeStore;
    use nativeview_view::devtools::PluginTestHost;

    use crate::WidgetTimelineEntry;

    use super::*;

    #[test]
    fn widgets_plugin_headless_and_nv02_roundtrip() {
        let state = Arc::new(WidgetsDevToolsState::new());
        let cb_hits = Arc::new(AtomicUsize::new(0));
        let cb_clone = Arc::clone(&cb_hits);
        state.set_reload_handler(move |_| {
            cb_clone.fetch_add(1, Ordering::Relaxed);
        });
        state.record_timeline(
            "todos",
            WidgetFamily::SystemMedium,
            WidgetTimelineMeta {
                entries: vec![WidgetTimelineEntry {
                    effective_epoch_s: 1_700_000_000,
                    relevance_score: 0.9,
                    state_bytes: vec![1, 2, 3],
                }],
                reload_policy: WidgetReloadPolicy::AtEnd,
            },
        );

        let mut plugin = widgets_devtools_plugin(Arc::clone(&state));
        let store = NodeStore::new();
        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };

        let res = plugin.invoke("reload_all", &[], &pctx).expect("reload_all");
        assert_eq!(res.get("reload_count").and_then(PluginValue::as_i64), Some(1));
        assert_eq!(cb_hits.load(Ordering::Relaxed), 1);

        let mut host = PluginTestHost::mount(&mut plugin, &pctx);
        host.press("nv-widgets-reload-all", &mut plugin, &pctx);
        assert_eq!(state.reload_count(), 2);
        assert!(host.has_text("reloads: 2"));
    }
}
