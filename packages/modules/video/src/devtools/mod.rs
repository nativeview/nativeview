//! Opt-in runtime DevTools plugin (`devtools` feature) for `nativeview-video`.
//!
//! Inspects live [`VideoPlayer`] table nodes directly from [`PluginInspectContext::store`], merges
//! optional control-plane playback telemetry from [`VideoDevToolsRecorder`], attaches a per-node
//! `Elements` inspector section (`has_node_inspector: true`), and exposes headless `snapshot()` /
//! `invoke()` (`list_players`, `clear_log`).

mod recorder;
mod ui;

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use nativeview_abi::NodeId;
use nativeview_engine::devtools::{
    register_global_devtools_plugin, DevToolsPlugin, DevToolsPluginMeta, PluginActionDesc,
    PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_store::NodeStore;
use nativeview_view::devtools::ViewDevToolsPlugin;

use crate::{VideoPlaybackState, VideoPlayer};

use recorder::{playback_state_str, sampling_str};
pub use recorder::{
    VideoDevToolsRecorder, VideoLogEntry, VideoPlayerInspectEntry,
    VideoSessionTelemetry, DEFAULT_VIDEO_LOG_CAPACITY,
};

/// Stable DevTools plugin identifier for video playback inspection.
pub const VIDEO_DEVTOOLS_PLUGIN_ID: &str = "nv.video";

#[derive(Debug, Default)]
pub(super) struct LiveVideoCache {
    pub(super) revision: u64,
    pub(super) players: Vec<VideoPlayerInspectEntry>,
    pub(super) inspected_node: Option<VideoPlayerInspectEntry>,
}

/// Runtime [`DevToolsPlugin`] for `nativeview-video` (`"nv.video"`).
///
/// Wraps [`ViewDevToolsPlugin`] so every UI poll, event dispatch, and per-node inspector section
/// reads live [`VideoPlayer`] rows straight from [`PluginInspectContext::store`].
pub struct VideoDevToolsPlugin {
    inner: ViewDevToolsPlugin,
    cache: Arc<Mutex<LiveVideoCache>>,
    recorder: Option<VideoDevToolsRecorder>,
}

/// Builds the runtime [`VideoDevToolsPlugin`] (`"nv.video"`), optionally enriched with
/// control-plane telemetry from `recorder`.
#[must_use]
pub fn video_devtools_plugin(recorder: Option<VideoDevToolsRecorder>) -> VideoDevToolsPlugin {
    let cache = Arc::new(Mutex::new(LiveVideoCache::default()));

    let ui_cache = Arc::clone(&cache);
    let ui_rec = recorder.clone();
    let node_cache = Arc::clone(&cache);

    let inner = ViewDevToolsPlugin::new(plugin_meta(), move |ctx| {
        ui::build_tab_view(ctx, Arc::clone(&ui_cache), ui_rec.clone())
    })
    .with_node_section(move |node_id, ctx| {
        ui::build_node_section(node_id, ctx, Arc::clone(&node_cache))
    });

    VideoDevToolsPlugin {
        inner,
        cache,
        recorder,
    }
}

/// Registers the `"nv.video"` DevTools plugin globally on the current UI thread.
pub fn register_video_devtools_plugin(recorder: Option<VideoDevToolsRecorder>) {
    register_global_devtools_plugin(VIDEO_DEVTOOLS_PLUGIN_ID, move || {
        Box::new(video_devtools_plugin(recorder.clone()))
    });
}

impl VideoDevToolsPlugin {
    fn sync_from_store(&self, store: &NodeStore) {
        let players = collect_video_players(store, self.recorder.as_ref());
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if guard.players != players {
            guard.players = players;
            guard.revision = guard.revision.wrapping_add(1);
        }
    }
}

impl DevToolsPlugin for VideoDevToolsPlugin {
    fn meta(&self) -> DevToolsPluginMeta {
        self.inner.meta()
    }

    fn snapshot(&mut self, ctx: &PluginInspectContext<'_>) -> PluginValue {
        self.sync_from_store(ctx.store);
        build_snapshot(ctx.store, self.recorder.as_ref())
    }

    fn invoke(
        &mut self,
        action: &str,
        _args: &[(String, PluginValue)],
        ctx: &PluginInspectContext<'_>,
    ) -> Result<PluginValue, String> {
        match action {
            "list_players" => {
                self.sync_from_store(ctx.store);
                let players = collect_video_players(ctx.store, self.recorder.as_ref());
                let count = players.len() as i64;
                Ok(PluginValue::map([
                    ("count", PluginValue::Int(count)),
                    (
                        "players",
                        PluginValue::list(players.iter().map(player_entry_value)),
                    ),
                ]))
            }
            "clear_log" => {
                let has_recorder = self.recorder.is_some();
                if let Some(ref rec) = self.recorder {
                    rec.clear_log();
                }
                Ok(PluginValue::map([
                    ("cleared", PluginValue::Bool(true)),
                    ("has_recorder", PluginValue::Bool(has_recorder)),
                ]))
            }
            other => Err(format!("unknown video devtools action `{other}`")),
        }
    }

    fn mount_ui(&mut self, ctx: &PluginInspectContext<'_>) -> Option<PluginSurfaceFrame> {
        self.sync_from_store(ctx.store);
        self.inner.mount_ui(ctx)
    }

    fn poll_ui(&mut self, ctx: &PluginInspectContext<'_>) -> Option<PluginSurfaceFrame> {
        self.sync_from_store(ctx.store);
        self.inner.poll_ui(ctx)
    }

    fn dispatch_ui_event(
        &mut self,
        event: &PluginUiEvent,
        ctx: &PluginInspectContext<'_>,
    ) -> Option<PluginSurfaceFrame> {
        self.sync_from_store(ctx.store);
        self.inner.dispatch_ui_event(event, ctx)
    }

    fn render_node_section(
        &mut self,
        node_id: NodeId,
        ctx: &PluginInspectContext<'_>,
    ) -> Option<PluginSurfaceFrame> {
        let entry = inspect_video_node(ctx.store, node_id, self.recorder.as_ref())?;
        {
            let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            guard.inspected_node = Some(entry);
        }
        self.inner.render_node_section(node_id, ctx)
    }
}

fn plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: VIDEO_DEVTOOLS_PLUGIN_ID.to_owned(),
        title: "Video".to_owned(),
        category: "rendering".to_owned(),
        has_ui: true,
        has_node_inspector: true,
        actions: vec![
            PluginActionDesc {
                name: "list_players".to_owned(),
                description: "Lists all live VideoPlayer nodes in the scene store with telemetry"
                    .to_owned(),
                params: vec![],
            },
            PluginActionDesc {
                name: "clear_log".to_owned(),
                description: "Clears recorded video playback events".to_owned(),
                params: vec![],
            },
        ],
    }
}

