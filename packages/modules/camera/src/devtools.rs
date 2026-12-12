//! Opt-in NativeView DevTools simulator plugin for `nativeview-camera` (`nv.camera`).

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

use crate::{BarcodeDetected, BarcodeFormat, CameraPermissionState, MemoryCameraBackend};

/// Stable DevTools plugin identifier for camera state inspection & simulation.
pub const CAMERA_PLUGIN_ID: &str = "nv.camera";

const MAX_EVENTS: usize = 64;

#[derive(Default)]
struct CameraLog {
    events: Vec<String>,
}

impl CameraLog {
    fn push(&mut self, msg: String) {
        if self.events.len() >= MAX_EVENTS {
            let _ = self.events.remove(0);
        }
        self.events.push(msg);
    }
}

fn perm_label(state: CameraPermissionState) -> &'static str {
    match state {
        CameraPermissionState::NotDetermined => "NotDetermined",
        CameraPermissionState::Granted => "Granted",
        CameraPermissionState::Denied => "Denied",
        CameraPermissionState::Restricted => "Restricted",
    }
}

fn parse_perm(raw: &str) -> Result<CameraPermissionState, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "granted" => Ok(CameraPermissionState::Granted),
        "denied" => Ok(CameraPermissionState::Denied),
        "not_determined" | "notdetermined" => Ok(CameraPermissionState::NotDetermined),
        "restricted" => Ok(CameraPermissionState::Restricted),
        other => Err(format!(
            "invalid camera permission `{other}` (expected granted|denied|not_determined|restricted)"
        )),
    }
}

fn next_perm(cur: CameraPermissionState) -> CameraPermissionState {
    match cur {
        CameraPermissionState::Granted => CameraPermissionState::Denied,
        CameraPermissionState::Denied => CameraPermissionState::NotDetermined,
        CameraPermissionState::NotDetermined => CameraPermissionState::Restricted,
        CameraPermissionState::Restricted => CameraPermissionState::Granted,
    }
}

fn build_snapshot(backend: &MemoryCameraBackend, log: &Mutex<CameraLog>) -> PluginValue {
    let cam_perm = backend
        .check_permission(false)
        .unwrap_or(CameraPermissionState::NotDetermined);
    let audio_perm = backend
        .check_permission(true)
        .unwrap_or(CameraPermissionState::NotDetermined);
    let devices = backend.list_devices().unwrap_or_default();
    let events = log.lock().unwrap_or_else(|e| e.into_inner()).events.clone();
    PluginValue::map([
        ("permission", PluginValue::str(perm_label(cam_perm))),
        ("audio_permission", PluginValue::str(perm_label(audio_perm))),
        ("session_count", PluginValue::Int(backend.session_count() as i64)),
        (
            "devices",
            PluginValue::list(devices.iter().map(|d| {
                PluginValue::map([
                    ("id", PluginValue::str(&d.id)),
                    ("name", PluginValue::str(&d.name)),
                    ("position", PluginValue::str(format!("{:?}", d.position))),
                ])
            })),
        ),
        (
            "events",
            PluginValue::list(events.into_iter().map(PluginValue::str)),
        ),
    ])
}

