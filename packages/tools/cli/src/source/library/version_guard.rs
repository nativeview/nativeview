//! Version-skew guard checking that the app's resolved `nativeview-ui` dependency matches
//! the `nv` CLI's embedded [`UI_CRATE_VERSION`] before copying library source into the app.

use std::fs;
use std::path::Path;

use nativeview_ui::source::UI_CRATE_VERSION;

/// Checks whether a resolved `nativeview-ui` disk path's crate version matches the CLI's embedded
/// [`UI_CRATE_VERSION`], refusing cleanly on skew instead of patching mismatched source.
pub(super) fn check_ui_crate_version_match(disk_path: Option<&Path>) -> Result<(), String> {
    let Some(path) = disk_path else {
        return Ok(());
    };
    let Some(version) = read_package_version_for_file(path, "nativeview-ui") else {
        return Ok(());
    };
    if version != UI_CRATE_VERSION {
        return Err(format!(
            "cannot copy from `nativeview-ui` v{version} because this `nv` CLI embeds `nativeview-ui` v{UI_CRATE_VERSION}; align your `nativeview-ui` dependency version with `nv` before editing library sources"
        ));
    }
    Ok(())
}

/// Checks `Cargo.lock` (walking up from `app_root`) for a resolved `nativeview-ui` version skew.
pub(super) fn check_lockfile_ui_version(app_root: &Path) -> Result<(), String> {
    let Some(lock_path) = app_root
        .ancestors()
        .map(|a| a.join("Cargo.lock"))
        .find(|p| p.is_file())
    else {
        return Ok(());
    };
    let Ok(raw) = fs::read_to_string(lock_path) else {
        return Ok(());
    };
    let mut in_ui_pkg = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == "[[package]]" {
            in_ui_pkg = false;
        } else if trimmed == r#"name = "nativeview-ui""# {
            in_ui_pkg = true;
        } else if in_ui_pkg
            && let Some(ver) = trimmed
                .strip_prefix("version = \"")
                .and_then(|s| s.strip_suffix('"'))
        {
            if ver != UI_CRATE_VERSION {
                return Err(format!(
                    "cannot copy from `nativeview-ui` v{ver} (from Cargo.lock) because this `nv` CLI embeds `nativeview-ui` v{UI_CRATE_VERSION}; align your `nativeview-ui` dependency version with `nv`"
                ));
            }
            return Ok(());
        }
    }
    Ok(())
}

fn read_package_version_for_file(file: &Path, expected_name: &str) -> Option<String> {
    let cargo_toml = file
        .ancestors()
        .map(|a| a.join("Cargo.toml"))
        .find(|p| p.is_file())?;
    let raw = fs::read_to_string(&cargo_toml).ok()?;
    let doc: toml::Value = toml::from_str(&raw).ok()?;
    let pkg = doc.get("package")?.as_table()?;
    if pkg.get("name")?.as_str()? != expected_name {
        return None;
    }
    match pkg.get("version")? {
        toml::Value::String(s) => Some(s.clone()),
        toml::Value::Table(t)
            if t.get("workspace").and_then(toml::Value::as_bool) == Some(true) =>
        {
            let pkg_dir = cargo_toml.parent()?;
            for anc in pkg_dir.ancestors().skip(1) {
                let ws_toml = anc.join("Cargo.toml");
                if !ws_toml.is_file() {
                    continue;
                }
                let Ok(ws_raw) = fs::read_to_string(&ws_toml) else {
                    continue;
                };
                if let Ok(ws_doc) = toml::from_str::<toml::Value>(&ws_raw)
                    && let Some(ver) = ws_doc
                        .get("workspace")
                        .and_then(|w| w.get("package"))
                        .and_then(|p| p.get("version"))
                        .and_then(toml::Value::as_str)
                {
                    return Some(ver.to_owned());
                }
            }
            None
        }
        _ => None,
    }
}
