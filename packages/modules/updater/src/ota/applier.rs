//! Production [`UpdateApplier`] wrapping [`OtaSlotManager`] for signed WASM + `NVAM0001` OTA slots.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::error::UpdaterError;
use crate::ota::boot::active_process_boot_token_for_root;
use crate::ota::slots::OtaSlotManager;
use crate::spec::{ActiveSlotInfo, ApplyMode, InstallOrigin, UpdateKind, UpdatePhase};
use crate::spi::{ApplyOutcome, StagedPayload, UpdateApplier};

/// Production [`UpdateApplier`] activating staged OTA bundles into inactive A/B slots.
pub struct OtaSlotApplier {
    manager: Arc<Mutex<OtaSlotManager>>,
}

impl OtaSlotApplier {
    /// Creates an [`OtaSlotApplier`] backed by `manager`.
    #[must_use]
    pub fn new(manager: Arc<Mutex<OtaSlotManager>>) -> Self {
        Self { manager }
    }

    /// Returns a shared handle to the underlying [`OtaSlotManager`].
    #[must_use]
    pub fn manager(&self) -> Arc<Mutex<OtaSlotManager>> {
        Arc::clone(&self.manager)
    }
}

impl UpdateApplier for OtaSlotApplier {
    fn id(&self) -> &str {
        "ota-slot-applier"
    }

    fn can_apply(&self, kind: UpdateKind, _origin: InstallOrigin) -> bool {
        kind == UpdateKind::Ota
    }

