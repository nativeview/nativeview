//! Opt-in NativeView DevTools simulator plugin for `nativeview-media-picker` (`nv.media_picker`).

use std::sync::{Arc, Mutex};

use nativeview_abi::{NvModStatus, SurfaceToken};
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

use crate::{MediaKind, MediaPickerBackend, MemoryMediaPicker, PickedMedia};

/// Stable DevTools plugin identifier for media-picker simulation.
pub const MEDIA_PICKER_PLUGIN_ID: &str = "nv.media_picker";

const MAX_LOG: usize = 64;

#[derive(Default)]
struct PickerSimLog {
    seq: u64,
    queued_count: usize,
    events: Vec<String>,
}

impl PickerSimLog {
    fn push(&mut self, msg: String) {
        if self.events.len() >= MAX_LOG {
            let _ = self.events.remove(0);
        }
        self.events.push(msg);
    }

    fn next_sample(&mut self, kind: MediaKind, uri: Option<&str>) -> PickedMedia {
        self.seq = self.seq.wrapping_add(1);
        let is_video = kind == MediaKind::Video;
        PickedMedia {
            asset_id: format!("mock-asset-{}", self.seq),
            uri_or_path: uri
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    if is_video {
                        format!("file:///tmp/mock-video-{}.mp4", self.seq)
                    } else {
                        format!("file:///tmp/mock-photo-{}.jpg", self.seq)
                    }
                }),
            mime_type: if is_video {
                "video/mp4".into()
            } else {
                "image/jpeg".into()
            },
            kind,
            width: 1920,
            height: 1080,
            duration_ms: if is_video { 4_500 } else { 0 },
            file_size_bytes: if is_video { 2_400_000 } else { 320_000 },
            thumbnail_uri: None,
        }
    }
}

fn enqueue_sample(
    backend: &MemoryMediaPicker,
    log: &Mutex<PickerSimLog>,
    kind: MediaKind,
    uri: Option<&str>,
) -> PickedMedia {
    let item = {
        let mut st = log.lock().unwrap_or_else(|e| e.into_inner());
        let item = st.next_sample(kind, uri);
        st.queued_count += 1;
        st.push(format!("queued {:?}: {}", kind, item.uri_or_path));
        item
    };
    backend.enqueue_pick_result(Ok(vec![item.clone()]));
    item
}

fn build_snapshot(backend: &MemoryMediaPicker, log: &Mutex<PickerSimLog>) -> PluginValue {
    let caps = backend.capabilities(SurfaceToken::NULL).ok();
    let backend_events = backend.events();
    let st = log.lock().unwrap_or_else(|e| e.into_inner());
    PluginValue::map([
        ("queued_picks", PluginValue::Int(st.queued_count as i64)),
        (
            "supports_embedded_picker",
            PluginValue::Bool(caps.is_some_and(|c| c.supports_embedded_picker)),
        ),
        (
            "supports_video",
            PluginValue::Bool(caps.is_some_and(|c| c.supports_video)),
        ),
        (
            "backend_event_count",
            PluginValue::Int(backend_events.len() as i64),
        ),
        (
            "events",
            PluginValue::list(st.events.iter().map(PluginValue::str)),
        ),
    ])
}

