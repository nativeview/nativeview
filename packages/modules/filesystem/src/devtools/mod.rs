//! Opt-in runtime DevTools plugin (`devtools` feature) for `nativeview-filesystem`.
//!
//! Provides [`FilesystemDevToolsRecorder`] (bounded operation ring buffer + sandbox root registry)
//! and [`filesystem_devtools_plugin`] (`"nv.filesystem"`), rendering a live NativeView `NV02`
//! inspector tab plus headless `snapshot()` / `invoke()` (`list_dir`, `stat`, `clear_log`) for
//! `nv debug` CLI and `nv mcp`.

mod recorder;
mod ui;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use nativeview_engine::devtools::{
    register_global_devtools_plugin, DevToolsPluginMeta, PluginActionDesc, PluginParamDesc,
    PluginValue,
};
use nativeview_view::devtools::ViewDevToolsPlugin;

pub use recorder::{
    FilesystemDevToolsRecorder, FilesystemOpEntry, FilesystemOpKind, FilesystemRootEntry,
    FilesystemStats, DEFAULT_FS_LOG_CAPACITY,
};

/// Stable DevTools plugin identifier for the filesystem inspector.
pub const FILESYSTEM_DEVTOOLS_PLUGIN_ID: &str = "nv.filesystem";

/// Builds the runtime [`ViewDevToolsPlugin`] for `nativeview-filesystem` (`"nv.filesystem"`).
#[must_use]
pub fn filesystem_devtools_plugin(recorder: FilesystemDevToolsRecorder) -> ViewDevToolsPlugin {
    let ui_rec = recorder.clone();
    let snap_rec = recorder.clone();
    let act_rec = recorder;

    ViewDevToolsPlugin::new(plugin_meta(), move |ctx| ui::build_view(ctx, ui_rec.clone()))
        .with_snapshot(move |_ctx| build_snapshot(&snap_rec))
        .with_action_handler(move |action, args, _ctx| handle_action(&act_rec, action, args))
}

/// Registers the `"nv.filesystem"` DevTools plugin globally on the current UI thread.
pub fn register_filesystem_devtools_plugin(recorder: FilesystemDevToolsRecorder) {
    register_global_devtools_plugin(FILESYSTEM_DEVTOOLS_PLUGIN_ID, move || {
        Box::new(filesystem_devtools_plugin(recorder.clone()))
    });
}

fn plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: FILESYSTEM_DEVTOOLS_PLUGIN_ID.to_owned(),
        title: "Filesystem".to_owned(),
        category: "os".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "list_dir".to_owned(),
                description: "Lists sandbox roots or entries inside a sandboxed directory".to_owned(),
                params: vec![PluginParamDesc {
                    name: "path".to_owned(),
                    kind: "string".to_owned(),
                    required: false,
                    description: "Optional sandbox root name or contained directory path".to_owned(),
                }],
            },
            PluginActionDesc {
                name: "stat".to_owned(),
                description: "Reads file or directory metadata within configured sandbox roots"
                    .to_owned(),
                params: vec![PluginParamDesc {
                    name: "path".to_owned(),
                    kind: "string".to_owned(),
                    required: true,
                    description: "Sandbox root name/relative path or contained absolute path"
                        .to_owned(),
                }],
            },
            PluginActionDesc {
                name: "clear_log".to_owned(),
                description: "Clears recorded filesystem operations and resets counters".to_owned(),
                params: vec![],
            },
        ],
    }
}

