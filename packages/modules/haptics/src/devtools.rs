//! Opt-in NativeView DevTools recorder/simulator plugin for `nativeview-haptics` (`nv.haptics`).

use std::sync::Arc;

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

use crate::{
    HapticsBackend, ImpactStyle, InteractionHaptic, MemoryHaptics, NotificationHaptic,
    RecordedHaptic,
};

/// Stable DevTools plugin identifier for haptic event inspection & simulation.
pub const HAPTICS_PLUGIN_ID: &str = "nv.haptics";

fn describe_haptic(ev: &RecordedHaptic) -> (&'static str, String, f64) {
    match ev {
        RecordedHaptic::Impact(style) => {
            let (name, intensity) = match style {
                ImpactStyle::Light => ("Light", 0.35),
                ImpactStyle::Medium => ("Medium", 0.65),
                ImpactStyle::Heavy => ("Heavy", 1.0),
                ImpactStyle::Soft => ("Soft", 0.30),
                ImpactStyle::Rigid => ("Rigid", 0.85),
            };
            ("impact", name.to_owned(), intensity)
        }
        RecordedHaptic::Notification(kind) => {
            let (name, intensity) = match kind {
                NotificationHaptic::Success => ("Success", 0.6),
                NotificationHaptic::Warning => ("Warning", 0.75),
                NotificationHaptic::Error => ("Error", 0.95),
            };
            ("notification", name.to_owned(), intensity)
        }
        RecordedHaptic::Selection => ("selection", "Tick".to_owned(), 0.25),
        RecordedHaptic::Interaction(kind) => ("interaction", format!("{kind:?}"), 0.5),
        RecordedHaptic::Prepare(style) => ("prepare", format!("{style:?}"), 0.0),
    }
}

fn trigger_kind(backend: &MemoryHaptics, raw: &str) -> Result<String, String> {
    let norm = raw.trim().to_ascii_lowercase();
    match norm.as_str() {
        "light" => backend.impact(ImpactStyle::Light),
        "medium" => backend.impact(ImpactStyle::Medium),
        "heavy" => backend.impact(ImpactStyle::Heavy),
        "soft" => backend.impact(ImpactStyle::Soft),
        "rigid" => backend.impact(ImpactStyle::Rigid),
        "success" => backend.notification(NotificationHaptic::Success),
        "warning" => backend.notification(NotificationHaptic::Warning),
        "error" => backend.notification(NotificationHaptic::Error),
        "selection" => backend.selection(),
        "toggle_on" => backend.interaction(InteractionHaptic::ToggleOn),
        "toggle_off" => backend.interaction(InteractionHaptic::ToggleOff),
        "long_press" => backend.interaction(InteractionHaptic::LongPress),
        other => {
            return Err(format!(
                "unknown haptic kind `{other}` (expected light|medium|heavy|soft|rigid|success|warning|error|selection|toggle_on|toggle_off|long_press)"
            ));
        }
    }
    .map_err(|st| format!("haptic trigger failed: {st:?}"))?;
    Ok(norm)
}

fn build_snapshot(backend: &MemoryHaptics) -> PluginValue {
    let log = backend.log();
    PluginValue::map([
        ("count", PluginValue::Int(log.len() as i64)),
        (
            "events",
            PluginValue::list(log.iter().map(|ev| {
                let (category, style, intensity) = describe_haptic(ev);
                PluginValue::map([
                    ("category", PluginValue::str(category)),
                    ("style", PluginValue::str(style)),
                    ("intensity", PluginValue::Float(intensity)),
                ])
            })),
        ),
    ])
}

