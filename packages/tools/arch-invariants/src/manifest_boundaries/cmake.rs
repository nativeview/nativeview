//! CMake (`CMakeLists.txt` and `*.cmake`) command parser and boundary extractors for
//! `[INV:module-and-host-boundaries]`.

use std::collections::BTreeSet;

use crate::line_at;

use super::baseline::CORE_CMAKE_NV_TARGETS;
use super::parsers::{manifest_dir, resolve_manifest_path, HostLibraryTarget, ManifestRef};

/// Parsed CMake command invocation `(start_line, lowercase_name, args)`.
#[derive(Debug)]
pub struct CmakeCommand {
    pub line: usize,
    pub name: String,
    pub args: Vec<String>,
}

/// Skips a CMake line comment (`#...`) or bracket comment (`#[[...]]`, `#[=[...]=]`).
fn skip_cmake_comment(bytes: &[u8], i: &mut usize, line: &mut usize) {
    if bytes.get(*i + 1) == Some(&b'[') {
        let mut eq = 0usize;
        while bytes.get(*i + 2 + eq) == Some(&b'=') {
            eq += 1;
        }
        if bytes.get(*i + 2 + eq) == Some(&b'[') {
            *i += 3 + eq;
            while *i < bytes.len() {
                if bytes[*i] == b']'
                    && bytes.len() >= *i + 2 + eq
                    && bytes[*i + 1..*i + 1 + eq].iter().all(|&b| b == b'=')
                    && bytes[*i + 1 + eq] == b']'
                {
                    *i += 2 + eq;
                    return;
                }
                if bytes[*i] == b'\n' {
                    *line += 1;
                }
                *i += 1;
            }
            return;
        }
    }
    while *i < bytes.len() && bytes[*i] != b'\n' {
        *i += 1;
    }
}

/// Parses CMake commands, stripping `#` line comments and `#[[...]]` / `#[=[...]=]` bracket
/// comments both at top level and inside command argument lists.
pub fn parse_cmake_commands(raw: &str) -> Vec<CmakeCommand> {
    let bytes = raw.as_bytes();
    let mut cmds = Vec::new();
    let mut i = 0usize;
    let mut line = 1usize;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\n' {
            line += 1;
            i += 1;
        } else if b == b'#' {
            skip_cmake_comment(bytes, &mut i, &mut line);
        } else if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            let cmd_line = line;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            // CMake command names are case-insensitive; `CmakeCommand::name` owns the canonical form.
            #[expect(clippy::disallowed_methods, reason = "owned canonical lowercase CMake command name")]
            let name = raw[start..i].to_ascii_lowercase();
            while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'(' {
                i += 1;
                let args = parse_cmake_args(raw, &mut i, &mut line);
                cmds.push(CmakeCommand { line: cmd_line, name, args });
            }
        } else {
            i += 1;
        }
    }
    cmds
}

fn parse_cmake_args(raw: &str, i: &mut usize, line: &mut usize) -> Vec<String> {
    let bytes = raw.as_bytes();
    let mut args = Vec::new();
    let mut depth = 1usize;
    while *i < bytes.len() && depth > 0 {
        let b = bytes[*i];
        if b == b'\n' {
            *line += 1;
            *i += 1;
        } else if b.is_ascii_whitespace() {
            *i += 1;
        } else if b == b'#' {
            skip_cmake_comment(bytes, i, line);
        } else if b == b')' {
            depth -= 1;
            *i += 1;
        } else if b == b'(' {
            depth += 1;
            *i += 1;
        } else if b == b'"' {
            *i += 1;
            let mut val = String::new();
            while *i < bytes.len() && bytes[*i] != b'"' {
                if bytes[*i] == b'\\' && *i + 1 < bytes.len() {
                    *i += 1;
                    val.push(bytes[*i] as char);
                    *i += 1;
                    continue;
                }
                if bytes[*i] == b'\n' {
                    *line += 1;
                }
                val.push(bytes[*i] as char);
                *i += 1;
            }
            if *i < bytes.len() {
                *i += 1;
            }
            args.push(val);
        } else {
            let start = *i;
            while *i < bytes.len()
                && !bytes[*i].is_ascii_whitespace()
                && !matches!(bytes[*i], b'(' | b')' | b'#')
            {
                *i += 1;
            }
            args.push(raw[start..*i].to_string());
        }
    }
    args
}

