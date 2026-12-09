//! Auto-generates `nativeview-abi-codegen`'s capability-module table and flat-op codec registry
//! (`src/module.rs`) from
//! `packages/modules/*/Cargo.toml` (`[package.metadata.nativeview]`: `tables`, `codecs`,
//! `swift_target`/`swift_tables_target`, `java_package`).
//!
//! Compile-time vs `--out` overlay semantics:
//!   - `TableDesc` and `FlatOpStreamDesc` are Rust `const` values evaluated by `rustc` when
//!     compiling `nativeview-abi-codegen`. Therefore `REGISTERED_MODULE_TABLES` and `REGISTERED_FLAT_OP_CODECS`
//!     are discovered here at build time from this checkout's `packages/modules/*/Cargo.toml`
//!     (re-run automatically via `cargo:rerun-if-changed`).
//!   - Adding `[package.metadata.nativeview.{tables,codecs}]` to a module without linking its crate in
//!     `packages/tools/abi-codegen/Cargo.toml` fails this build script immediately with the exact fix.
//!   - Source-parsed metadata (`src/spec.rs` Direct-FFI specs and CMake catalog metadata) is
//!     discovered dynamically at `nv codegen abi` runtime so `--out <dir>` overlays work on
//!     scaffolded workspaces without recompiling `nativeview-abi-codegen`.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn to_pascal(kebab: &str) -> String {
    let mut out = String::with_capacity(kebab.len());
    for part in kebab.split(['-', '_', '/']) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

fn opt_str<'a>(tbl: &'a toml::Table, key: &str, path: &Path) -> Result<Option<&'a str>, String> {
    match tbl.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_str()
            .map(Some)
            .ok_or_else(|| format!("{}: `[package.metadata.nativeview].{key}` must be a string", path.display())),
    }
}

fn str_list(tbl: &toml::Table, key: &str, path: &Path) -> Result<Vec<String>, String> {
    let Some(val) = tbl.get(key) else {
        return Ok(Vec::new());
    };
    let arr = val
        .as_array()
        .ok_or_else(|| format!("{}: `[package.metadata.nativeview].{key}` must be an array of strings", path.display()))?;
    arr.iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{}: `[package.metadata.nativeview].{key}` entries must be strings", path.display()))
        })
        .collect()
}