/// Builds the interactive NativeView DevTools plugin (`nv.haptics`) backed by `backend`.
pub fn haptics_devtools_plugin(backend: Arc<MemoryHaptics>) -> ViewDevToolsPlugin {
    let meta = DevToolsPluginMeta {
        id: HAPTICS_PLUGIN_ID.to_owned(),
        title: "Haptics".to_owned(),
        category: "os".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "trigger".into(),
                description: "Trigger a simulated haptic feedback pulse".into(),
                params: vec![PluginParamDesc {
                    name: "kind".into(),
                    kind: "string".into(),
                    required: true,
                    description: "light|medium|heavy|soft|rigid|success|warning|error|selection".into(),
                }],
            },
            PluginActionDesc {
                name: "clear_log".into(),
                description: "Clear the recorded haptic event log".into(),
                params: vec![],
            },
        ],
    };

    let b_ui = Arc::clone(&backend);
    let b_snap = Arc::clone(&backend);
    let b_act = Arc::clone(&backend);

    ViewDevToolsPlugin::new(meta, move |ctx| {
        let rev = LocalSignal::new(0u64);
        let pal = move || ctx.palette();
        let bump = move || rev.set(rev.get().wrapping_add(1));

        let b1 = Arc::clone(&b_ui);
        let b2 = Arc::clone(&b_ui);
        let b3 = Arc::clone(&b_ui);
        let b4 = Arc::clone(&b_ui);
        let b5 = Arc::clone(&b_ui);
        let b6 = Arc::clone(&b_ui);
        let b_body = Arc::clone(&b_ui);

        let toolbar = dt_toolbar(
            pal,
            vec![
                dt_button("nv-hap-light", "Light", pal, move || {
                    let _ = b1.impact(ImpactStyle::Light);
                    bump();
                }),
                dt_button("nv-hap-medium", "Medium", pal, move || {
                    let _ = b2.impact(ImpactStyle::Medium);
                    bump();
                }),
                dt_button("nv-hap-heavy", "Heavy", pal, move || {
                    let _ = b3.impact(ImpactStyle::Heavy);
                    bump();
                }),
                dt_button("nv-hap-success", "Success", pal, move || {
                    let _ = b4.notification(NotificationHaptic::Success);
                    bump();
                }),
                dt_button("nv-hap-error", "Error", pal, move || {
                    let _ = b5.notification(NotificationHaptic::Error);
                    bump();
                }),
                dt_button("nv-hap-clear", "Clear Log", pal, move || {
                    b6.clear();
                    bump();
                }),
            ],
        )
        .into_any_view();

        let body = Match::new(
            move || (ctx.refresh_tick.get(), rev.get()),
            move |_: &(u64, u64)| {
                let p = pal();
                let log = b_body.log();
                let rows: Vec<AnyView> = if log.is_empty() {
                    vec![dt_empty("No haptic feedback triggered yet.", pal)]
                } else {
                    log.iter()
                        .rev()
                        .take(20)
                        .enumerate()
                        .map(|(idx, ev)| {
                            let (cat, style, intensity) = describe_haptic(ev);
                            dt_kv(
                                format!("#{} {cat}", log.len() - idx),
                                format!("{style} ({:.0}%)", intensity * 100.0),
                                pal,
                            )
                        })
                        .collect()
                };

                Node::new()
                    .child(
                        dt_section(
                            "Haptics Summary",
                            pal,
                            vec![dt_badge(
                                format!("{} pulses", log.len()),
                                p.accent_fg,
                                p.accent,
                            )],
                        )
                        .into_any_view(),
                    )
                    .child(dt_section("Haptic Event Log", pal, rows).into_any_view())
                    .into_any_view()
            },
        )
        .into_any_view();

        dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
    })
    .with_snapshot(move |_| build_snapshot(&b_snap))
    .with_action_handler(move |action, args, _| {
        let arg_str = |k: &str| {
            args.iter()
                .find(|(name, _)| name == k)
                .and_then(|(_, v)| v.as_str())
        };
        match action {
            "trigger" => {
                let kind = arg_str("kind").ok_or("missing required argument `kind`")?;
                let norm = trigger_kind(&b_act, kind)?;
                Ok(PluginValue::map([("triggered", PluginValue::str(norm))]))
            }
            "clear_log" => {
                b_act.clear();
                Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
            }
            other => Err(format!("unknown haptics action `{other}`")),
        }
    })
}

/// Registers the `nv.haptics` DevTools plugin globally on the current UI thread.
pub fn register_haptics_devtools(backend: Arc<MemoryHaptics>) {
    register_global_devtools_plugin(HAPTICS_PLUGIN_ID, move || {
        Box::new(haptics_devtools_plugin(Arc::clone(&backend)))
    });
}

#[cfg(test)]
mod tests {
    use nativeview_engine::Viewport;
    use nativeview_engine::devtools::{DevToolsPlugin, PluginInspectContext, PluginValue};
    use nativeview_store::NodeStore;
    use nativeview_view::devtools::PluginTestHost;

    use super::*;

    #[test]
    fn haptics_plugin_headless_and_nv02_roundtrip() {
        let backend = Arc::new(MemoryHaptics::new());
        let mut plugin = haptics_devtools_plugin(Arc::clone(&backend));
        let store = NodeStore::new();
        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };

        plugin
            .invoke("trigger", &[("kind".into(), PluginValue::str("heavy"))], &pctx)
            .expect("trigger heavy");
        assert_eq!(backend.log(), vec![RecordedHaptic::Impact(ImpactStyle::Heavy)]);
        assert_eq!(plugin.snapshot(&pctx).get("count").and_then(PluginValue::as_i64), Some(1));
        plugin.invoke("clear_log", &[], &pctx).expect("clear_log");

        let mut host = PluginTestHost::mount(&mut plugin, &pctx);
        host.press("nv-hap-success", &mut plugin, &pctx);
        assert_eq!(
            backend.log(),
            vec![RecordedHaptic::Notification(NotificationHaptic::Success)]
        );
        assert!(host.has_text("1 pulses"));
    }
}