fn split_top_level(s: &str, sep: u8) -> Vec<&str> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'$' && bytes.get(i + 1) == Some(&b'<') {
            depth += 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'>' && depth > 0 {
            depth -= 1;
        } else if bytes[i] == sep && depth == 0 {
            out.push(&s[start..i]);
            start = i + 1;
        }
        i += 1;
    }
    out.push(&s[start..]);
    out
}

/// Unwraps nested CMake generator expressions (`$<LINK_ONLY:nv::svg_cxx>`,
/// `$<$<BOOL:ON>:nv::camera_apple>`, `$<IF:cond,a,b>`) and splits `;`-separated CMake lists.
pub(super) fn unwrap_cmake_genex_tokens(arg: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut stack = vec![arg.trim()];
    while let Some(cur) = stack.pop() {
        if cur.is_empty() {
            continue;
        }
        let parts = split_top_level(cur, b';');
        if parts.len() > 1 {
            for p in parts.into_iter().rev() {
                stack.push(p.trim());
            }
            continue;
        }
        if let Some(inner) = cur.strip_prefix("$<").and_then(|s| s.strip_suffix('>')) {
            let bytes = inner.as_bytes();
            let mut depth = 0usize;
            let mut colon = None;
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i] == b'$' && bytes.get(i + 1) == Some(&b'<') {
                    depth += 1;
                    i += 2;
                    continue;
                }
                if bytes[i] == b'>' && depth > 0 {
                    depth -= 1;
                } else if bytes[i] == b':' && depth == 0 {
                    colon = Some(i);
                    break;
                }
                i += 1;
            }
            if let Some(pos) = colon {
                let op = &inner[..pos];
                let payload = &inner[pos + 1..];
                if op == "IF" {
                    for branch in split_top_level(payload, b',').into_iter().skip(1).rev() {
                        stack.push(branch.trim());
                    }
                } else {
                    stack.push(payload.trim());
                }
                continue;
            }
        }
        out.push(cur);
    }
    out
}

