//! Edits `packages/framework/guest-wasm` for `--spec direct` modules so every scaffolded
//! Direct-FFI module starts with an explicit fail-closed `PolicyTier::Denied` entry in
//! `ORIGIN_POLICY_TABLE` (`[INV:origin-proxy-covers-all-direct-modules]`).

use std::path::Path;

use crate::names::CapName;
use crate::workspace::read;
use crate::{PlannedFile, ScaffoldError};

const GUEST_WASM_MANIFEST: &str = "packages/framework/guest-wasm/Cargo.toml";
const GUEST_WASM_POLICY: &str = "packages/framework/guest-wasm/src/policy/mod.rs";

/// Adds `nativeview-<cap>` to `packages/framework/guest-wasm/Cargo.toml` `[dependencies]`.
pub(crate) fn edit_guest_wasm_manifest(
    repo_root: &Path,
    name: &CapName,
) -> Result<PlannedFile, ScaffoldError> {
    let text = read(repo_root, GUEST_WASM_MANIFEST)?;
    let pkg = format!("nativeview-{}", name.kebab);
    let entry = format!("{pkg} = {{ workspace = true, default-features = false }}");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();

    let deps_start = lines
        .iter()
        .position(|l| l.trim() == "[dependencies]")
        .ok_or_else(|| ScaffoldError(format!("{GUEST_WASM_MANIFEST} has no [dependencies]")))?;
    let deps_end = lines
        .iter()
        .enumerate()
        .skip(deps_start + 1)
        .find(|(_, l)| l.trim_start().starts_with('['))
        .map_or(lines.len(), |(i, _)| i);

    let nv_prefix = format!("{pkg} =");
    if lines[deps_start + 1..deps_end]
        .iter()
        .any(|l| l.trim_start().starts_with(&nv_prefix))
    {
        return Ok(PlannedFile {
            rel: GUEST_WASM_MANIFEST.into(),
            content: text,
            edits_existing: true,
        });
    }

    let insert_at = lines[deps_start + 1..deps_end]
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("nativeview-"))
        .find(|(_, l)| {
            l.split_whitespace()
                .next()
                .is_some_and(|dep| dep > pkg.as_str())
        })
        .map(|(offset, _)| deps_start + 1 + offset)
        .or_else(|| {
            lines[deps_start + 1..deps_end]
                .iter()
                .rposition(|l| l.starts_with("nativeview-"))
                .map(|offset| deps_start + 1 + offset + 1)
        })
        .ok_or_else(|| {
            ScaffoldError(format!(
                "{GUEST_WASM_MANIFEST} has no nativeview-* dependencies"
            ))
        })?;

    lines.insert(insert_at, entry);
    let mut content = lines.join("\n");
    if text.ends_with('\n') {
        content.push('\n');
    }
    Ok(PlannedFile {
        rel: GUEST_WASM_MANIFEST.into(),
        content,
        edits_existing: true,
    })
}

/// Registers `SVC_<UPPER>` and a fail-closed `PolicyTier::Denied` row in
/// `packages/framework/guest-wasm/src/policy/mod.rs` (`ORIGIN_POLICY_TABLE`).
pub(crate) fn edit_guest_wasm_policy(
    repo_root: &Path,
    name: &CapName,
) -> Result<PlannedFile, ScaffoldError> {
    let text = read(repo_root, GUEST_WASM_POLICY)?;
    let svc_const = format!("SVC_{}", name.upper);
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();

    if !lines
        .iter()
        .any(|l| l.trim_start().starts_with(&format!("pub const {svc_const}:")))
    {
        let last_svc = lines
            .iter()
            .rposition(|l| l.trim_start().starts_with("pub const SVC_"))
            .ok_or_else(|| {
                ScaffoldError(format!("{GUEST_WASM_POLICY} has no `pub const SVC_*` anchors"))
            })?;
        let mut at = last_svc + 1;
        while at < lines.len() && !lines[at - 1].trim_end().ends_with(';') {
            at += 1;
        }
        lines.insert(
            at,
            format!(
                "pub const {svc_const}: u32 = nativeview_{}::NV_MOD_{}_SERVICE_ID.raw();",
                name.snake, name.upper
            ),
        );
        lines.insert(
            at,
            format!(
                "/// Generated Direct-FFI module interface ID for `{}`.",
                name.kebab
            ),
        );
    }

    let dir_needle = format!("module_dir: \"{}\"", name.kebab);
    if !lines.iter().any(|l| l.contains(&dir_needle)) {
        let table_start = lines
            .iter()
            .position(|l| l.contains("pub const ORIGIN_POLICY_TABLE:"))
            .ok_or_else(|| {
                ScaffoldError(format!("{GUEST_WASM_POLICY} has no ORIGIN_POLICY_TABLE"))
            })?;
        let table_end = lines
            .iter()
            .enumerate()
            .skip(table_start + 1)
            .find(|(_, l)| l.trim() == "];")
            .map(|(i, _)| i)
            .ok_or_else(|| {
                ScaffoldError(format!(
                    "{GUEST_WASM_POLICY} ORIGIN_POLICY_TABLE has no closing `];`"
                ))
            })?;
        lines.insert(
            table_end,
            format!(
                "    ModulePolicyEntry {{ interface_id: {svc_const}, module_dir: \"{}\", tier: PolicyTier::Denied }},",
                name.kebab
            ),
        );
    }

    let mut content = lines.join("\n");
    if text.ends_with('\n') {
        content.push('\n');
    }
    Ok(PlannedFile {
        rel: GUEST_WASM_POLICY.into(),
        content,
        edits_existing: true,
    })
}