fn inspect_video_node(
    store: &NodeStore,
    node_id: NodeId,
    recorder: Option<&VideoDevToolsRecorder>,
) -> Option<VideoPlayerInspectEntry> {
    let row = store.try_row::<VideoPlayer>(node_id)?;
    let session_id = row.session_id();
    let telemetry = recorder.and_then(|r| (!session_id.is_none()).then(|| r.session(session_id.0)).flatten());
    let source_uri = match telemetry.as_ref().filter(|t| !t.source_uri.is_empty()) {
        Some(t) => t.source_uri.clone(),
        None => row.initial_src().to_owned(),
    };
    Some(VideoPlayerInspectEntry {
        node_id,
        session_id,
        source_uri,
        poster_uri: row.poster_uri().to_owned(),
        fit: row.fit(),
        controls: row.controls(),
        sampling: row.sampling(),
        playback: telemetry.as_ref().map(|t| t.snapshot),
        last_error: telemetry.and_then(|t| t.last_error),
    })
}

fn collect_video_players(
    store: &NodeStore,
    recorder: Option<&VideoDevToolsRecorder>,
) -> Vec<VideoPlayerInspectEntry> {
    let mut out: Vec<VideoPlayerInspectEntry> = store
        .live_nodes()
        .filter_map(|nid| inspect_video_node(store, nid, recorder))
        .collect();
    out.sort_by_key(|p| p.node_id.raw());
    out
}

