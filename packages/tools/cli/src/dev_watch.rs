//! Source-watch helper utilities and RSX change classification for `nve dev`.

use std::path::{Path, PathBuf};

use crossbeam_channel::Receiver;
use nve_engine::HotPatchMsg;

use crate::cargo_diag;
use crate::cargo_env::{self, CargoMetadata};
use crate::rsx_diff;

pub(crate) fn dylib_path_for_package_in(target_dir: &Path, package: &str) -> PathBuf {
    cargo_env::dylib_path_in(target_dir, package, false)
}

pub(crate) fn default_watch_dir_for_package_in(
    meta: Option<&CargoMetadata>,
    package: &str,
) -> PathBuf {
    if let Some(m) = meta
        && let Some(src) = cargo_env::package_src_dir_in(m, package)
    {
        return src;
    }
    match package {
        "nve-studio-workspace" => PathBuf::from("examples/studio-workspace/src"),
        "nve-example-kitchen-sink" => PathBuf::from("examples/kitchen-sink/src"),
        other => {
            let stripped = other
                .strip_prefix("nve-example-")
                .or_else(|| other.strip_prefix("nve-"))
                .unwrap_or(other);
            let backend_stripped = stripped.strip_prefix("backend-").unwrap_or(stripped);
            for candidate in [
                format!("examples/{stripped}/src"),
                format!("packages/core/{stripped}/src"),
                format!("packages/backends/{backend_stripped}/src"),
                format!("packages/framework/{stripped}/src"),
                format!("packages/tools/{stripped}/src"),
                format!("packages/modules/{stripped}/src"),
            ] {
                let path = PathBuf::from(candidate);
                if path.exists() {
                    return path;
                }
            }
            PathBuf::from("examples")
        }
    }
}

pub(crate) fn resolve_watch_roots(
    explicit: &[PathBuf],
    meta: Option<&CargoMetadata>,
    repo_root: &Path,
    package: &str,
) -> Vec<PathBuf> {
    if !explicit.is_empty() {
        return explicit.to_vec();
    }
    let dep_roots = cargo_diag::workspace_dep_watch_roots(repo_root, package);
    if !dep_roots.is_empty() {
        return dep_roots;
    }
    vec![default_watch_dir_for_package_in(meta, package)]
}

pub(crate) fn ws_url_for_port(port: u16) -> String {
    format!("ws://127.0.0.1:{port}")
}

pub(crate) fn ws_bind_addr(host: &str, port: u16) -> String {
    format!("{host}:{port}")
}

/// `nve dev` serves `hosts/web-shell`. A bare `/` or `/index.html` (no `ws`, `dev`, `pair` or
/// `bundle` parameter) redirects to itself plus `ws=ws://<request host>:<ws_port>`, which makes
/// `index.html` load the dev bundle connected to this daemon: the dev loop needs no URL flags,
/// and production bundles stay free of hot-reload code.
pub(crate) fn web_dev_redirect(target: &str, host: Option<&str>, ws_port: u16) -> Option<String> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/" && path != "/index.html" {
        return None;
    }
    let selects_mode = query.split('&').any(|kv| {
        let key = kv.split_once('=').map_or(kv, |(k, _)| k);
        matches!(key, "ws" | "dev" | "pair" | "bundle")
    });
    if selects_mode {
        return None;
    }
    let hostname = host
        .map(host_without_port)
        .filter(|h| !h.is_empty())
        .unwrap_or("127.0.0.1");
    let sep = if query.is_empty() { "" } else { "&" };
    Some(format!("{path}?{query}{sep}ws=ws://{hostname}:{ws_port}"))
}

fn host_without_port(host: &str) -> &str {
    if host.starts_with('[') {
        return host.find(']').map_or(host, |end| &host[..=end]);
    }
    host.rsplit_once(':').map_or(host, |(h, _)| h)
}

pub(crate) fn should_trigger_rebuild(kind: &notify::EventKind) -> bool {
    matches!(kind, notify::EventKind::Any) || kind.is_modify() || kind.is_create()
}

pub(crate) fn is_relevant_source_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    !(name.starts_with('.')
        || name.ends_with('~')
        || name.ends_with(".swp")
        || name.ends_with(".tmp"))
}

pub(crate) fn make_dylib_reload_msg(
    generation: u64,
    dylib_path: &Path,
    build_ms: u64,
) -> HotPatchMsg {
    HotPatchMsg::DylibReload {
        generation,
        dylib_path: dylib_path.to_string_lossy().into_owned(),
        build_ms,
    }
}

pub(crate) fn collect_relevant_paths(event: &notify::Event, out: &mut Vec<PathBuf>) {
    if !should_trigger_rebuild(&event.kind) {
        return;
    }
    for p in &event.paths {
        if is_relevant_source_path(p) && !out.contains(p) {
            out.push(p.clone());
        }
    }
}

pub(crate) fn drain_notify_events(rx: &Receiver<notify::Result<notify::Event>>, out: &mut Vec<PathBuf>) {
    while let Ok(Ok(extra)) = rx.try_recv() {
        collect_relevant_paths(&extra, out);
    }
}

pub(crate) fn classify_watch_changes(
    has_built_once: bool,
    changed_paths: &[PathBuf],
    rsx_cache: &mut rsx_diff::RsxWatchCache,
    next_generation: u64,
) -> (Vec<(PathBuf, Vec<HotPatchMsg>)>, Option<String>) {
    if !has_built_once {
        return (Vec::new(), Some("awaiting first successful build".into()));
    }
    if changed_paths.is_empty() {
        return (Vec::new(), Some("unspecified path event".into()));
    }
    let mut tier1_patches = Vec::new();
    let mut typed_changes = Vec::new();
    for path in changed_paths {
        match std::fs::read_to_string(path) {
            Ok(new_src) => match rsx_cache.diff_file(path, &new_src, next_generation) {
                rsx_diff::DiffOutcome::NoOp => {}
                rsx_diff::DiffOutcome::Tier1Patch { patch, messages } => {
                    let file = path.display();
                    typed_changes.extend(patch.attr_changes.iter().map(|c| format!("{file}: {c}")));
                    typed_changes.extend(patch.text_changes.iter().map(|c| format!("{file}: {c}")));
                    tier1_patches.push((path.clone(), messages));
                }
                rsx_diff::DiffOutcome::RequireTier2Rebuild { reason } => {
                    return (Vec::new(), Some(reason));
                }
            },
            Err(err) => {
                return (
                    Vec::new(),
                    Some(format!("could not read {}: {err}", path.display())),
                );
            }
        }
    }
    for change in typed_changes {
        println!("[tier-1] {change}");
    }
    (tier1_patches, None)
}
