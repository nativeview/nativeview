//! Opt-in NativeView DevTools inspector/simulator plugin for `nativeview-clipboard` (`nv.clipboard`).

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

use crate::{ClipboardBackend, ClipboardFormat, MemoryClipboard, validate_clipboard_text};

/// Stable DevTools plugin identifier for clipboard inspection/simulation.
pub const CLIPBOARD_PLUGIN_ID: &str = "nv.clipboard";

const MAX_LOG_ENTRIES: usize = 64;

#[derive(Clone)]
struct ClipboardLogEntry {
    op: &'static str,
    preview: String,
}

#[derive(Default)]
struct ClipboardHistory {
    entries: Vec<ClipboardLogEntry>,
}

impl ClipboardHistory {
    fn push(&mut self, op: &'static str, preview: String) {
        if self.entries.len() >= MAX_LOG_ENTRIES {
            let _ = self.entries.remove(0);
        }
        self.entries.push(ClipboardLogEntry { op, preview });
    }
}

fn write_text_inner(
    backend: &MemoryClipboard,
    history: &Mutex<ClipboardHistory>,
    text: &str,
) -> Result<(), String> {
    validate_clipboard_text(text).map_err(|e| format!("invalid clipboard text: {e}"))?;
    backend
        .write_text(text)
        .map_err(|st| format!("write_text failed: {st:?}"))?;
    history
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push("write", text.to_owned());
    Ok(())
}

fn clear_inner(backend: &MemoryClipboard, history: &Mutex<ClipboardHistory>) -> Result<(), String> {
    backend
        .clear()
        .map_err(|st| format!("clear failed: {st:?}"))?;
    history
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push("clear", "(empty)".to_owned());
    Ok(())
}

fn build_snapshot(backend: &MemoryClipboard, history: &Mutex<ClipboardHistory>) -> PluginValue {
    let text = backend.text();
    let has_text = backend.has_text().unwrap_or(false);
    let has_html = backend.has_format(ClipboardFormat::Html).unwrap_or(false);
    let has_rtf = backend.has_format(ClipboardFormat::Rtf).unwrap_or(false);
    let has_png = backend
        .has_format(ClipboardFormat::ImagePng)
        .unwrap_or(false);
    let files_count = backend.files().map(|f| f.len()).unwrap_or(0);
    let log = history
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .clone();

    PluginValue::map([
        ("has_text", PluginValue::Bool(has_text)),
        (
            "text",
            text.as_deref()
                .map(PluginValue::str)
                .unwrap_or(PluginValue::Null),
        ),
        ("has_html", PluginValue::Bool(has_html)),
        ("has_rtf", PluginValue::Bool(has_rtf)),
        ("has_image_png", PluginValue::Bool(has_png)),
        ("file_count", PluginValue::Int(files_count as i64)),
        (
            "history",
            PluginValue::list(log.into_iter().map(|e| {
                PluginValue::map([
                    ("op", PluginValue::str(e.op)),
                    ("preview", PluginValue::str(e.preview)),
                ])
            })),
        ),
    ])
}

