//! CMake (`CMakeLists.txt` and `*.cmake`) command parser and boundary extractors for
//! `[INV:module-and-host-boundaries]`.

use super::baseline::CORE_CMAKE_NVE_TARGETS;
use super::parsers::{line_text, manifest_dir, resolve_manifest_path, HostLibraryTarget, ManifestRef};

/// Parsed CMake command invocation `(start_line, lowercase_name, args)`.
#[derive(Debug)]
pub struct CmakeCommand {
    pub line: usize,
    pub name: String,
    pub args: Vec<String>,
}

/// Parses CMake commands, stripping `#` line comments and `#[[...]]` bracket comments.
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
            if bytes[i..].starts_with(b"#[[") {
                i += 3;
                while i + 1 < bytes.len() && !(bytes[i] == b']' && bytes[i + 1] == b']') {
                    if bytes[i] == b'\n' {
                        line += 1;
                    }
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            } else {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
        } else if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            let cmd_line = line;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let mut name = raw[start..i].to_string();
            name.make_ascii_lowercase();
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
            while *i < bytes.len() && bytes[*i] != b'\n' {
                *i += 1;
            }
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

pub fn extract_cmake_path_refs(manifest: &str, raw: &str) -> Vec<ManifestRef> {
    let base = manifest_dir(manifest);
    let mut out = Vec::new();
    for cmd in parse_cmake_commands(raw) {
        if cmd.name == "message" {
            continue;
        }
        for arg in &cmd.args {
            if let Some(target) = resolve_manifest_path(base, arg) {
                out.push(ManifestRef {
                    line: cmd.line,
                    target,
                    is_private: false,
                    snippet: line_text(raw, cmd.line),
                });
            }
        }
    }
    out
}

pub fn extract_cmake_backend_module_refs(manifest: &str, raw: &str) -> Vec<ManifestRef> {
    let base = manifest_dir(manifest);
    let mut out = Vec::new();
    for cmd in parse_cmake_commands(raw) {
        if cmd.name == "message" {
            continue;
        }
        if cmd.name == "target_link_libraries" {
            let Some(linked_target) = cmd.args.first() else { continue };
            let is_test_target = linked_target.ends_with("_test") || linked_target.ends_with("_tests");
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
                if arg.starts_with("nve::") {
                    if CORE_CMAKE_NVE_TARGETS.contains(&arg.as_str())
                        || arg.starts_with("nve::backend_")
                        || (is_test_target && arg.ends_with("_fixture"))
                    {
                        continue;
                    }
                    out.push(ManifestRef {
                        line: cmd.line,
                        target: arg.clone(),
                        is_private,
                        snippet: line_text(raw, cmd.line),
                    });
                }
            }
            continue;
        }
        if (cmd.name.starts_with("nve_link_") && cmd.name.ends_with("_os_modules"))
            || cmd.name == "nve_link_app_scene_module"
            || cmd.name == "nve_configure_host_modules"
        {
            out.push(ManifestRef {
                line: cmd.line,
                target: cmd.name.clone(),
                is_private: false,
                snippet: line_text(raw, cmd.line),
            });
            continue;
        }
        for arg in &cmd.args {
            if let Some(target) = resolve_manifest_path(base, arg)
                && target.starts_with("packages/modules/")
            {
                out.push(ManifestRef {
                    line: cmd.line,
                    target,
                    is_private: false,
                    snippet: line_text(raw, cmd.line),
                });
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
        if rest.iter().any(|a| matches!(a.as_str(), "IMPORTED" | "ALIAS")) {
            continue;
        }
        let is_test_fixture = name.starts_with("nve_test_")
            || name.starts_with("nve_mock_")
            || rest.iter().any(|a| a.starts_with("tests/") || a.contains("/tests/"));
        if is_test_fixture {
            continue;
        }
        out.push(HostLibraryTarget {
            line: cmd.line,
            name: name.clone(),
            snippet: line_text(raw, cmd.line),
        });
    }
    out
}