fn main() -> Result<(), String> {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=../../modules");

    let cli_manifest = std::fs::read_to_string("Cargo.toml")
        .map_err(|e| format!("read packages/tools/abi-codegen/Cargo.toml: {e}"))?;
    let cli_toml: toml::Table = cli_manifest
        .parse()
        .map_err(|e| format!("parse packages/tools/abi-codegen/Cargo.toml: {e}"))?;
    let linked_deps: BTreeSet<String> = cli_toml
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .map(|t| t.keys().cloned().collect())
        .unwrap_or_default();

    let modules_dir = Path::new("../../modules");
    let mut top_dirs: Vec<PathBuf> = std::fs::read_dir(modules_dir)
        .map_err(|e| format!("read packages/modules: {e}"))?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.is_dir())
        .collect();
    top_dirs.sort();

    let mut crate_dirs: Vec<(String, PathBuf)> = Vec::new();
    for dir in &top_dirs {
        let Some(cap_dir) = dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        println!("cargo:rerun-if-changed=../../modules/{cap_dir}");
        if dir.join("Cargo.toml").is_file() {
            crate_dirs.push((cap_dir.to_owned(), dir.clone()));
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut sub_dirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.is_dir())
            .collect();
        sub_dirs.sort();
        for sub in sub_dirs {
            let Some(sub_name) = sub.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if sub_name.starts_with('.')
                || matches!(
                    sub_name,
                    "src"
                        | "tests"
                        | "benches"
                        | "docs"
                        | "cxx"
                        | "include"
                        | "ts"
                        | "js"
                        | "dart"
                        | "target"
                        | "node_modules"
                        | "third_party"
                        | "fixtures"
                        | "assets"
                )
            {
                continue;
            }
            println!("cargo:rerun-if-changed=../../modules/{cap_dir}/{sub_name}");
            if sub.join("Cargo.toml").is_file() {
                crate_dirs.push((format!("{cap_dir}/{sub_name}"), sub));
            }
        }
    }

    let mut module_entries = String::new();
    let mut all_codecs = String::new();
    let mut shared_value_set_entries = String::new();
    let mut c_abi_entries = String::new();

    for (cap_dir, dir) in &crate_dirs {
        let cap_dir = cap_dir.as_str();
        let manifest_path = dir.join("Cargo.toml");
        println!("cargo:rerun-if-changed=../../modules/{cap_dir}/Cargo.toml");

        let text = std::fs::read_to_string(&manifest_path)
            .map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
        let parsed: toml::Table = text
            .parse()
            .map_err(|e| format!("parse {}: {e}", manifest_path.display()))?;
        let Some(pkg_name) = parsed
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(toml::Value::as_str)
        else {
            continue;
        };
        let Some(nv_val) = parsed
            .get("package")
            .and_then(|p| p.get("metadata"))
            .and_then(|m| m.get("nativeview"))
        else {
            continue;
        };
        let nv = nv_val
            .as_table()
            .ok_or_else(|| format!("{}: `[package.metadata.nativeview]` must be a table", manifest_path.display()))?;

        let tables = str_list(nv, "tables", &manifest_path)?;
        let codecs = str_list(nv, "codecs", &manifest_path)?;
        let shared_value_sets = str_list(nv, "shared_value_sets", &manifest_path)?;
        let c_abi_headers: Vec<(String, String)> = match nv.get("c_abi_headers") {
            None => Vec::new(),
            Some(v) => {
                let tbl = v.as_table().ok_or_else(|| {
                    format!("{}: `[package.metadata.nativeview].c_abi_headers` must be a table", manifest_path.display())
                })?;
                let mut pairs = Vec::with_capacity(tbl.len());
                for (k, val) in tbl {
                    let desc = val.as_str().ok_or_else(|| {
                        format!("{}: `[package.metadata.nativeview.c_abi_headers].{k}` must be a string", manifest_path.display())
                    })?;
                    pairs.push((k.clone(), desc.to_owned()));
                }
                pairs.sort();
                pairs
            }
        };
        let swift_tables_target_explicit = opt_str(nv, "swift_tables_target", &manifest_path)?;
        let swift_target = opt_str(nv, "swift_target", &manifest_path)?;
        let java_package = opt_str(nv, "java_package", &manifest_path)?;
        let c_abi_include_dir = opt_str(nv, "c_abi_include_dir", &manifest_path)?;
        let _ = opt_str(nv, "host_module", &manifest_path)?;
        for sub in ["direct_host", "component", "c_abi_headers"] {
            if let Some(v) = nv.get(sub)
                && !v.is_table()
            {
                return Err(format!("{}: `[package.metadata.nativeview].{sub}` must be a table", manifest_path.display()));
            }
        }
        if tables.is_empty() && codecs.is_empty() && shared_value_sets.is_empty() && c_abi_headers.is_empty() {
            continue;
        }

        if !linked_deps.contains(pkg_name) {
            return Err(format!(
                "packages/modules/{cap_dir}/Cargo.toml declares [package.metadata.nativeview].tables/codecs/shared_value_sets, \
                 but `{pkg_name}` is missing from packages/tools/abi-codegen/Cargo.toml [dependencies]. \
                 Add `{pkg_name} = {{ workspace = true }}` to packages/tools/abi-codegen/Cargo.toml."
            ));
        }

        let crate_ident = pkg_name.replace('-', "_");
        let stem = cap_dir.replace(['-', '/'], "_");
        let pascal = to_pascal(cap_dir);
        let swift_tables_target = swift_tables_target_explicit.or(swift_target);

        let swift_lit = match swift_tables_target {
            Some(t) => format!("Some({t:?})"),
            None => "None".to_owned(),
        };
        let java_lit = match java_package {
            Some(p) => format!("Some({p:?})"),
            None => "None".to_owned(),
        };
        let c_abi_inc_lit = match c_abi_include_dir {
            Some(d) => format!("Some({d:?})"),
            None => "None".to_owned(),
        };

        if !tables.is_empty() {
            let mut desc_refs = String::new();
            for ty in &tables {
                let expr = format!("&<{crate_ident}::{ty} as nativeview_store::NvTable>::DESC");
                let _ = writeln!(desc_refs, "            {expr},");
            }
            let _ = write!(
                module_entries,
                "    RegisteredModuleTables {{\n\
                 \x20       cap_dir: {cap_dir:?},\n\
                 \x20       stem: {stem:?},\n\
                 \x20       pascal: {pascal:?},\n\
                 \x20       swift_tables_target: {swift_lit},\n\
                 \x20       java_package: {java_lit},\n\
                 \x20       tables: &[\n\
                 {desc_refs}\
                 \x20       ],\n\
                 \x20   }},\n"
            );
        }

        if !shared_value_sets.is_empty() {
            let mut set_refs = String::new();
            for ty in &shared_value_sets {
                let expr = format!("&{crate_ident}::{ty}::VALUE_SET");
                let _ = writeln!(set_refs, "            {expr},");
            }
            let _ = write!(
                shared_value_set_entries,
                "    RegisteredSharedValueSets {{\n\
                 \x20       cap_dir: {cap_dir:?},\n\
                 \x20       stem: {stem:?},\n\
                 \x20       pascal: {pascal:?},\n\
                 \x20       swift_target: {swift_lit},\n\
                 \x20       java_package: {java_lit},\n\
                 \x20       sets: &[\n\
                 {set_refs}\
                 \x20       ],\n\
                 \x20   }},\n"
            );
        }

        for codec in &codecs {
            let label = format!("{cap_dir}::{codec}");
            let _ = write!(
                all_codecs,
                "    RegisteredFlatOpCodec {{\n\
                 \x20       label: {label:?},\n\
                 \x20       cap_dir: {cap_dir:?},\n\
                 \x20       swift_target: {swift_lit},\n\
                 \x20       java_package: {java_lit},\n\
                 \x20       desc: &{crate_ident}::{codec},\n\
                 \x20   }},\n"
            );
        }

        for (header_stem, desc_path) in &c_abi_headers {
            let header_pascal = to_pascal(header_stem);
            let _ = write!(
                c_abi_entries,
                "    RegisteredModuleCAbi {{\n\
                 \x20       cap_dir: {cap_dir:?},\n\
                 \x20       mod_stem: {stem:?},\n\
                 \x20       c_abi_include_dir: {c_abi_inc_lit},\n\
                 \x20       header_stem: {header_stem:?},\n\
                 \x20       header_pascal: {header_pascal:?},\n\
                 \x20       java_package: {java_lit},\n\
                 \x20       desc: &{crate_ident}::{desc_path},\n\
                 \x20   }},\n"
            );
        }
    }

    let out = format!(
        "// @generated by packages/tools/abi-codegen/build.rs from packages/modules/*/Cargo.toml. DO NOT EDIT.\n\
         pub(crate) struct RegisteredModuleTables {{\n\
         \x20   pub cap_dir: &'static str,\n\
         \x20   pub stem: &'static str,\n\
         \x20   pub pascal: &'static str,\n\
         \x20   pub swift_tables_target: Option<&'static str>,\n\
         \x20   pub java_package: Option<&'static str>,\n\
         \x20   pub tables: &'static [&'static nativeview_store::TableDesc],\n\
         }}\n\n\
         pub(crate) struct RegisteredSharedValueSets {{\n\
         \x20   pub cap_dir: &'static str,\n\
         \x20   pub stem: &'static str,\n\
         \x20   pub pascal: &'static str,\n\
         \x20   pub swift_target: Option<&'static str>,\n\
         \x20   pub java_package: Option<&'static str>,\n\
         \x20   pub sets: &'static [&'static nativeview_abi::table::ValueSetDesc],\n\
         }}\n\n\
         pub(crate) struct RegisteredFlatOpCodec {{\n\
         \x20   pub label: &'static str,\n\
         \x20   pub cap_dir: &'static str,\n\
         \x20   pub swift_target: Option<&'static str>,\n\
         \x20   pub java_package: Option<&'static str>,\n\
         \x20   pub desc: &'static nativeview_codegen::FlatOpStreamDesc,\n\
         }}\n\n\
         pub(crate) struct RegisteredModuleCAbi {{\n\
         \x20   pub cap_dir: &'static str,\n\
         \x20   pub mod_stem: &'static str,\n\
         \x20   pub c_abi_include_dir: Option<&'static str>,\n\
         \x20   pub header_stem: &'static str,\n\
         \x20   pub header_pascal: &'static str,\n\
         \x20   pub java_package: Option<&'static str>,\n\
         \x20   pub desc: &'static nativeview_abi::schema::AbiFileDescriptor,\n\
         }}\n\n\
         pub(crate) const REGISTERED_MODULE_TABLES: &[RegisteredModuleTables] = &[\n\
         {module_entries}\
         ];\n\n\
         pub(crate) const REGISTERED_SHARED_VALUE_SETS: &[RegisteredSharedValueSets] = &[\n\
         {shared_value_set_entries}\
         ];\n\n\
         pub(crate) const REGISTERED_FLAT_OP_CODECS: &[RegisteredFlatOpCodec] = &[\n\
         {all_codecs}\
         ];\n\n\
         pub(crate) const REGISTERED_MODULE_C_ABI: &[RegisteredModuleCAbi] = &[\n\
         {c_abi_entries}\
         ];\n"
    );

    let out_dir = std::env::var("OUT_DIR").map_err(|e| format!("OUT_DIR: {e}"))?;
    let dest = PathBuf::from(out_dir).join("module_registry.generated.rs");
    std::fs::write(&dest, out).map_err(|e| format!("write {}: {e}", dest.display()))?;
    Ok(())
}
