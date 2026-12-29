//! Discovery and emission of `cxx/cmake/NvModuleCatalog.generated.cmake` from
//! `packages/modules/*/Cargo.toml` (`[package.metadata.nativeview.direct_host]` and
//! `[package.metadata.nativeview.component]`).
//!
//! Two-part catalog consumed by `cxx/cmake/NvOsModules.cmake`:
//!   1. `direct_host`: OS-module spec subdirectories, OS-first leaf routing categories, default
//!      OS-linked leaves, Apple OS target lists, and optional per-OS Direct-FFI host bindings
//!      (target, include, sinks, registration, core accessor).
//!   2. `component_plugin`: per-backend (`apple`, `gtk`, `qt`, `windows`) native component plugin
//!      targets, headers, factories, and optional `direct_host_arg` accessors.

use std::collections::BTreeMap;
use std::path::Path;

const MODULES_DIR: &str = "packages/modules";
use crate::error::CodegenError;

/// Output path relative to the workspace root.
pub const CMAKE_CATALOG_PATH: &str = "cxx/cmake/NvModuleCatalog.generated.cmake";

const OS_KEYS: &[&str] = &["apple", "linux", "windows", "gtk", "qt"];
const BACKEND_KEYS: &[&str] = &["apple", "gtk", "qt", "windows"];
const DIRECT_HOST_KEYS: &[&str] = &[
    "snake", "os_spec", "routing", "default_os_link", "apple_os_target", "apple_ios",
    "apple_extra_subdir", "apple_extra_guard", "optional", "core_accessor_name",
    "apple", "linux", "windows", "gtk", "qt",
];
const DIRECT_HOST_OS_KEYS: &[&str] = &[
    "subdir", "guard_target", "target", "raw_targets", "include", "members", "set_sink",
    "register", "activate", "unregister", "core_accessor_type", "core_accessor_expr",
    "apple_host_only", "portable",
];
const COMPONENT_KEYS: &[&str] = &["snake", "optional", "apple", "gtk", "qt", "windows"];
const COMPONENT_BACKEND_KEYS: &[&str] = &[
    "subdir", "target", "raw_targets", "header", "objc", "factory", "direct_host_arg",
];
const ROUTING_KINDS: &[&str] = &[
    "pure_os", "header_fallback_non_apple", "linux_toolkit_exception",
    "window_toolkit_exception", "os_only",
];

mod cmake;
mod types;
pub use cmake::generate_cmake_module_catalog;
pub use types::{
    ComponentBackendBinding, ComponentPluginEntry, DirectHostEntry, DirectHostOsBinding,
    ModuleCatalog,
};


fn reject_unknown_keys(tbl: &toml::Table, allowed: &[&str], ctx: &str) -> Result<(), CodegenError> {
    for key in tbl.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(CodegenError::validation(format!(
                "{ctx}: unknown key `{key}` (allowed: {})",
                allowed.join(", ")
            )));
        }
    }
    Ok(())
}

fn opt_bool(tbl: &toml::Table, key: &str, default: bool, ctx: &str) -> Result<bool, CodegenError> {
    match tbl.get(key) {
        None => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| CodegenError::validation(format!("{ctx}: `{key}` must be a boolean"))),
    }
}

fn opt_str(tbl: &toml::Table, key: &str, ctx: &str) -> Result<Option<String>, CodegenError> {
    match tbl.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| CodegenError::validation(format!("{ctx}: `{key}` must be a string"))),
    }
}

fn req_str(tbl: &toml::Table, key: &str, ctx: &str) -> Result<String, CodegenError> {
    match opt_str(tbl, key, ctx)? {
        Some(s) if !s.is_empty() => Ok(s),
        Some(_) => Err(CodegenError::validation(format!("{ctx}: `{key}` must not be empty"))),
        None => Err(CodegenError::validation(format!("{ctx}: missing string key `{key}`"))),
    }
}

fn opt_table<'a>(tbl: &'a toml::Table, key: &str, ctx: &str) -> Result<Option<&'a toml::Table>, CodegenError> {
    match tbl.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_table()
            .map(Some)
            .ok_or_else(|| CodegenError::validation(format!("{ctx}: `{key}` must be a TOML table"))),
    }
}