/// Builds the interactive NativeView DevTools plugin (`nv.camera`) backed by `backend`.
pub fn camera_devtools_plugin(backend: Arc<MemoryCameraBackend>) -> ViewDevToolsPlugin {
    let log = Arc::new(Mutex::new(CameraLog::default()));
    let meta = DevToolsPluginMeta {
        id: CAMERA_PLUGIN_ID.to_owned(),
        title: "Camera".to_owned(),
        category: "os".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "set_permission".into(),
                description: "Set simulated camera (and optional audio) permission state".into(),
                params: vec![
                    PluginParamDesc {
                        name: "state".into(),
                        kind: "string".into(),
                        required: true,
                        description: "granted|denied|not_determined|restricted".into(),
                    },
                    PluginParamDesc {
                        name: "audio".into(),
                        kind: "string".into(),
                        required: false,
                        description: "Optional microphone permission override".into(),
                    },
                ],
            },
            PluginActionDesc {
                name: "emit_barcode".into(),
                description: "Emit a simulated QR barcode detection event".into(),
                params: vec![
                    PluginParamDesc {
                        name: "value".into(),
                        kind: "string".into(),
                        required: true,
                        description: "Decoded barcode string".into(),
                    },
                    PluginParamDesc {
                        name: "session_id".into(),
                        kind: "int".into(),
                        required: false,
                        description: "Target open session id (defaults to 1)".into(),
                    },
                ],
            },
            PluginActionDesc {
                name: "clear_log".into(),
                description: "Clear the camera simulator event log".into(),
                params: vec![],
            },
        ],
    };

    let b_ui = Arc::clone(&backend);
    let l_ui = Arc::clone(&log);
    let b_snap = Arc::clone(&backend);
    let l_snap = Arc::clone(&log);
    let b_act = Arc::clone(&backend);
    let l_act = Arc::clone(&log);

    ViewDevToolsPlugin::new(meta, move |ctx| {
        let rev = LocalSignal::new(0u64);
        let pal = move || ctx.palette();
        let bump = move || rev.set(rev.get().wrapping_add(1));

        let (b1, l1) = (Arc::clone(&b_ui), Arc::clone(&l_ui));
        let (b2, l2) = (Arc::clone(&b_ui), Arc::clone(&l_ui));
        let l3 = Arc::clone(&l_ui);
        let (b_body, l_body) = (Arc::clone(&b_ui), Arc::clone(&l_ui));

        let toolbar = dt_toolbar(
            pal,
            vec![
                dt_button("nv-cam-toggle-perm", "Toggle Permission", pal, move || {
                    let cur = b1
                        .check_permission(false)
                        .unwrap_or(CameraPermissionState::NotDetermined);
                    let next = next_perm(cur);
                    b1.set_permission(next, next);
                    l1.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(format!("permission -> {}", perm_label(next)));
                    bump();
                }),
                dt_button("nv-cam-barcode", "Simulate QR", pal, move || {
                    let ok = b2
                        .emit_barcode_detected(BarcodeDetected {
                            session_id: 1,
                            format: BarcodeFormat::Qr,
                            value: "https://nativeview.org/qr-demo".into(),
                            x: 0.25,
                            y: 0.25,
                            width: 0.5,
                            height: 0.5,
                        })
                        .is_ok();
                    l2.lock().unwrap_or_else(|e| e.into_inner()).push(if ok {
                        "barcode[s1]: https://nativeview.org/qr-demo".into()
                    } else {
                        "barcode skipped: no active session #1".into()
                    });
                    bump();
                }),
                dt_button("nv-cam-clear", "Clear Log", pal, move || {
                    l3.lock().unwrap_or_else(|e| e.into_inner()).events.clear();
                    bump();
                }),
            ],
        )
        .into_any_view();

        let body = Match::new(
            move || (ctx.refresh_tick.get(), rev.get()),
            move |_: &(u64, u64)| {
                let p = pal();
                let perm = b_body
                    .check_permission(false)
                    .unwrap_or(CameraPermissionState::NotDetermined);
                let devices = b_body.list_devices().unwrap_or_default();
                let events = l_body
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .events
                    .clone();
                let (fg, bg) = match perm {
                    CameraPermissionState::Granted => (p.success, p.success_bg),
                    CameraPermissionState::Denied | CameraPermissionState::Restricted => {
                        (p.error, p.error_bg)
                    }
                    CameraPermissionState::NotDetermined => (p.warn, p.warn_bg),
                };

                let dev_rows: Vec<AnyView> = if devices.is_empty() {
                    vec![dt_empty("No virtual camera devices registered.", pal)]
                } else {
                    devices
                        .iter()
                        .map(|d| dt_kv(d.id.clone(), format!("{} ({:?})", d.name, d.position), pal))
                        .collect()
                };
                let ev_rows: Vec<AnyView> = if events.is_empty() {
                    vec![dt_empty("No camera simulator events yet.", pal)]
                } else {
                    events
                        .iter()
                        .rev()
                        .take(12)
                        .enumerate()
                        .map(|(i, e)| dt_kv(format!("#{}", events.len() - i), e.clone(), pal))
                        .collect()
                };

                Node::new()
                    .child(
                        dt_section(
                            "Camera Status",
                            pal,
                            vec![
                                dt_badge(perm_label(perm), fg, bg),
                                dt_kv("Open Sessions", b_body.session_count().to_string(), pal),
                            ],
                        )
                        .into_any_view(),
                    )
                    .child(dt_section("Devices", pal, dev_rows).into_any_view())
                    .child(dt_section("Events", pal, ev_rows).into_any_view())
                    .into_any_view()
            },
        )
        .into_any_view();

        dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
    })
    .with_snapshot(move |_| build_snapshot(&b_snap, &l_snap))
    .with_action_handler(move |action, args, _| {
        let arg_str = |k: &str| {
            args.iter()
                .find(|(name, _)| name == k)
                .and_then(|(_, v)| v.as_str())
        };
        let arg_i64 = |k: &str| {
            args.iter()
                .find(|(name, _)| name == k)
                .and_then(|(_, v)| v.as_i64())
        };
        match action {
            "set_permission" => {
                let cam = parse_perm(arg_str("state").ok_or("missing required argument `state`")?)?;
                let audio = match arg_str("audio") {
                    Some(a) => parse_perm(a)?,
                    None => cam,
                };
                b_act.set_permission(cam, audio);
                l_act
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(format!("permission -> {}", perm_label(cam)));
                Ok(PluginValue::map([
                    ("permission", PluginValue::str(perm_label(cam))),
                    ("audio_permission", PluginValue::str(perm_label(audio))),
                ]))
            }
            "emit_barcode" => {
                let value = arg_str("value").ok_or("missing required argument `value`")?;
                let session_id = arg_i64("session_id").unwrap_or(1).max(1) as u32;
                let emitted = b_act
                    .emit_barcode_detected(BarcodeDetected {
                        session_id,
                        format: BarcodeFormat::Qr,
                        value: value.to_owned(),
                        x: 0.25,
                        y: 0.25,
                        width: 0.5,
                        height: 0.5,
                    })
                    .is_ok();
                l_act
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(format!("barcode[s{session_id}]: {value}"));
                Ok(PluginValue::map([
                    ("emitted", PluginValue::Bool(emitted)),
                    ("value", PluginValue::str(value)),
                ]))
            }
            "clear_log" => {
                l_act.lock().unwrap_or_else(|e| e.into_inner()).events.clear();
                Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
            }
            other => Err(format!("unknown camera action `{other}`")),
        }
    })
}

/// Registers the `nv.camera` DevTools plugin globally on the current UI thread.
pub fn register_camera_devtools(backend: Arc<MemoryCameraBackend>) {
    register_global_devtools_plugin(CAMERA_PLUGIN_ID, move || {
        Box::new(camera_devtools_plugin(Arc::clone(&backend)))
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
    fn camera_plugin_headless_and_nv02_roundtrip() {
        let backend = Arc::new(MemoryCameraBackend::new());
        let mut plugin = camera_devtools_plugin(Arc::clone(&backend));
        let store = NodeStore::new();
        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };

        plugin
            .invoke("set_permission", &[("state".into(), PluginValue::str("denied"))], &pctx)
            .expect("set_permission");
        assert_eq!(backend.check_permission(false).unwrap(), CameraPermissionState::Denied);
        assert_eq!(
            plugin.snapshot(&pctx).get("permission").and_then(PluginValue::as_str),
            Some("Denied")
        );

        let mut host = PluginTestHost::mount(&mut plugin, &pctx);
        host.press("nv-cam-toggle-perm", &mut plugin, &pctx);
        assert_eq!(backend.check_permission(false).unwrap(), CameraPermissionState::NotDetermined);
        assert!(host.has_text("NotDetermined"));
    }
}