fn player_entry_value(p: &VideoPlayerInspectEntry) -> PluginValue {
    let (
        state_str,
        playing,
        paused,
        muted,
        looping,
        rate,
        volume,
        pos_ms,
        dur_ms,
        buf_ms,
        width,
        height,
    ) = match p.playback {
        Some(snap) => (
            playback_state_str(snap.state),
            snap.state == VideoPlaybackState::Playing,
            snap.state == VideoPlaybackState::Paused,
            snap.muted,
            snap.looping,
            f64::from(snap.playback_rate),
            f64::from(snap.volume),
            snap.position_ms as i64,
            snap.duration_ms as i64,
            snap.buffered_ms as i64,
            i64::from(snap.video_width),
            i64::from(snap.video_height),
        ),
        None => ("unbound", false, false, false, false, 1.0, 1.0, 0, 0, 0, 0, 0),
    };

    PluginValue::map([
        ("node_id", PluginValue::Int(i64::from(p.node_id.raw()))),
        ("session_id", PluginValue::Int(i64::from(p.session_id.0))),
        ("source_uri", PluginValue::str(p.source_uri.clone())),
        ("poster_uri", PluginValue::str(p.poster_uri.clone())),
        ("fit", PluginValue::str(p.fit.as_str())),
        ("controls", PluginValue::Bool(p.controls)),
        ("sampling", PluginValue::str(sampling_str(p.sampling))),
        ("state", PluginValue::str(state_str)),
        ("playing", PluginValue::Bool(playing)),
        ("paused", PluginValue::Bool(paused)),
        ("muted", PluginValue::Bool(muted)),
        ("looping", PluginValue::Bool(looping)),
        ("playback_rate", PluginValue::Float(rate)),
        ("volume", PluginValue::Float(volume)),
        ("position_ms", PluginValue::Int(pos_ms)),
        ("duration_ms", PluginValue::Int(dur_ms)),
        ("buffered_ms", PluginValue::Int(buf_ms)),
        ("video_width", PluginValue::Int(width)),
        ("video_height", PluginValue::Int(height)),
        (
            "last_error",
            match &p.last_error {
                Some(e) => PluginValue::str(e.clone()),
                None => PluginValue::Null,
            },
        ),
    ])
}

fn build_snapshot(store: &NodeStore, recorder: Option<&VideoDevToolsRecorder>) -> PluginValue {
    let players = collect_video_players(store, recorder);
    let attached_sessions: HashSet<u32> = players.iter().map(|p| p.session_id.0).collect();
    let playing_count = players
        .iter()
        .filter(|p| p.playback.is_some_and(|s| s.state == VideoPlaybackState::Playing))
        .count();
    let paused_count = players
        .iter()
        .filter(|p| p.playback.is_some_and(|s| s.state == VideoPlaybackState::Paused))
        .count();
    let failed_count = players
        .iter()
        .filter(|p| p.playback.is_some_and(|s| s.state == VideoPlaybackState::Failed))
        .count();

    let orphan_sessions: Vec<PluginValue> = recorder
        .map(|r| {
            r.sessions()
                .into_iter()
                .filter(|s| !attached_sessions.contains(&s.session_id.0))
                .map(|s| {
                    PluginValue::map([
                        ("session_id", PluginValue::Int(i64::from(s.session_id.0))),
                        ("source_uri", PluginValue::str(s.source_uri)),
                        ("state", PluginValue::str(playback_state_str(s.snapshot.state))),
                        ("position_ms", PluginValue::Int(s.snapshot.position_ms as i64)),
                        ("duration_ms", PluginValue::Int(s.snapshot.duration_ms as i64)),
                    ])
                })
                .collect()
        })
        .unwrap_or_default();

    let log_entries: Vec<PluginValue> = recorder
        .map(|r| {
            r.log()
                .into_iter()
                .map(|e| {
                    PluginValue::map([
                        ("seq", PluginValue::Int(e.seq as i64)),
                        ("session_id", PluginValue::Int(i64::from(e.session_id.0))),
                        ("kind", PluginValue::str(e.kind.as_str())),
                        ("detail", PluginValue::str(e.detail)),
                    ])
                })
                .collect()
        })
        .unwrap_or_default();

    PluginValue::map([
        (
            "counts",
            PluginValue::map([
                ("players", PluginValue::Int(players.len() as i64)),
                ("playing", PluginValue::Int(playing_count as i64)),
                ("paused", PluginValue::Int(paused_count as i64)),
                ("failed", PluginValue::Int(failed_count as i64)),
                ("orphan_sessions", PluginValue::Int(orphan_sessions.len() as i64)),
                ("log_entries", PluginValue::Int(log_entries.len() as i64)),
            ]),
        ),
        (
            "players",
            PluginValue::list(players.iter().map(player_entry_value)),
        ),
        ("orphan_sessions", PluginValue::List(orphan_sessions)),
        ("log", PluginValue::List(log_entries)),
    ])
}
