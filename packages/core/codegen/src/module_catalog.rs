//! Discovery and emission of `cxx/cmake/NveModuleCatalog.generated.cmake` from
//! `packages/modules/*/Cargo.toml` (`[package.metadata.nve.direct_host]` and
//! `[package.metadata.nve.component]`).
//!
//! Two-part catalog consumed by `cxx/cmake/NveOsModules.cmake`:
//!   1. `direct_host`: OS-module spec subdirectories, OS-first leaf routing categories, default
//!      OS-linked leaves, Apple OS target lists, and optional per-OS Direct-FFI host bindings
//!      (target, include, sinks, registration, core accessor).
//!   2. `component_plugin`: per-backend (`apple`, `gtk`, `qt`, `windows`) native component plugin
//!      targets, headers, factories, and optional `direct_host_arg` accessors.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use crate::direct_specs::MODULES_DIR;
use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;

/// Output path relative to the workspace root.
pub const CMAKE_CATALOG_PATH: &str = "cxx/cmake/NveModuleCatalog.generated.cmake";

const OS_KEYS: &[&str] = &["apple", "linux", "windows"];
const BACKEND_KEYS: &[&str] = &["apple", "gtk", "qt", "windows"];
const ROUTING_KINDS: &[&str] = &[
    "pure_os",
    "header_fallback_non_apple",
    "linux_toolkit_exception",
    "window_toolkit_exception",
    "os_only",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirectHostOsBinding {
    pub subdir: String,
    pub guard_target: String,
    pub target: String,
    pub raw_targets: Vec<String>,
    pub include: String,
    pub members: String,
    pub set_sink: String,
    pub register: String,
    pub activate: String,
    pub unregister: String,
    pub core_accessor_type: String,
    pub core_accessor_expr: String,
    pub apple_host_only: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirectHostEntry {
    pub cap_dir: String,
    pub snake: String,
    pub os_spec: bool,
    pub routing: Option<String>,
    pub default_os_link: bool,
    pub apple_os_target: bool,
    pub apple_ios: bool,
    pub apple_extra_subdir: bool,
    pub apple_extra_guard: Option<String>,
    pub optional: bool,
    pub core_accessor_name: Option<String>,
    pub os_bindings: BTreeMap<String, DirectHostOsBinding>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComponentBackendBinding {
    pub subdir: String,
    pub target: String,
    pub raw_targets: Vec<String>,
    pub header: String,
    pub objc: bool,
    pub factory: String,
    pub direct_host_arg: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComponentPluginEntry {
    pub cap_dir: String,
    pub snake: String,
    pub optional: bool,
    pub backends: BTreeMap<String, ComponentBackendBinding>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleCatalog {
    pub direct_hosts: Vec<DirectHostEntry>,
    pub component_plugins: Vec<ComponentPluginEntry>,
}

fn io(path: &Path, e: impl std::fmt::Display) -> CodegenError {
    CodegenError::Io { path: path.display().to_string(), message: e.to_string() }
}

fn get_bool(tbl: &toml::Table, key: &str, default: bool) -> bool {
    tbl.get(key).and_then(toml::Value::as_bool).unwrap_or(default)
}

fn get_str(tbl: &toml::Table, key: &str) -> Option<String> {
    tbl.get(key).and_then(toml::Value::as_str).map(str::to_owned)
}

fn req_str(tbl: &toml::Table, key: &str, ctx: &str) -> Result<String, CodegenError> {
    get_str(tbl, key).ok_or_else(|| CodegenError::validation(format!("{ctx}: missing string key `{key}`")))
}

fn get_str_list(tbl: &toml::Table, key: &str) -> Result<Vec<String>, CodegenError> {
    let Some(val) = tbl.get(key) else {
        return Ok(Vec::new());
    };
    let arr = val
        .as_array()
        .ok_or_else(|| CodegenError::validation(format!("`{key}` must be an array of strings")))?;
    arr.iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| CodegenError::validation(format!("`{key}` entries must be strings")))
        })
        .collect()
}

fn parse_direct_host_os(tbl: &toml::Table, ctx: &str) -> Result<DirectHostOsBinding, CodegenError> {
    Ok(DirectHostOsBinding {
        subdir: req_str(tbl, "subdir", ctx)?,
        guard_target: req_str(tbl, "guard_target", ctx)?,
        target: req_str(tbl, "target", ctx)?,
        raw_targets: get_str_list(tbl, "raw_targets")?,
        include: req_str(tbl, "include", ctx)?,
        members: get_str(tbl, "members").unwrap_or_default(),
        set_sink: get_str(tbl, "set_sink").unwrap_or_default(),
        register: get_str(tbl, "register").unwrap_or_default(),
        activate: get_str(tbl, "activate").unwrap_or_default(),
        unregister: get_str(tbl, "unregister").unwrap_or_default(),
        core_accessor_type: get_str(tbl, "core_accessor_type").unwrap_or_default(),
        core_accessor_expr: get_str(tbl, "core_accessor_expr").unwrap_or_default(),
        apple_host_only: get_bool(tbl, "apple_host_only", false),
    })
}

fn parse_component_backend(tbl: &toml::Table, ctx: &str) -> Result<ComponentBackendBinding, CodegenError> {
    Ok(ComponentBackendBinding {
        subdir: req_str(tbl, "subdir", ctx)?,
        target: req_str(tbl, "target", ctx)?,
        raw_targets: get_str_list(tbl, "raw_targets")?,
        header: req_str(tbl, "header", ctx)?,
        objc: get_bool(tbl, "objc", false),
        factory: req_str(tbl, "factory", ctx)?,
        direct_host_arg: get_str(tbl, "direct_host_arg"),
    })
}

fn parse_module_manifest(
    cap_dir: &str,
    manifest: &Path,
) -> Result<(Option<DirectHostEntry>, Option<ComponentPluginEntry>), CodegenError> {
    let text = std::fs::read_to_string(manifest).map_err(|e| io(manifest, e))?;
    let root: toml::Table = text.parse().map_err(|e| io(manifest, e))?;
    let Some(nve) = root
        .get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("nve"))
        .and_then(toml::Value::as_table)
    else {
        return Ok((None, None));
    };

    let default_snake = cap_dir.replace('-', "_");
    let ctx_base = format!("{MODULES_DIR}/{cap_dir}/Cargo.toml");

    let direct_host = if let Some(dh) = nve.get("direct_host").and_then(toml::Value::as_table) {
        let snake = get_str(dh, "snake").unwrap_or_else(|| default_snake.clone());
        let routing = get_str(dh, "routing");
        if let Some(ref r) = routing
            && !ROUTING_KINDS.contains(&r.as_str())
        {
            return Err(CodegenError::validation(format!(
                "{ctx_base}: unknown direct_host.routing `{r}` (expected one of {})",
                ROUTING_KINDS.join(", ")
            )));
        }
        let mut os_bindings = BTreeMap::new();
        for &os in OS_KEYS {
            if let Some(sub) = dh.get(os).and_then(toml::Value::as_table) {
                let ctx = format!("{ctx_base} [package.metadata.nve.direct_host.{os}]");
                os_bindings.insert(os.to_owned(), parse_direct_host_os(sub, &ctx)?);
            }
        }
        Some(DirectHostEntry {
            cap_dir: cap_dir.to_owned(),
            snake,
            os_spec: get_bool(dh, "os_spec", false),
            routing,
            default_os_link: get_bool(dh, "default_os_link", false),
            apple_os_target: get_bool(dh, "apple_os_target", false),
            apple_ios: get_bool(dh, "apple_ios", true),
            apple_extra_subdir: get_bool(dh, "apple_extra_subdir", false),
            apple_extra_guard: get_str(dh, "apple_extra_guard"),
            optional: get_bool(dh, "optional", false),
            core_accessor_name: get_str(dh, "core_accessor_name"),
            os_bindings,
        })
    } else {
        None
    };

    let component = if let Some(comp) = nve.get("component").and_then(toml::Value::as_table) {
        let snake = get_str(comp, "snake").unwrap_or_else(|| default_snake.clone());
        let mut backends = BTreeMap::new();
        for &backend in BACKEND_KEYS {
            if let Some(sub) = comp.get(backend).and_then(toml::Value::as_table) {
                let ctx = format!("{ctx_base} [package.metadata.nve.component.{backend}]");
                backends.insert(backend.to_owned(), parse_component_backend(sub, &ctx)?);
            }
        }
        Some(ComponentPluginEntry {
            cap_dir: cap_dir.to_owned(),
            snake,
            optional: get_bool(comp, "optional", true),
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
            .map_err(|e| io(&dir, e))?
            .map(|e| e.map(|x| x.path()).map_err(|err| io(&dir, err)))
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

fn cmake_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            '$' => out.push_str("\\$"),
            _ => out.push(ch),
        }
    }
    out
}

fn push_set_list(out: &mut String, var: &str, items: &[String]) {
    if items.is_empty() {
        let _ = writeln!(out, "set({var} \"\")");
    } else {
        let _ = writeln!(out, "set({var} {})", items.join(" "));
    }
}

/// Renders the two-part `cxx/cmake/NveModuleCatalog.generated.cmake` from `catalog`.
pub fn generate_cmake_module_catalog(catalog: &ModuleCatalog) -> Result<GeneratedFile, CodegenError> {
    let mut out = String::with_capacity(8192);
    out.push_str("# @generated by nve-codegen (module_catalog.rs) from packages/modules/*/Cargo.toml. DO NOT EDIT.\n");
    out.push_str("# Two-part CMake catalog consumed by cxx/cmake/NveOsModules.cmake:\n");
    out.push_str("#   1. direct_host      — OS spec modules, OS-first leaf routing, and optional per-OS Direct-FFI hosts.\n");
    out.push_str("#   2. component_plugin — Per-backend native component plugins (header, target, factory, direct_host arg).\n\n");
    out.push_str("include_guard(GLOBAL)\n\n");

    // === Section 1: direct_host ===
    out.push_str("# =============================================================================\n");
    out.push_str("# Section 1: direct_host\n");
    out.push_str("# =============================================================================\n\n");

    let os_spec_caps: Vec<String> = catalog.direct_hosts.iter().filter(|d| d.os_spec).map(|d| d.cap_dir.clone()).collect();
    let os_spec_snakes: Vec<String> = catalog.direct_hosts.iter().filter(|d| d.os_spec).map(|d| d.snake.clone()).collect();
    let default_os_links: Vec<String> = catalog.direct_hosts.iter().filter(|d| d.default_os_link).map(|d| d.snake.clone()).collect();
    let apple_os_always: Vec<String> = catalog
        .direct_hosts
        .iter()
        .filter(|d| d.apple_os_target && d.apple_ios)
        .map(|d| format!("nve::{}_apple", d.snake))
        .collect();
    let apple_os_macos_only: Vec<String> = catalog
        .direct_hosts
        .iter()
        .filter(|d| d.apple_os_target && !d.apple_ios)
        .map(|d| format!("nve::{}_apple", d.snake))
        .collect();
    let apple_extra_caps: Vec<String> = catalog
        .direct_hosts
        .iter()
        .filter(|d| d.apple_extra_subdir)
        .map(|d| d.cap_dir.clone())
        .collect();
    let apple_extra_guards: Vec<String> = catalog
        .direct_hosts
        .iter()
        .filter(|d| d.apple_extra_subdir)
        .map(|d| d.apple_extra_guard.clone().unwrap_or_else(|| format!("nve_{}_cxx", d.snake)))
        .collect();

    push_set_list(&mut out, "NVE_CATALOG_OS_SPEC_CAPS", &os_spec_caps);
    push_set_list(&mut out, "NVE_CATALOG_OS_SPEC_SNAKES", &os_spec_snakes);
    push_set_list(&mut out, "NVE_CATALOG_DEFAULT_OS_LINK_SNAKES", &default_os_links);
    push_set_list(&mut out, "NVE_CATALOG_APPLE_OS_TARGETS", &apple_os_always);
    push_set_list(&mut out, "NVE_CATALOG_APPLE_MACOS_ONLY_OS_TARGETS", &apple_os_macos_only);
    push_set_list(&mut out, "NVE_CATALOG_APPLE_EXTRA_SPEC_CAPS", &apple_extra_caps);
    push_set_list(&mut out, "NVE_CATALOG_APPLE_EXTRA_SPEC_GUARDS", &apple_extra_guards);

    for &(routing_kind, var) in &[
        ("pure_os", "NVE_CATALOG_ROUTING_PURE_OS"),
        ("header_fallback_non_apple", "NVE_CATALOG_ROUTING_HEADER_FALLBACK_NON_APPLE"),
        ("linux_toolkit_exception", "NVE_CATALOG_ROUTING_LINUX_TOOLKIT_EXCEPTIONS"),
        ("window_toolkit_exception", "NVE_CATALOG_ROUTING_WINDOW_TOOLKIT_EXCEPTIONS"),
    ] {
        let mods: Vec<String> = catalog
            .direct_hosts
            .iter()
            .filter(|d| d.routing.as_deref() == Some(routing_kind))
            .map(|d| d.snake.clone())
            .collect();
        push_set_list(&mut out, var, &mods);
    }

    let opt_direct: Vec<String> = catalog
        .direct_hosts
        .iter()
        .filter(|d| d.optional && !d.os_bindings.is_empty())
        .map(|d| d.snake.clone())
        .collect();
    push_set_list(&mut out, "NVE_CATALOG_OPTIONAL_DIRECT_HOSTS", &opt_direct);

    let core_accessors: Vec<String> = catalog
        .direct_hosts
        .iter()
        .filter_map(|d| d.core_accessor_name.clone())
        .collect();
    push_set_list(&mut out, "NVE_CATALOG_CORE_ACCESSORS", &core_accessors);

    for dh in catalog.direct_hosts.iter().filter(|d| d.optional && !d.os_bindings.is_empty()) {
        let up = dh.snake.to_ascii_uppercase();
        out.push('\n');
        let _ = writeln!(out, "# direct_host: {} ({})", dh.snake, dh.cap_dir);
        if let Some(ref acc) = dh.core_accessor_name {
            let _ = writeln!(out, "set(NVE_CATALOG_DIRECT_HOST_{up}_CORE_ACCESSOR \"{acc}\")");
        }
        let os_list: Vec<String> = dh.os_bindings.keys().cloned().collect();
        push_set_list(&mut out, &format!("NVE_CATALOG_DIRECT_HOST_{up}_OS_LIST"), &os_list);
        for (os, b) in &dh.os_bindings {
            let os_up = os.to_ascii_uppercase();
            let p = format!("NVE_CATALOG_DIRECT_HOST_{up}_{os_up}");
            let _ = writeln!(out, "set({p}_SUBDIR \"{}\")", cmake_escape(&b.subdir));
            let _ = writeln!(out, "set({p}_GUARD_TARGET \"{}\")", cmake_escape(&b.guard_target));
            let _ = writeln!(out, "set({p}_TARGET \"{}\")", cmake_escape(&b.target));
            push_set_list(&mut out, &format!("{p}_RAW_TARGETS"), &b.raw_targets);
            let _ = writeln!(out, "set({p}_INCLUDE \"{}\")", cmake_escape(&b.include));
            let _ = writeln!(out, "set({p}_MEMBERS \"{}\")", cmake_escape(&b.members));
            let _ = writeln!(out, "set({p}_SET_SINK \"{}\")", cmake_escape(&b.set_sink));
            let _ = writeln!(out, "set({p}_REGISTER \"{}\")", cmake_escape(&b.register));
            let _ = writeln!(out, "set({p}_ACTIVATE \"{}\")", cmake_escape(&b.activate));
            let _ = writeln!(out, "set({p}_UNREGISTER \"{}\")", cmake_escape(&b.unregister));
            let _ = writeln!(out, "set({p}_CORE_ACCESSOR_TYPE \"{}\")", cmake_escape(&b.core_accessor_type));
            let _ = writeln!(out, "set({p}_CORE_ACCESSOR_EXPR \"{}\")", cmake_escape(&b.core_accessor_expr));
            let _ = writeln!(out, "set({p}_APPLE_HOST_ONLY {})", if b.apple_host_only { 1 } else { 0 });
        }
    }

    // === Section 2: component_plugin ===
    out.push_str("\n# =============================================================================\n");
    out.push_str("# Section 2: component_plugin\n");
    out.push_str("# =============================================================================\n\n");

    let comp_mods: Vec<String> = catalog.component_plugins.iter().map(|c| c.snake.clone()).collect();
    push_set_list(&mut out, "NVE_CATALOG_COMPONENT_PLUGINS", &comp_mods);

    let mut all_optional: Vec<String> = Vec::new();
    for m in opt_direct.iter().chain(
        catalog
            .component_plugins
            .iter()
            .filter(|c| c.optional)
            .map(|c| &c.snake),
    ) {
        if !all_optional.contains(m) {
            all_optional.push(m.clone());
        }
    }
    all_optional.sort();
    push_set_list(&mut out, "NVE_CATALOG_OPTIONAL_MODULES", &all_optional);

    for comp in &catalog.component_plugins {
        let up = comp.snake.to_ascii_uppercase();
        out.push('\n');
        let _ = writeln!(out, "# component_plugin: {} ({})", comp.snake, comp.cap_dir);
        let backend_list: Vec<String> = comp.backends.keys().cloned().collect();
        push_set_list(&mut out, &format!("NVE_CATALOG_COMPONENT_{up}_BACKENDS"), &backend_list);
        for (backend, b) in &comp.backends {
            let b_up = backend.to_ascii_uppercase();
            let p = format!("NVE_CATALOG_COMPONENT_{up}_{b_up}");
            let _ = writeln!(out, "set({p}_SUBDIR \"{}\")", cmake_escape(&b.subdir));
            let _ = writeln!(out, "set({p}_TARGET \"{}\")", cmake_escape(&b.target));
            push_set_list(&mut out, &format!("{p}_RAW_TARGETS"), &b.raw_targets);
            let _ = writeln!(out, "set({p}_HEADER \"{}\")", cmake_escape(&b.header));
            let _ = writeln!(out, "set({p}_OBJC {})", if b.objc { 1 } else { 0 });
            let _ = writeln!(out, "set({p}_FACTORY \"{}\")", cmake_escape(&b.factory));
            let _ = writeln!(
                out,
                "set({p}_DIRECT_HOST_ARG \"{}\")",
                cmake_escape(b.direct_host_arg.as_deref().unwrap_or(""))
            );
        }
    }

    Ok(GeneratedFile {
        relative_path: CMAKE_CATALOG_PATH.to_owned(),
        content: out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_two_part_catalog_and_emits_cmake() {
        let root = std::env::temp_dir().join(format!("nve_mod_catalog_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write_mod = |cap: &str, toml_body: &str| {
            let dir = root.join(MODULES_DIR).join(cap);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("Cargo.toml"), toml_body).unwrap();
        };
        write_mod(
            "secure-store",
            "[package]\nname = \"nve-secure-store\"\n\n\
             [package.metadata.nve.direct_host]\n\
             os_spec = true\ndefault_os_link = true\napple_os_target = true\nrouting = \"pure_os\"\n",
        );
        write_mod(
            "camera",
            "[package]\nname = \"nve-camera\"\n\n\
             [package.metadata.nve.direct_host]\n\
             optional = true\ncore_accessor_name = \"camera_core\"\n\
             [package.metadata.nve.direct_host.apple]\n\
             subdir = \"camera\"\nguard_target = \"nve_camera_cxx\"\ntarget = \"nve::camera_apple_core\"\n\
             raw_targets = [\"nve_camera_apple_core\"]\ninclude = \"\\\"NveAppleCameraHost.hpp\\\"\"\n\
             core_accessor_type = \"NveCameraAppleCore*\"\ncore_accessor_expr = \"camera_reg_.core()\"\n\n\
             [package.metadata.nve.component]\noptional = true\n\
             [package.metadata.nve.component.apple]\n\
             subdir = \"camera/apple\"\ntarget = \"nve::camera_apple\"\nraw_targets = [\"nve_camera_apple\"]\n\
             header = \"\\\"NveAppleCamera.h\\\"\"\nobjc = true\n\
             factory = \"nve::apple::make_camera_table_plugin\"\ndirect_host_arg = \"camera_core\"\n",
        );
        let catalog = discover_module_catalog_in(&[root.as_path()]).expect("discover");
        assert_eq!(catalog.direct_hosts.len(), 2);
        assert_eq!(catalog.component_plugins.len(), 1);
        let file = generate_cmake_module_catalog(&catalog).expect("emit");
        assert_eq!(file.relative_path, CMAKE_CATALOG_PATH);
        assert!(file.content.contains("Section 1: direct_host"));
        assert!(file.content.contains("Section 2: component_plugin"));
        assert!(file.content.contains("NVE_CATALOG_ROUTING_PURE_OS secure_store"));
        assert!(file.content.contains("NVE_CATALOG_COMPONENT_CAMERA_APPLE_DIRECT_HOST_ARG \"camera_core\""));
        let _ = std::fs::remove_dir_all(&root);
    }
}
