//! Opt-in runtime DevTools plugin (`devtools` feature) for `nativeview-assets`.
//!
//! Provides [`AssetsDevToolsRecorder`], optional [`InstrumentedAssetSource`] /
//! [`InstrumentedFontSource`] wrappers, and [`assets_devtools_plugin`] (`"nv.assets"`), rendering
//! a live NativeView `NV02` inspector tab plus headless `snapshot()` / `invoke()` (`list_assets`,
//! `clear_log`).

mod recorder;
mod ui;

#[cfg(test)]
mod tests;

use nativeview_engine::devtools::{
    register_global_devtools_plugin, DevToolsPluginMeta, PluginActionDesc, PluginValue,
};
use nativeview_view::devtools::ViewDevToolsPlugin;

pub use recorder::{
    AssetKind, AssetLoadEvent, AssetLoadSample, AssetRecord, AssetsDevToolsRecorder,
    AssetsDevToolsStats, InstrumentedAssetSource, InstrumentedFontSource,
    DEFAULT_ASSETS_LOG_CAPACITY,
};

/// Stable DevTools plugin identifier for bundled/loaded assets inspection.
pub const ASSETS_DEVTOOLS_PLUGIN_ID: &str = "nv.assets";

/// Builds the runtime [`ViewDevToolsPlugin`] for `nativeview-assets` (`"nv.assets"`).
#[must_use]
pub fn assets_devtools_plugin(recorder: AssetsDevToolsRecorder) -> ViewDevToolsPlugin {
    let ui_rec = recorder.clone();
    let snap_rec = recorder.clone();
    let act_rec = recorder;

    ViewDevToolsPlugin::new(plugin_meta(), move |ctx| ui::build_view(ctx, ui_rec.clone()))
        .with_snapshot(move |_ctx| build_snapshot(&snap_rec))
        .with_action_handler(move |action, _args, _ctx| handle_action(&act_rec, action))
}

/// Registers the `"nv.assets"` DevTools plugin globally on the current UI thread.
pub fn register_assets_devtools_plugin(recorder: AssetsDevToolsRecorder) {
    register_global_devtools_plugin(ASSETS_DEVTOOLS_PLUGIN_ID, move || {
        Box::new(assets_devtools_plugin(recorder.clone()))
    });
}

fn plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: ASSETS_DEVTOOLS_PLUGIN_ID.to_owned(),
        title: "Assets".to_owned(),
        category: "rendering".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "list_assets".to_owned(),
                description: "Lists registered and loaded assets with sizes and cache stats"
                    .to_owned(),
                params: vec![],
            },
            PluginActionDesc {
                name: "clear_log".to_owned(),
                description: "Clears recorded asset load events and error markers".to_owned(),
                params: vec![],
            },
        ],
    }
}

fn asset_record_value(a: &AssetRecord) -> PluginValue {
    PluginValue::map([
        ("id", PluginValue::str(a.id.clone())),
        ("kind", PluginValue::str(a.kind.as_str())),
        ("byte_size", PluginValue::Int(a.byte_size as i64)),
        (
            "media_type",
            match &a.media_type {
                Some(mt) => PluginValue::str(mt.clone()),
                None => PluginValue::Null,
            },
        ),
        ("source_name", PluginValue::str(a.source_name.clone())),
        ("cache_hits", PluginValue::Int(a.cache_hits as i64)),
        ("cache_misses", PluginValue::Int(a.cache_misses as i64)),
        ("load_count", PluginValue::Int(a.load_count as i64)),
        ("last_duration_us", PluginValue::Int(a.last_duration_us.0 as i64)),
        (
            "last_error",
            match &a.last_error {
                Some(err) => PluginValue::str(err.clone()),
                None => PluginValue::Null,
            },
        ),
    ])
}

fn stats_value(stats: AssetsDevToolsStats) -> PluginValue {
    PluginValue::map([
        ("registered_count", PluginValue::Int(stats.registered_count as i64)),
        ("total_bytes", PluginValue::Int(stats.total_bytes as i64)),
        ("total_loads", PluginValue::Int(stats.total_loads as i64)),
        ("cache_hits", PluginValue::Int(stats.cache_hits as i64)),
        ("cache_misses", PluginValue::Int(stats.cache_misses as i64)),
        ("error_count", PluginValue::Int(stats.error_count as i64)),
        ("hit_rate_pct", PluginValue::Float(stats.hit_rate_pct)),
    ])
}

fn build_snapshot(recorder: &AssetsDevToolsRecorder) -> PluginValue {
    let stats = recorder.stats();
    let assets = recorder.assets();
    let log = recorder.log();

    PluginValue::map([
        (
            "bundle_root",
            match recorder.bundle_root() {
                Some(p) => PluginValue::str(p.display().to_string()),
                None => PluginValue::Null,
            },
        ),
        (
            "max_bytes",
            match recorder.max_bytes() {
                Some(m) => PluginValue::Int(m as i64),
                None => PluginValue::Null,
            },
        ),
        ("stats", stats_value(stats)),
        (
            "assets",
            PluginValue::list(assets.iter().map(asset_record_value)),
        ),
        (
            "log",
            PluginValue::list(log.into_iter().map(|e| {
                PluginValue::map([
                    ("seq", PluginValue::Int(e.seq as i64)),
                    ("id", PluginValue::str(e.id)),
                    ("kind", PluginValue::str(e.kind.as_str())),
                    ("byte_size", PluginValue::Int(e.byte_size as i64)),
                    ("cache_hit", PluginValue::Bool(e.cache_hit)),
                    ("duration_us", PluginValue::Int(e.duration_us.0 as i64)),
                    (
                        "error",
                        match e.error {
                            Some(err) => PluginValue::str(err),
                            None => PluginValue::Null,
                        },
                    ),
                ])
            })),
        ),
    ])
}

fn handle_action(recorder: &AssetsDevToolsRecorder, action: &str) -> Result<PluginValue, String> {
    match action {
        "list_assets" => {
            let assets = recorder.assets();
            let stats = recorder.stats();
            let count = assets.len() as i64;
            Ok(PluginValue::map([
                ("count", PluginValue::Int(count)),
                ("stats", stats_value(stats)),
                (
                    "assets",
                    PluginValue::list(assets.iter().map(asset_record_value)),
                ),
            ]))
        }
        "clear_log" => {
            recorder.clear_log();
            Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
        }
        other => Err(format!("unknown assets devtools action `{other}`")),
    }
}