/// Builds the interactive NativeView DevTools plugin (`nv.media_picker`) backed by `backend`.
pub fn media_picker_devtools_plugin(backend: Arc<MemoryMediaPicker>) -> ViewDevToolsPlugin {
    let log = Arc::new(Mutex::new(PickerSimLog::default()));
    let meta = DevToolsPluginMeta {
        id: MEDIA_PICKER_PLUGIN_ID.to_owned(),
        title: "Media Picker".to_owned(),
        category: "os".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "enqueue_sample".into(),
                description: "Enqueue a mock picked photo or video for the next pick_media call".into(),
                params: vec![
                    PluginParamDesc {
                        name: "kind".into(),
                        kind: "string".into(),
                        required: false,
                        description: "image|video (defaults to image)".into(),
                    },
                    PluginParamDesc {
                        name: "uri".into(),
                        kind: "string".into(),
                        required: false,
                        description: "Optional mock URI/path".into(),
                    },
                ],
            },
            PluginActionDesc {
                name: "enqueue_cancel".into(),
                description: "Enqueue a cancelled pick result for the next pick_media call".into(),
                params: vec![],
            },
            PluginActionDesc {
                name: "clear_log".into(),
                description: "Clear the DevTools simulator log".into(),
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
        let (b3, l3) = (Arc::clone(&b_ui), Arc::clone(&l_ui));
        let l4 = Arc::clone(&l_ui);
        let (b_body, l_body) = (Arc::clone(&b_ui), Arc::clone(&l_ui));

        let toolbar = dt_toolbar(
            pal,
            vec![
                dt_button("nv-mp-queue-photo", "Queue Photo", pal, move || {
                    let _ = enqueue_sample(&b1, &l1, MediaKind::Image, None);
                    bump();
                }),
                dt_button("nv-mp-queue-video", "Queue Video", pal, move || {
                    let _ = enqueue_sample(&b2, &l2, MediaKind::Video, None);
                    bump();
                }),
                dt_button("nv-mp-queue-cancel", "Queue Cancel", pal, move || {
                    b3.enqueue_pick_result(Err(NvModStatus::Cancelled));
                    l3.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push("queued Cancelled".into());
                    bump();
                }),
                dt_button("nv-mp-clear", "Clear Log", pal, move || {
                    l4.lock().unwrap_or_else(|e| e.into_inner()).events.clear();
                    bump();
                }),
            ],
        )
        .into_any_view();

        let body = Match::new(
            move || (ctx.refresh_tick.get(), rev.get()),
            move |_: &(u64, u64)| {
                let p = pal();
                let st = l_body.lock().unwrap_or_else(|e| e.into_inner());
                let queued = st.queued_count;
                let events = st.events.clone();
                drop(st);
                let rows: Vec<AnyView> = if events.is_empty() {
                    vec![dt_empty("No simulated media picks queued yet.", pal)]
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
                            "Media Picker Status",
                            pal,
                            vec![
                                dt_badge(format!("queued: {queued}"), p.accent_fg, p.accent),
                                dt_kv(
                                    "Embedded Events",
                                    b_body.events().len().to_string(),
                                    pal,
                                ),
                            ],
                        )
                        .into_any_view(),
                    )
                    .child(dt_section("Simulator Log", pal, rows).into_any_view())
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
        match action {
            "enqueue_sample" => {
                let kind = match arg_str("kind").unwrap_or("image").to_ascii_lowercase().as_str() {
                    "image" | "photo" => MediaKind::Image,
                    "video" => MediaKind::Video,
                    other => return Err(format!("invalid kind `{other}` (expected image|video)")),
                };
                let item = enqueue_sample(&b_act, &l_act, kind, arg_str("uri"));
                Ok(PluginValue::map([
                    ("asset_id", PluginValue::str(item.asset_id)),
                    ("uri", PluginValue::str(item.uri_or_path)),
                ]))
            }
            "enqueue_cancel" => {
                b_act.enqueue_pick_result(Err(NvModStatus::Cancelled));
                l_act
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push("queued Cancelled".into());
                Ok(PluginValue::map([("queued", PluginValue::str("cancelled"))]))
            }
            "clear_log" => {
                l_act.lock().unwrap_or_else(|e| e.into_inner()).events.clear();
                Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
            }
            other => Err(format!("unknown media_picker action `{other}`")),
        }
    })
}

/// Registers the `nv.media_picker` DevTools plugin globally on the current UI thread.
pub fn register_media_picker_devtools(backend: Arc<MemoryMediaPicker>) {
    register_global_devtools_plugin(MEDIA_PICKER_PLUGIN_ID, move || {
        Box::new(media_picker_devtools_plugin(Arc::clone(&backend)))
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
    fn media_picker_plugin_headless_and_nv02_roundtrip() {
        let backend = Arc::new(MemoryMediaPicker::new());
        let mut plugin = media_picker_devtools_plugin(Arc::clone(&backend));
        let store = NodeStore::new();
        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };

        let queued = plugin
            .invoke("enqueue_sample", &[("kind".into(), PluginValue::str("video"))], &pctx)
            .expect("enqueue_sample");
        assert!(queued.get("asset_id").and_then(PluginValue::as_str).is_some());
        assert_eq!(
            plugin.snapshot(&pctx).get("queued_picks").and_then(PluginValue::as_i64),
            Some(1)
        );

        let mut host = PluginTestHost::mount(&mut plugin, &pctx);
        host.press("nv-mp-queue-photo", &mut plugin, &pctx);
        assert!(host.has_text("queued: 2"));
    }
}