fn get_str_list(tbl: &toml::Table, key: &str, ctx: &str) -> Result<Vec<String>, CodegenError> {
    let Some(val) = tbl.get(key) else {
        return Ok(Vec::new());
    };
    let arr = val
        .as_array()
        .ok_or_else(|| CodegenError::validation(format!("{ctx}: `{key}` must be an array of strings")))?;
    arr.iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| CodegenError::validation(format!("{ctx}: `{key}` entries must be strings")))
        })
        .collect()
}

fn validate_cap_dir(val: &str, ctx: &str) -> Result<(), CodegenError> {
    let valid = !val.is_empty()
        && val.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && val
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    if !valid {
        return Err(CodegenError::validation(format!(
            "{ctx}: invalid module directory name `{val}` for CMake catalog"
        )));
    }
    Ok(())
}

pub(super) fn validate_ident(val: &str, key: &str, ctx: &str) -> Result<(), CodegenError> {
    let valid = !val.is_empty()
        && val.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && val.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if !valid {
        return Err(CodegenError::validation(format!(
            "{ctx}: `{key}` value `{val}` must be a valid ASCII identifier"
        )));
    }
    Ok(())
}

pub(super) fn validate_cmake_target(val: &str, key: &str, ctx: &str) -> Result<(), CodegenError> {
    let valid = !val.is_empty()
        && val
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.' | b'+'));
    if !valid {
        return Err(CodegenError::validation(format!(
            "{ctx}: `{key}` value `{val}` contains characters unsafe for CMake target tokens"
        )));
    }
    Ok(())
}

fn validate_rel_subdir(val: &str, key: &str, ctx: &str) -> Result<(), CodegenError> {
    let valid = !val.is_empty()
        && !val.starts_with('/')
        && val.split('/').all(|seg| !seg.is_empty() && seg != "..")
        && val
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/'));
    if !valid {
        return Err(CodegenError::validation(format!(
            "{ctx}: `{key}` value `{val}` must be a safe relative path"
        )));
    }
    Ok(())
}

fn validate_single_line(val: &str, key: &str, ctx: &str) -> Result<(), CodegenError> {
    if val.contains('\n') || val.contains('\r') {
        return Err(CodegenError::validation(format!("{ctx}: `{key}` must be single-line")));
    }
    Ok(())
}

fn parse_direct_host_os(tbl: &toml::Table, ctx: &str) -> Result<DirectHostOsBinding, CodegenError> {
    reject_unknown_keys(tbl, DIRECT_HOST_OS_KEYS, ctx)?;
    let subdir = req_str(tbl, "subdir", ctx)?;
    let guard_target = req_str(tbl, "guard_target", ctx)?;
    let target = req_str(tbl, "target", ctx)?;
    let raw_targets = get_str_list(tbl, "raw_targets", ctx)?;
    let include = req_str(tbl, "include", ctx)?;
    let core_accessor_type = opt_str(tbl, "core_accessor_type", ctx)?.unwrap_or_default();
    let core_accessor_expr = opt_str(tbl, "core_accessor_expr", ctx)?.unwrap_or_default();
    validate_rel_subdir(&subdir, "subdir", ctx)?;
    validate_cmake_target(&guard_target, "guard_target", ctx)?;
    validate_cmake_target(&target, "target", ctx)?;
    for raw in &raw_targets {
        validate_cmake_target(raw, "raw_targets", ctx)?;
    }
    validate_single_line(&include, "include", ctx)?;
    validate_single_line(&core_accessor_type, "core_accessor_type", ctx)?;
    validate_single_line(&core_accessor_expr, "core_accessor_expr", ctx)?;
    Ok(DirectHostOsBinding {
        subdir,
        guard_target,
        target,
        raw_targets,
        include,
        members: opt_str(tbl, "members", ctx)?.unwrap_or_default(),
        set_sink: opt_str(tbl, "set_sink", ctx)?.unwrap_or_default(),
        register: opt_str(tbl, "register", ctx)?.unwrap_or_default(),
        activate: opt_str(tbl, "activate", ctx)?.unwrap_or_default(),
        unregister: opt_str(tbl, "unregister", ctx)?.unwrap_or_default(),
        core_accessor_type,
        core_accessor_expr,
        apple_host_only: opt_bool(tbl, "apple_host_only", false, ctx)?,
        portable: opt_bool(tbl, "portable", false, ctx)?,
    })
}