fn build_snapshot(recorder: &FilesystemDevToolsRecorder) -> PluginValue {
    let roots = recorder.sandbox_roots();
    let stats = recorder.stats();
    let entries = recorder.entries();

    PluginValue::map([
        (
            "roots",
            PluginValue::list(roots.into_iter().map(|r| {
                PluginValue::map([
                    ("name", PluginValue::str(r.name)),
                    ("path", PluginValue::str(r.path)),
                ])
            })),
        ),
        (
            "stats",
            PluginValue::map([
                ("total_ops", PluginValue::Int(stats.total_ops as i64)),
                ("error_count", PluginValue::Int(stats.error_count as i64)),
                ("total_bytes", PluginValue::Int(stats.total_bytes as i64)),
                ("retained_ops", PluginValue::Int(stats.retained_ops as i64)),
                ("capacity", PluginValue::Int(stats.capacity as i64)),
            ]),
        ),
        (
            "entries",
            PluginValue::list(entries.into_iter().map(|e| {
                PluginValue::map([
                    ("seq", PluginValue::Int(e.seq as i64)),
                    ("kind", PluginValue::str(e.kind.as_str())),
                    ("path", PluginValue::str(e.path)),
                    ("bytes", PluginValue::Int(e.bytes as i64)),
                    ("duration_us", PluginValue::Int(e.duration_us as i64)),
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

fn find_arg<'a>(args: &'a [(String, PluginValue)], name: &str) -> Option<&'a PluginValue> {
    args.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn handle_action(
    recorder: &FilesystemDevToolsRecorder,
    action: &str,
    args: &[(String, PluginValue)],
) -> Result<PluginValue, String> {
    match action {
        "list_dir" => {
            let path = find_arg(args, "path")
                .and_then(PluginValue::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            action_list_dir(recorder, path)
        }
        "stat" => {
            let path = find_arg(args, "path")
                .and_then(PluginValue::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "missing required `path` string argument".to_owned())?;
            action_stat(recorder, path)
        }
        "clear_log" => {
            recorder.clear();
            Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
        }
        other => Err(format!("unknown filesystem devtools action `{other}`")),
    }
}

fn resolve_candidate_path(roots: &[FilesystemRootEntry], raw: &str) -> PathBuf {
    for root in roots {
        if raw == root.name {
            return PathBuf::from(&root.path);
        }
        if let Some(rest) = raw
            .strip_prefix(&root.name)
            .and_then(|s| s.strip_prefix('/'))
        {
            return PathBuf::from(&root.path).join(rest);
        }
    }
    PathBuf::from(raw)
}

#[cfg(not(target_arch = "wasm32"))]
fn ensure_inside_sandbox(
    roots: &[FilesystemRootEntry],
    candidate: &Path,
) -> Result<PathBuf, String> {
    if roots.is_empty() {
        return Err("no sandbox roots configured".to_owned());
    }
    let canonical_roots: Vec<PathBuf> = roots
        .iter()
        .filter_map(|r| std::fs::canonicalize(&r.path).ok())
        .collect();
    if canonical_roots.is_empty() {
        return Err("no accessible sandbox roots on disk".to_owned());
    }

    if let Ok(canonical) = std::fs::canonicalize(candidate) {
        if canonical_roots.iter().any(|r| canonical.starts_with(r)) {
            return Ok(canonical);
        }
        return Err(format!(
            "path `{}` escapes configured sandbox roots",
            candidate.display()
        ));
    }

    // Target does not exist yet: verify its nearest existing ancestor still lies inside a root
    // so traversal attempts are rejected before reporting NotFound.
    let mut probe = candidate;
    while let Some(parent) = probe.parent() {
        if let Ok(canon_parent) = std::fs::canonicalize(parent) {
            if canonical_roots.iter().any(|r| canon_parent.starts_with(r)) {
                return Ok(candidate.to_path_buf());
            }
            return Err(format!(
                "path `{}` escapes configured sandbox roots",
                candidate.display()
            ));
        }
        probe = parent;
    }

    Err(format!(
        "path `{}` escapes configured sandbox roots",
        candidate.display()
    ))
}

#[cfg(not(target_arch = "wasm32"))]
fn action_list_dir(
    recorder: &FilesystemDevToolsRecorder,
    path: Option<&str>,
) -> Result<PluginValue, String> {
    let started = std::time::Instant::now();
    let roots = recorder.sandbox_roots();
    let Some(raw) = path else {
        let items: Vec<PluginValue> = roots
            .iter()
            .map(|r| {
                let meta = std::fs::metadata(&r.path).ok();
                PluginValue::map([
                    ("name", PluginValue::str(r.name.clone())),
                    ("path", PluginValue::str(r.path.clone())),
                    ("exists", PluginValue::Bool(meta.is_some())),
                    (
                        "is_dir",
                        PluginValue::Bool(meta.as_ref().is_some_and(|m| m.is_dir())),
                    ),
                ])
            })
            .collect();
        let dur = started.elapsed().as_micros() as u64;
        recorder.record_list("<roots>", items.len() as u64, dur);
        return Ok(PluginValue::map([
            ("path", PluginValue::Null),
            ("count", PluginValue::Int(items.len() as i64)),
            ("entries", PluginValue::List(items)),
        ]));
    };

    let candidate = resolve_candidate_path(&roots, raw);
    let resolved = match ensure_inside_sandbox(&roots, &candidate) {
        Ok(p) => p,
        Err(err) => {
            let dur = started.elapsed().as_micros() as u64;
            recorder.record_error(FilesystemOpKind::List, raw, dur, &err);
            return Err(err);
        }
    };

    let read_dir = match std::fs::read_dir(&resolved) {
        Ok(rd) => rd,
        Err(err) => {
            let msg = format!("list_dir failed for `{}`: {err}", resolved.display());
            let dur = started.elapsed().as_micros() as u64;
            recorder.record_error(
                FilesystemOpKind::List,
                resolved.display().to_string(),
                dur,
                &msg,
            );
            return Err(msg);
        }
    };

    let mut rows: Vec<(String, PathBuf, bool, bool, u64)> = Vec::new();
    for entry_res in read_dir {
        let entry = match entry_res {
            Ok(e) => e,
            Err(err) => {
                let msg = format!("read_dir entry error: {err}");
                let dur = started.elapsed().as_micros() as u64;
                recorder.record_error(
                    FilesystemOpKind::List,
                    resolved.display().to_string(),
                    dur,
                    &msg,
                );
                return Err(msg);
            }
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let entry_path = entry.path();
        let meta = entry.metadata().ok();
        let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
        let is_file = meta.as_ref().is_some_and(|m| m.is_file());
        let size = meta.as_ref().map_or(0, |m| m.len());
        rows.push((name, entry_path, is_dir, is_file, size));
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));

    let count = rows.len() as u64;
    let entries: Vec<PluginValue> = rows
        .into_iter()
        .map(|(name, entry_path, is_dir, is_file, size)| {
            PluginValue::map([
                ("name", PluginValue::str(name)),
                ("path", PluginValue::str(entry_path.display().to_string())),
                ("is_dir", PluginValue::Bool(is_dir)),
                ("is_file", PluginValue::Bool(is_file)),
                ("size", PluginValue::Int(size as i64)),
            ])
        })
        .collect();
    let dur = started.elapsed().as_micros() as u64;
    let display = resolved.display().to_string();
    recorder.record_list(&display, count, dur);

    Ok(PluginValue::map([
        ("path", PluginValue::str(display)),
        ("count", PluginValue::Int(count as i64)),
        ("entries", PluginValue::List(entries)),
    ]))
}

#[cfg(target_arch = "wasm32")]
fn action_list_dir(
    recorder: &FilesystemDevToolsRecorder,
    path: Option<&str>,
) -> Result<PluginValue, String> {
    let target = path.unwrap_or("<roots>");
    let msg = "filesystem directory listing is unsupported on wasm32".to_owned();
    recorder.record_error(FilesystemOpKind::List, target, 0, &msg);
    Err(msg)
}

#[cfg(not(target_arch = "wasm32"))]
fn action_stat(recorder: &FilesystemDevToolsRecorder, raw: &str) -> Result<PluginValue, String> {
    let started = std::time::Instant::now();
    let roots = recorder.sandbox_roots();
    let candidate = resolve_candidate_path(&roots, raw);
    let resolved = match ensure_inside_sandbox(&roots, &candidate) {
        Ok(p) => p,
        Err(err) => {
            let dur = started.elapsed().as_micros() as u64;
            recorder.record_error(FilesystemOpKind::Stat, raw, dur, &err);
            return Err(err);
        }
    };

    let sym = std::fs::symlink_metadata(&resolved);
    let is_symlink = sym.as_ref().is_ok_and(|m| m.file_type().is_symlink());
    let meta = match std::fs::metadata(&resolved) {
        Ok(m) => m,
        Err(err) => {
            let msg = format!("stat failed for `{}`: {err}", resolved.display());
            let dur = started.elapsed().as_micros() as u64;
            recorder.record_error(
                FilesystemOpKind::Stat,
                resolved.display().to_string(),
                dur,
                &msg,
            );
            return Err(msg);
        }
    };

    let size = meta.len();
    let dur = started.elapsed().as_micros() as u64;
    let display = resolved.display().to_string();
    recorder.record_stat(&display, size, dur);

    Ok(PluginValue::map([
        ("path", PluginValue::str(display)),
        ("exists", PluginValue::Bool(true)),
        ("is_dir", PluginValue::Bool(meta.is_dir())),
        ("is_file", PluginValue::Bool(meta.is_file())),
        ("is_symlink", PluginValue::Bool(is_symlink)),
        ("size", PluginValue::Int(size as i64)),
        ("readonly", PluginValue::Bool(meta.permissions().readonly())),
    ]))
}

#[cfg(target_arch = "wasm32")]
fn action_stat(recorder: &FilesystemDevToolsRecorder, raw: &str) -> Result<PluginValue, String> {
    let msg = "filesystem stat is unsupported on wasm32".to_owned();
    recorder.record_error(FilesystemOpKind::Stat, raw, 0, &msg);
    Err(msg)
}