/// Builds the interactive NativeView DevTools plugin (`nv.clipboard`) backed by `backend`.
pub fn clipboard_devtools_plugin(backend: Arc<MemoryClipboard>) -> ViewDevToolsPlugin {
    let history = Arc::new(Mutex::new(ClipboardHistory::default()));
    let meta = DevToolsPluginMeta {
        id: CLIPBOARD_PLUGIN_ID.to_owned(),
        title: "Clipboard".to_owned(),
        category: "os".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "set_text".into(),
                description: "Write UTF-8 text into the simulated clipboard".into(),
                params: vec![PluginParamDesc {
                    name: "text".into(),
                    kind: "string".into(),
                    required: true,
                    description: "Plain text value".into(),
                }],
            },
            PluginActionDesc {
                name: "clear".into(),
                description: "Clear the simulated clipboard".into(),
                params: vec![],
            },
        ],
    };

    let b_ui = Arc::clone(&backend);
    let h_ui = Arc::clone(&history);
    let b_snap = Arc::clone(&backend);
    let h_snap = Arc::clone(&history);
    let b_act = Arc::clone(&backend);
    let h_act = Arc::clone(&history);

    ViewDevToolsPlugin::new(meta, move |ctx| {
        let rev = LocalSignal::new(0u64);
        let pal = move || ctx.palette();
        let bump = move || rev.set(rev.get().wrapping_add(1));

        let (b1, h1) = (Arc::clone(&b_ui), Arc::clone(&h_ui));
        let (b2, h2) = (Arc::clone(&b_ui), Arc::clone(&h_ui));
        let (b3, h3) = (Arc::clone(&b_ui), Arc::clone(&h_ui));
        let (b_body, h_body) = (Arc::clone(&b_ui), Arc::clone(&h_ui));

        let toolbar = dt_toolbar(
            pal,
            vec![
                dt_button("nv-clip-set-sample", "Set Sample", pal, move || {
                    let _ = write_text_inner(&b1, &h1, "Hello from NativeView DevTools");
                    bump();
                }),
                dt_button("nv-clip-read", "Read", pal, move || {
                    let val = b2.read_text().ok().flatten().unwrap_or_else(|| "(empty)".into());
                    h2.lock().unwrap_or_else(|e| e.into_inner()).push("read", val);
                    bump();
                }),
                dt_button("nv-clip-clear", "Clear", pal, move || {
                    let _ = clear_inner(&b3, &h3);
                    bump();
                }),
            ],
        )
        .into_any_view();

        let body = Match::new(
            move || (ctx.refresh_tick.get(), rev.get()),
            move |_: &(u64, u64)| {
                let p = pal();
                let current = b_body.text();
                let entries = h_body
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .entries
                    .clone();
                let rows: Vec<AnyView> = if entries.is_empty() {
                    vec![dt_empty("No clipboard operations recorded yet.", pal)]
                } else {
                    entries
                        .iter()
                        .rev()
                        .take(16)
                        .map(|e| dt_kv(e.op, e.preview.clone(), pal))
                        .collect()
                };

                Node::new()
                    .child(
                        dt_section(
                            "Current Clipboard",
                            pal,
                            vec![
                                dt_badge(
                                    if current.is_some() { "TEXT" } else { "EMPTY" },
                                    if current.is_some() { p.success } else { p.text_muted },
                                    if current.is_some() {
                                        p.success_bg
                                    } else {
                                        p.bg_elevated
                                    },
                                ),
                                dt_kv(
                                    "Value",
                                    current.unwrap_or_else(|| "(empty)".to_owned()),
                                    pal,
                                ),
                            ],
                        )
                        .into_any_view(),
                    )
                    .child(dt_section("Read/Write History", pal, rows).into_any_view())
                    .into_any_view()
            },
        )
        .into_any_view();

        dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
    })
    .with_snapshot(move |_| build_snapshot(&b_snap, &h_snap))
    .with_action_handler(move |action, args, _| {
        let arg_str = |k: &str| {
            args.iter()
                .find(|(name, _)| name == k)
                .and_then(|(_, v)| v.as_str())
        };
        match action {
            "set_text" => {
                let text = arg_str("text").ok_or("missing required argument `text`")?;
                write_text_inner(&b_act, &h_act, text)?;
                Ok(PluginValue::map([("text", PluginValue::str(text))]))
            }
            "clear" => {
                clear_inner(&b_act, &h_act)?;
                Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
            }
            other => Err(format!("unknown clipboard action `{other}`")),
        }
    })
}

/// Registers the `nv.clipboard` DevTools plugin globally on the current UI thread.
pub fn register_clipboard_devtools(backend: Arc<MemoryClipboard>) {
    register_global_devtools_plugin(CLIPBOARD_PLUGIN_ID, move || {
        Box::new(clipboard_devtools_plugin(Arc::clone(&backend)))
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
    fn clipboard_plugin_headless_and_nv02_roundtrip() {
        let backend = Arc::new(MemoryClipboard::new());
        let mut plugin = clipboard_devtools_plugin(Arc::clone(&backend));
        let store = NodeStore::new();
        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };

        plugin
            .invoke("set_text", &[("text".into(), PluginValue::str("copied-token"))], &pctx)
            .expect("set_text");
        assert_eq!(
            plugin.snapshot(&pctx).get("text").and_then(PluginValue::as_str),
            Some("copied-token")
        );
        plugin.invoke("clear", &[], &pctx).expect("clear");
        assert!(backend.text().is_none());

        let mut host = PluginTestHost::mount(&mut plugin, &pctx);
        host.press("nv-clip-set-sample", &mut plugin, &pctx);
        assert_eq!(backend.text().as_deref(), Some("Hello from NativeView DevTools"));
        assert!(host.has_text("Hello from NativeView DevTools"));
    }
}