fn parse_component_backend(tbl: &toml::Table, ctx: &str) -> Result<ComponentBackendBinding, CodegenError> {
    reject_unknown_keys(tbl, COMPONENT_BACKEND_KEYS, ctx)?;
    let subdir = req_str(tbl, "subdir", ctx)?;
    let target = req_str(tbl, "target", ctx)?;
    let raw_targets = get_str_list(tbl, "raw_targets", ctx)?;
    let header = req_str(tbl, "header", ctx)?;
    let factory = req_str(tbl, "factory", ctx)?;
    let direct_host_arg = opt_str(tbl, "direct_host_arg", ctx)?;
    validate_rel_subdir(&subdir, "subdir", ctx)?;
    validate_cmake_target(&target, "target", ctx)?;
    for raw in &raw_targets {
        validate_cmake_target(raw, "raw_targets", ctx)?;
    }
    validate_single_line(&header, "header", ctx)?;
    validate_single_line(&factory, "factory", ctx)?;
    if let Some(ref arg) = direct_host_arg {
        validate_ident(arg, "direct_host_arg", ctx)?;
    }
    Ok(ComponentBackendBinding {
        subdir,
        target,
        raw_targets,
        header,
        objc: opt_bool(tbl, "objc", false, ctx)?,
        factory,
        direct_host_arg,
    })
}

fn parse_module_manifest(
    cap_dir: &str,
    manifest: &Path,
) -> Result<(Option<DirectHostEntry>, Option<ComponentPluginEntry>), CodegenError> {
    let text = std::fs::read_to_string(manifest).map_err(|e| CodegenError::io_path(manifest, e))?;
    let root: toml::Table = text.parse().map_err(|e| CodegenError::io_path(manifest, e))?;
    let ctx_base = format!("{MODULES_DIR}/{cap_dir}/Cargo.toml");
    let Some(nv_val) = root
        .get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("nativeview"))
    else {
        return Ok((None, None));
    };
    let nv = nv_val
        .as_table()
        .ok_or_else(|| CodegenError::validation(format!("{ctx_base}: `[package.metadata.nativeview]` must be a table")))?;

    let default_snake = cap_dir.replace('-', "_");

    let direct_host = if let Some(dh) = opt_table(nv, "direct_host", &ctx_base)? {
        let dh_ctx = format!("{ctx_base} [package.metadata.nativeview.direct_host]");
        validate_cap_dir(cap_dir, &dh_ctx)?;
        reject_unknown_keys(dh, DIRECT_HOST_KEYS, &dh_ctx)?;
        let snake = opt_str(dh, "snake", &dh_ctx)?.unwrap_or_else(|| default_snake.clone());
        validate_ident(&snake, "snake", &dh_ctx)?;
        let routing = opt_str(dh, "routing", &dh_ctx)?;
        if let Some(ref r) = routing
            && !ROUTING_KINDS.contains(&r.as_str())
        {
            return Err(CodegenError::validation(format!(
                "{dh_ctx}: unknown direct_host.routing `{r}` (expected one of {})",
                ROUTING_KINDS.join(", ")
            )));
        }
        let apple_extra_guard = opt_str(dh, "apple_extra_guard", &dh_ctx)?;
        if let Some(ref g) = apple_extra_guard {
            validate_cmake_target(g, "apple_extra_guard", &dh_ctx)?;
        }
        let core_accessor_name = opt_str(dh, "core_accessor_name", &dh_ctx)?;
        if let Some(ref acc) = core_accessor_name {
            validate_ident(acc, "core_accessor_name", &dh_ctx)?;
        }
        let optional = opt_bool(dh, "optional", false, &dh_ctx)?;
        let mut os_bindings = BTreeMap::new();
        for &os in OS_KEYS {
            if let Some(sub) = opt_table(dh, os, &dh_ctx)? {
                let ctx = format!("{ctx_base} [package.metadata.nativeview.direct_host.{os}]");
                os_bindings.insert(os.to_owned(), parse_direct_host_os(sub, &ctx)?);
            }
        }
        if !os_bindings.is_empty() && !optional {
            return Err(CodegenError::validation(format!(
                "{dh_ctx}: per-OS direct_host bindings require `optional = true` (non-optional OS modules use `os_spec` + `default_os_link` + `routing`)"
            )));
        }
        Some(DirectHostEntry {
            cap_dir: cap_dir.to_owned(),
            snake,
            os_spec: opt_bool(dh, "os_spec", false, &dh_ctx)?,
            routing,
            default_os_link: opt_bool(dh, "default_os_link", false, &dh_ctx)?,
            apple_os_target: opt_bool(dh, "apple_os_target", false, &dh_ctx)?,
            apple_ios: opt_bool(dh, "apple_ios", true, &dh_ctx)?,
            apple_extra_subdir: opt_bool(dh, "apple_extra_subdir", false, &dh_ctx)?,
            apple_extra_guard,
            optional,
            core_accessor_name,
            os_bindings,
        })
    } else {
        None
    };

    let component = if let Some(comp) = opt_table(nv, "component", &ctx_base)? {
        let comp_ctx = format!("{ctx_base} [package.metadata.nativeview.component]");
        validate_cap_dir(cap_dir, &comp_ctx)?;
        reject_unknown_keys(comp, COMPONENT_KEYS, &comp_ctx)?;
        let snake = opt_str(comp, "snake", &comp_ctx)?.unwrap_or_else(|| default_snake.clone());
        validate_ident(&snake, "snake", &comp_ctx)?;
        let optional = opt_bool(comp, "optional", true, &comp_ctx)?;
        if !optional {
            return Err(CodegenError::validation(format!(
                "{comp_ctx}: `optional = false` is unsupported (component plugins must set `optional = true` so hosts link them via `-DNV_MODULES=...`)"
            )));
        }
        let mut backends = BTreeMap::new();
        for &backend in BACKEND_KEYS {
            if let Some(sub) = opt_table(comp, backend, &comp_ctx)? {
                let ctx = format!("{ctx_base} [package.metadata.nativeview.component.{backend}]");
                backends.insert(backend.to_owned(), parse_component_backend(sub, &ctx)?);
            }
        }
        Some(ComponentPluginEntry {
            cap_dir: cap_dir.to_owned(),
            snake,
            optional,
            backends,
        })
    } else {
        None
    };

    Ok((direct_host, component))
}