    fn preflight_verify(&self, staged: &StagedPayload) -> Result<(), UpdaterError> {
        let wasm_path = resolve_staged_wasm_path(&staged.staged_path);
        if !wasm_path.is_file() {
            return Err(UpdaterError::NotFound(format!(
                "staged OTA app.wasm missing at `{}`",
                wasm_path.display()
            )));
        }
        let wasm_bytes = fs::read(&wasm_path)?;
        crate::ota::compliance::validate_ota_wasm(&wasm_bytes)?;
        crate::crypto::verify_sha256_bytes(&wasm_bytes, &staged.sha256_hex)?;

        if staged.staged_path.is_dir() {
            let expected_manifest_sha = extract_assets_manifest_sha(staged.metadata_json.as_deref());
            let manifest_path = staged.staged_path.join("assets.nvmanifest");
            let assets_root = staged.staged_path.join("assets");
            let mut owned_assets = Vec::new();
            if assets_root.is_dir() {
                collect_staged_assets(&assets_root, &assets_root, &mut owned_assets)?;
            }
            if !owned_assets.is_empty() || manifest_path.is_file() || expected_manifest_sha.is_some() {
                let expected_sha = expected_manifest_sha.as_deref().ok_or_else(|| {
                    UpdaterError::InvalidArg(
                        "production OTA assets require authenticated `assets_manifest_sha256` (refusing unauthenticated manifest synthesis)".into(),
                    )
                })?;
                if !manifest_path.is_file() {
                    return Err(UpdaterError::NotFound(format!(
                        "authenticated `assets.nvmanifest` missing at `{}`",
                        manifest_path.display()
                    )));
                }
                let manifest_raw = fs::read(&manifest_path)?;
                crate::crypto::verify_sha256_bytes(&manifest_raw, expected_sha)?;
                let manifest = nativeview_assets::AssetManifest::decode(&manifest_raw).map_err(
                    |e| UpdaterError::InvalidArg(format!("invalid NVAM0001 assets.nvmanifest: {e}")),
                )?;
                let declared: HashSet<&str> =
                    manifest.entries().iter().map(|e| e.path.as_str()).collect();
                for (rel, _) in &owned_assets {
                    if !declared.contains(rel.as_str()) {
                        return Err(UpdaterError::InvalidArg(format!(
                            "undeclared extra OTA asset `{rel}` outside authenticated assets.nvmanifest"
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    fn apply(&self, staged: &StagedPayload, mode: ApplyMode) -> Result<ApplyOutcome, UpdaterError> {
        if mode == ApplyMode::StoreSheet {
            return Err(UpdaterError::Unsupported(
                "OtaSlotApplier does not handle ApplyMode::StoreSheet".into(),
            ));
        }

        let wasm_path = resolve_staged_wasm_path(&staged.staged_path);
        let wasm_bytes = fs::read(&wasm_path)?;

        let (manifest_bytes, owned_assets) = if staged.staged_path.is_dir() {
            let manifest_path = staged.staged_path.join("assets.nvmanifest");
            let manifest = if manifest_path.is_file() {
                Some(fs::read(&manifest_path)?)
            } else {
                None
            };
            let assets_root = staged.staged_path.join("assets");
            let mut collected = Vec::new();
            if assets_root.is_dir() {
                collect_staged_assets(&assets_root, &assets_root, &mut collected)?;
            }
            (manifest, collected)
        } else {
            (None, Vec::new())
        };

        let expected_manifest_sha = extract_assets_manifest_sha(staged.metadata_json.as_deref());
        // Production OTA staging MUST NEVER synthesize an unauthenticated assets.nvmanifest!
        if !owned_assets.is_empty() && (manifest_bytes.is_none() || expected_manifest_sha.is_none())
        {
            return Err(UpdaterError::InvalidArg(
                "production OTA staging requires authenticated `assets.nvmanifest` and `assets_manifest_sha256`"
                    .into(),
            ));
        }

        let asset_refs: Vec<(&str, &[u8])> = owned_assets
            .iter()
            .map(|(rel, bytes)| (rel.as_str(), bytes.as_slice()))
            .collect();

        let slot_info = {
            let mut mgr = self.manager.lock().unwrap_or_else(|e| e.into_inner());
            mgr.stage_and_activate_with_assets_manifest(
                &staged.update_id,
                &staged.version,
                staged.sequence,
                &wasm_bytes,
                &staged.sha256_hex,
                manifest_bytes.as_deref(),
                expected_manifest_sha.as_deref(),
                &asset_refs,
            )?;
            mgr.active_slot_info()
        };

        Ok(ApplyOutcome {
            phase: UpdatePhase::RestartRequired,
            active_slot: Some(slot_info),
            message: Some("OTA bundle staged in inactive A/B slot; restart or hot-swap to activate".into()),
        })
    }

    fn confirm_healthy(&self) -> Result<ActiveSlotInfo, UpdaterError> {
        let mut mgr = self.manager.lock().unwrap_or_else(|e| e.into_inner());
        let token = mgr
            .bound_boot_token()
            .cloned()
            .or_else(|| active_process_boot_token_for_root(mgr.root_dir()));
        if let Some(tok) = token {
            mgr.mark_healthy_with_token(&tok)
        } else {
            mgr.mark_healthy()
        }
    }

    fn reconcile_on_boot(&self) -> Result<Option<ActiveSlotInfo>, UpdaterError> {
        let mut mgr = self.manager.lock().unwrap_or_else(|e| e.into_inner());
        let resolved = mgr.resolve_boot_and_bind_process()?;
        Ok(Some(resolved.slot_info))
    }
}

fn resolve_staged_wasm_path(staged_path: &Path) -> std::path::PathBuf {
    if staged_path.is_dir() {
        staged_path.join("app.wasm")
    } else {
        staged_path.to_path_buf()
    }
}

fn collect_staged_assets(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), UpdaterError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_staged_assets(root, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| UpdaterError::StateError(format!("strip_prefix failed: {e}")))?;
            let rel_str = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            let bytes = fs::read(&path)?;
            out.push((rel_str, bytes));
        }
    }
    Ok(())
}

fn extract_assets_manifest_sha(metadata_json: Option<&str>) -> Option<String> {
    let raw = metadata_json?;
    let limits = nativeview_codec::json::JsonLimits {
        max_depth: 4,
        max_bytes: 4096,
        max_members: 32,
    };
    let mut s = nativeview_codec::json::JsonScanner::from_bytes(raw.as_bytes(), limits).ok()?;
    s.begin_object().ok()?;
    while let Ok(Some(key)) = s.next_key() {
        if &*key == "assets_manifest_sha256" {
            return s.parse_str().ok().map(|v| v.into_owned());
        }
        let _ = s.skip_value();
    }
    None
}