/// Dynamically discovers CMake target names declared inside `packages/modules/**` manifests.
pub fn extract_cmake_declared_module_targets(raw: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for cmd in parse_cmake_commands(raw) {
        match cmd.name.as_str() {
            "add_library" => {
                if let Some(name) = cmd.args.first()
                    && !name.contains('$')
                    && !name.starts_with("nv_test_")
                    && !name.starts_with("nv_mock_")
                {
                    out.insert(name.clone());
                }
            }
            "nv_define_os_module" | "nv_define_cxx_abi_target" | "nv_define_apple_view_module" => {
                if let Some(pos) = cmd.args.iter().position(|a| a == "NAME")
                    && let Some(name) = cmd.args.get(pos + 1)
                    && !name.contains('$')
                {
                    for suffix in ["cxx", "win", "linux", "gtk", "qt", "apple"] {
                        out.insert(format!("nv_{name}_{suffix}"));
                        out.insert(format!("nv::{name}_{suffix}"));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn is_core_unaliased_target(tok: &str) -> bool {
    let Some(rest) = tok.strip_prefix("nv_") else {
        return false;
    };
    CORE_CMAKE_NV_TARGETS
        .iter()
        .any(|c| c.strip_prefix("nv::") == Some(rest))
}

fn is_cmake_module_wiring_helper(name: &str) -> bool {
    (name.starts_with("nv_link_") && name.ends_with("_os_modules"))
        || matches!(
            name,
            "nv_link_app_scene_module"
                | "nv_configure_host_modules"
                | "nv_add_apple_os_modules"
                | "nv_add_os_module_specs"
                | "nv_add_apple_optional_modules"
                | "_nv_link_os_module_leaves"
                | "_nv_ensure_apple_opt_module"
        )
}

pub fn extract_cmake_path_refs(manifest: &str, raw: &str) -> Vec<ManifestRef> {
    let base = manifest_dir(manifest);
    let mut out = Vec::new();
    for cmd in parse_cmake_commands(raw) {
        if cmd.name == "message" {
            continue;
        }
        for arg in &cmd.args {
            for tok in unwrap_cmake_genex_tokens(arg) {
                if let Some(target) = resolve_manifest_path(base, tok) {
                    out.push(ManifestRef {
                        line: cmd.line,
                        target,
                        is_private: false,
                        snippet: line_at(raw, cmd.line).trim().to_string(),
                    });
                }
            }
        }
    }
    out
}

pub fn extract_cmake_backend_module_refs(
    manifest: &str,
    raw: &str,
    known_cmake_module_targets: &BTreeSet<String>,
) -> Vec<ManifestRef> {
    let base = manifest_dir(manifest);
    let cmds = parse_cmake_commands(raw);
    let local_targets: BTreeSet<&str> = cmds
        .iter()
        .filter(|c| c.name == "add_library" && !c.args[1..].iter().any(|a| a == "IMPORTED"))
        .filter_map(|c| c.args.first().map(String::as_str))
        .collect();

    let mut out = Vec::new();
    for cmd in &cmds {
        if cmd.name == "message" {
            continue;
        }
        if cmd.name == "target_link_libraries" {
            let Some(linked_target) = cmd.args.first() else {
                continue;
            };
            let is_test_target =
                linked_target.ends_with("_test") || linked_target.ends_with("_tests");
            let mut is_private = false;
            for arg in cmd.args.iter().skip(1) {
                match arg.as_str() {
                    "PRIVATE" => {
                        is_private = true;
                        continue;
                    }
                    "PUBLIC" | "INTERFACE" => {
                        is_private = false;
                        continue;
                    }
                    _ => {}
                }
                for tok in unwrap_cmake_genex_tokens(arg) {
                    let is_nv_alias = tok.starts_with("nv::");
                    let is_nv_bare = tok.starts_with("nv_");
                    let is_known_mod = known_cmake_module_targets.contains(tok);
                    if !is_nv_alias && !is_nv_bare && !is_known_mod {
                        continue;
                    }
                    let allowed = if is_nv_alias {
                        CORE_CMAKE_NV_TARGETS.contains(&tok)
                            || tok.starts_with("nv::backend_")
                            || (is_test_target && tok.ends_with("_fixture"))
                            || (local_targets.contains(tok) && !is_known_mod)
                    } else if is_nv_bare {
                        is_core_unaliased_target(tok)
                            || tok.starts_with("nv_backend_")
                            || tok.starts_with("nv_test_")
                            || tok.starts_with("nv_mock_")
                            || (is_test_target && tok.ends_with("_fixture"))
                            || (local_targets.contains(tok) && !is_known_mod)
                    } else {
                        is_test_target && tok.ends_with("_fixture")
                    };
                    if !allowed {
                        out.push(ManifestRef {
                            line: cmd.line,
                            target: tok.to_string(),
                            is_private,
                            snippet: line_at(raw, cmd.line).trim().to_string(),
                        });
                    }
                }
            }
            // Do NOT `continue;`: fall through so direct library paths like
            // `"../../modules/camera/libcam.a"` in `target_link_libraries` are also caught.
        }
        if is_cmake_module_wiring_helper(&cmd.name) {
            out.push(ManifestRef {
                line: cmd.line,
                target: cmd.name.clone(),
                is_private: false,
                snippet: line_at(raw, cmd.line).trim().to_string(),
            });
            continue;
        }
        for arg in &cmd.args {
            for tok in unwrap_cmake_genex_tokens(arg) {
                if let Some(target) = resolve_manifest_path(base, tok)
                    && target.starts_with("packages/modules/")
                {
                    out.push(ManifestRef {
                        line: cmd.line,
                        target,
                        is_private: false,
                        snippet: line_at(raw, cmd.line).trim().to_string(),
                    });
                }
            }
        }
    }
    out
}

pub fn extract_cmake_host_library_targets(raw: &str) -> Vec<HostLibraryTarget> {
    let mut out = Vec::new();
    for cmd in parse_cmake_commands(raw) {
        if cmd.name != "add_library" {
            continue;
        }
        let Some(name) = cmd.args.first() else { continue };
        let rest = &cmd.args[1..];
        // Object targets only compile sources. They produce no linkable SDK artifact.
        if rest.first().is_some_and(|kind| kind == "OBJECT") {
            continue;
        }
        if rest.iter().any(|a| matches!(a.as_str(), "IMPORTED" | "ALIAS")) {
            continue;
        }
        let is_test_fixture = name.starts_with("nv_test_")
            || name.starts_with("nv_mock_")
            || rest.iter().any(|a| a.starts_with("tests/") || a.contains("/tests/"));
        if is_test_fixture {
            continue;
        }
        out.push(HostLibraryTarget {
            line: cmd.line,
            name: name.clone(),
            snippet: line_at(raw, cmd.line).trim().to_string(),
        });
    }
    out
}