/// Discovers catalog metadata across `roots` (earlier roots win per `cap_dir` for `--out` overlay).
pub fn discover_module_catalog_in(roots: &[&Path]) -> Result<ModuleCatalog, CodegenError> {
    let mut direct_by_cap: BTreeMap<String, DirectHostEntry> = BTreeMap::new();
    let mut comp_by_cap: BTreeMap<String, ComponentPluginEntry> = BTreeMap::new();
    let mut seen_caps = std::collections::BTreeSet::new();

    for root in roots {
        let dir = root.join(MODULES_DIR);
        if !dir.is_dir() {
            continue;
        }
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .map_err(|e| CodegenError::io_path(&dir, e))?
            .map(|e| e.map(|x| x.path()).map_err(|err| CodegenError::io_path(&dir, err)))
            .collect::<Result<Vec<_>, _>>()?;
        entries.sort();
        for mod_dir in entries {
            let Some(cap_dir) = mod_dir.file_name().and_then(|n| n.to_str()) else { continue };
            let manifest = mod_dir.join("Cargo.toml");
            if !manifest.is_file() || !seen_caps.insert(cap_dir.to_owned()) {
                continue;
            }
            let (dh, comp) = parse_module_manifest(cap_dir, &manifest)?;
            if let Some(entry) = dh {
                direct_by_cap.insert(cap_dir.to_owned(), entry);
            }
            if let Some(entry) = comp {
                comp_by_cap.insert(cap_dir.to_owned(), entry);
            }
        }
    }

    Ok(ModuleCatalog {
        direct_hosts: direct_by_cap.into_values().collect(),
        component_plugins: comp_by_cap.into_values().collect(),
    })
}

#[cfg(test)]
mod tests;
