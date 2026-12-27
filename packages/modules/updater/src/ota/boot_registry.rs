//! Process-global [`BootToken`] binding registry shared by OTA boot resolution,
//! prepared OTA boot transactions, and hot-swap health confirmation.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::ota::state::BootToken;

/// Process-global boot binding recorded when a slot is resolved for launch or hot-swap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessBootBinding {
    /// Canonical updater root directory (`.../nv_updater`).
    pub root: PathBuf,
    /// Application identifier recorded for this boot scope.
    pub app_id: String,
    /// Release channel recorded for this boot scope.
    pub channel: String,
    /// Native host semantic version recorded for this boot scope.
    pub native_version: String,
    /// Native host build fingerprint recorded for this boot scope.
    pub native_fingerprint: String,
    /// Authenticated SHA-256 hex digest of the booted slot's `app.wasm`, if an OTA slot booted.
    pub wasm_sha256: Option<String>,
    /// Authenticated SHA-256 hex digest of the booted slot's `assets.nvmanifest`, if present.
    pub assets_manifest_sha256: Option<String>,
    /// Exact generation-bound [`BootToken`] minted for this process boot.
    pub token: BootToken,
}

#[derive(Default)]
struct ActiveBootRegistry {
    by_root: HashMap<PathBuf, ProcessBootBinding>,
    latest: Option<ProcessBootBinding>,
}

fn active_boot_registry() -> &'static Mutex<ActiveBootRegistry> {
    static REG: OnceLock<Mutex<ActiveBootRegistry>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(ActiveBootRegistry::default()))
}

fn normalize_root_key(root: &Path) -> PathBuf {
    std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
}

/// Records the active process-global [`ProcessBootBinding`] for `binding.root`.
pub fn bind_process_boot_token(binding: ProcessBootBinding) {
    let key = normalize_root_key(&binding.root);
    let mut reg = active_boot_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    reg.latest = Some(binding.clone());
    reg.by_root.insert(key, binding);
}

/// Returns the most recently bound process-global [`BootToken`], if any.
#[must_use]
pub fn active_process_boot_token() -> Option<BootToken> {
    active_boot_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .latest
        .as_ref()
        .map(|b| b.token.clone())
}

/// Returns the most recently bound [`ProcessBootBinding`], if any.
#[must_use]
pub fn latest_process_boot_binding() -> Option<ProcessBootBinding> {
    active_boot_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .latest
        .clone()
}

/// Returns the process-global [`BootToken`] bound for `root`, if this process resolved `root`.
#[must_use]
pub fn active_process_boot_token_for_root(root: &Path) -> Option<BootToken> {
    let key = normalize_root_key(root);
    active_boot_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .by_root
        .get(&key)
        .map(|b| b.token.clone())
}

/// Clears process-global boot token entries matching `(root, token)` (used when aborting a
/// prepared or committed OTA boot transaction).
pub fn clear_process_boot_token_if_matching(root: &Path, token: &BootToken) {
    let key = normalize_root_key(root);
    let mut reg = active_boot_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if reg.by_root.get(&key).is_some_and(|b| &b.token == token) {
        reg.by_root.remove(&key);
    }
    if reg.latest.as_ref().is_some_and(|b| &b.token == token) {
        reg.latest = None;
    }
}

/// Clears all process-global [`BootToken`] bindings (intended for isolated test harnesses).
pub fn clear_process_boot_tokens() {
    let mut reg = active_boot_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    reg.by_root.clear();
    reg.latest = None;
}
