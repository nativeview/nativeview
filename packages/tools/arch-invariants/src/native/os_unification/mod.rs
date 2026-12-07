//! Mechanical `[INV:os-module-single-source]` guard enforcing project-wide OS unification across
//! `packages/modules/*`:
//!
//! 1. Pure-OS modules (`secure-store`, `haptics`) MUST NOT contain `gtk/` or `qt/` leaves.
//! 2. Toolkit leaves (`packages/modules/*/{gtk,qt}/`) MUST NOT contain `#if defined(__APPLE__)` /
//!    `#if defined(_WIN32)` branches or Apple/Win32 OS-API re-implementations.
//! 3. Workspace Rust sources (`packages/`, `hosts/`, `examples/`, excluding `arch-invariants`)
//!    MUST NOT contain raw `objc_msgSend` / Objective-C runtime FFI (`packages/modules/*/src/`
//!    uses canonical ARC `.m` cores compiled via `cc` in `build.rs`; backend/host Rust code uses
//!    the typed `objc2` crate family). Module Rust sources (`packages/modules/*/src/`) also MUST
//!    NOT contain duplicate Win32 `#[link(name = "user32" | "advapi32" | "shell32" | "ole32" | "dwmapi" | "shlwapi")]`
//!    bindings (canonical `.c` cores are compiled via `cc` in `build.rs`).
//! 4. Every Cargo-compiled Apple core (`packages/modules/*/apple/Sources/*Core/*.m` referenced by
//!    that module's `build.rs`) MUST define a `*_RUST_BUILD` macro and rename every Objective-C
//!    `@interface <Class> : <Super>` it defines under that guard before the `@interface` line.

mod apple_namespacing;

use std::collections::BTreeMap;

use proc_macro2::TokenTree;
use syn::visit::Visit;

use crate::{RepoIndex, Violation};

use apple_namespacing::check_apple_core_objc_class_namespacing;

pub(super) const MODULES_PREFIX: &str = "packages/modules/";
const PURE_OS_MODULES: &[&str] = &["secure-store", "haptics"];

const BANNED_TOOLKIT_HEADERS: &[&str] = &[
    "<Security/",
    "<AppKit/",
    "<UIKit/",
    "<Cocoa/",
    "<CoreFoundation/",
    "<windows.h>",
    "<Windows.h>",
    "<wincred.h>",
    "<shellapi.h>",
    "<shlobj.h>",
    "<shobjidl.h>",
    "<shlwapi.h>",
    "<dwmapi.h>",
];

const BANNED_TOOLKIT_OS_APIS: &[&str] = &[
    "NSPasteboard",
    "SecItemCopyMatching",
    "SecItemAdd",
    "SecItemUpdate",
    "SecItemDelete",
    "SecItem",
    "CredReadW",
    "CredWriteW",
    "CredDeleteW",
    "ShellExecuteW",
    "AssocQueryStringW",
    "OpenClipboard",
    "GetClipboardData",
    "SetClipboardData",
    "SHGetKnownFolderPath",
    "IFileDialog",
    "NSOpenPanel",
    "NSSavePanel",
    "NSWorkspace",
    "NSHapticFeedbackManager",
];

const BANNED_WIN32_LINK_LIBS: &[&str] = &[
    "user32", "advapi32", "shell32", "ole32", "dwmapi", "shlwapi",
];

const BANNED_OBJC_FFI_SYMBOLS: &[&str] = &[
    "objc_msgSend",
    "objc_msgSend_stret",
    "objc_msgSend_fpret",
    "objc_getClass",
    "sel_registerName",
    "objc_allocateClassPair",
    "objc_registerClassPair",
    "objc_autoreleasePoolPush",
    "objc_autoreleasePoolPop",
];

/// Enforces `[INV:os-module-single-source]` across the live or overlaid repository index.
pub fn check_os_module_single_source(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut files_by_path: BTreeMap<&str, String> = BTreeMap::new();

    for rel in &idx.tracked {
        if is_workspace_rust_source_for_objc_guard(rel)
            && let Some(content) = idx.read_text_arc(rel)
        {
            let in_mod = is_module_rust_src(rel);
            let tag = if in_mod { "os_unif_rust_mod" } else { "os_unif_rust_other" };
            let hits = crate::source::memo::memo_file_scan(tag, rel, &content, |r, text| {
                let mut local = Vec::new();
                check_rust_no_raw_objc_ffi(r, text, in_mod, &mut local);
                if in_mod {
                    check_module_rust_no_win32_links(r, text, &mut local);
                }
                local
            });
            violations.extend(hits.iter().cloned());
        }

        if !rel.starts_with(MODULES_PREFIX) {
            continue;
        }
        check_pure_os_no_toolkit_dirs(rel, &mut violations);

        if is_toolkit_leaf_source(rel)
            && let Some(content) = idx.read_text_arc(rel)
        {
            let hits = crate::source::memo::memo_file_scan("os_unif_toolkit_leaf", rel, &content, |r, text| {
                let mut local = Vec::new();
                check_toolkit_leaf_no_os_reimpl(r, text, &mut local);
                local
            });
            violations.extend(hits.iter().cloned());
        }

        if (rel.ends_with("/build.rs")
            || is_apple_core_m(rel)
            || is_apple_core_h(rel))
            && let Some(content) = idx.read_text(rel)
        {
            files_by_path.insert(rel.as_str(), content);
        }
    }

    check_apple_core_objc_class_namespacing(&files_by_path, &mut violations);
    violations
}

/// Pure function entry point for synthetic unit tests (no filesystem or git needed).
pub fn check_os_module_single_source_files(files: &[(String, String)]) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut apple_files: BTreeMap<&str, String> = BTreeMap::new();

    for (rel, content) in files {
        if is_workspace_rust_source_for_objc_guard(rel) {
            check_rust_no_raw_objc_ffi(rel, content, is_module_rust_src(rel), &mut violations);
            if is_module_rust_src(rel) {
                check_module_rust_no_win32_links(rel, content, &mut violations);
            }
        }

        if !rel.starts_with(MODULES_PREFIX) {
            continue;
        }
        check_pure_os_no_toolkit_dirs(rel, &mut violations);
        if is_toolkit_leaf_source(rel) {
            check_toolkit_leaf_no_os_reimpl(rel, content, &mut violations);
        }
        if rel.ends_with("/build.rs") || is_apple_core_m(rel) || is_apple_core_h(rel) {
            apple_files.insert(rel.as_str(), content.clone());
        }
    }

    check_apple_core_objc_class_namespacing(&apple_files, &mut violations);
    violations
}

pub(super) fn module_name_and_rest(rel: &str) -> Option<(&str, &str)> {
    let after = rel.strip_prefix(MODULES_PREFIX)?;
    after.split_once('/')
}

fn check_pure_os_no_toolkit_dirs(rel: &str, violations: &mut Vec<Violation>) {
    let Some((module, rest)) = module_name_and_rest(rel) else {
        return;
    };
    if !PURE_OS_MODULES.contains(&module) {
        return;
    }
    if rest.starts_with("gtk/") || rest.starts_with("qt/") {
        let dir = if rest.starts_with("gtk/") { "gtk/" } else { "qt/" };
        violations.push(Violation::new(
            rel,
            0,
            rel,
            format!(
                "[INV:os-module-single-source] Pure-OS module `{module}` must not contain a `{dir}` leaf; use canonical OS leaves (`apple/`, `windows/`, `linux/`, `android/`, `web/`)"
            ),
        ));
    }
}

fn is_toolkit_leaf_source(rel: &str) -> bool {
    let Some((_, rest)) = module_name_and_rest(rel) else {
        return false;
    };
    if !(rest.starts_with("gtk/") || rest.starts_with("qt/")) {
        return false;
    }
    const EXTS: &[&str] = &[".c", ".cc", ".cpp", ".cxx", ".h", ".hh", ".hpp", ".hxx", ".m", ".mm"];
    EXTS.iter().any(|ext| rel.ends_with(ext))
}

fn is_module_rust_src(rel: &str) -> bool {
    let Some((_, rest)) = module_name_and_rest(rel) else {
        return false;
    };
    rest.starts_with("src/") && rel.ends_with(".rs")
}

fn is_workspace_rust_source_for_objc_guard(rel: &str) -> bool {
    rel.ends_with(".rs")
        && (rel.starts_with("packages/")
            || rel.starts_with("hosts/")
            || rel.starts_with("examples/"))
        && !rel.starts_with("packages/tools/arch-invariants/")
}

pub(super) fn is_apple_core_m(rel: &str) -> bool {
    let Some((_, rest)) = module_name_and_rest(rel) else {
        return false;
    };
    rest.starts_with("apple/Sources/") && rest.contains("Core/") && rel.ends_with(".m")
}

fn is_apple_core_h(rel: &str) -> bool {
    let Some((_, rest)) = module_name_and_rest(rel) else {
        return false;
    };
    rest.starts_with("apple/Sources/") && rest.contains("Core/") && rel.ends_with(".h")
}

/// Strips `//` and `/* ... */` comments from C/C++/ObjC source while preserving 1-based line count.
pub(super) fn strip_c_comments_by_line(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_block = false;

    for line in src.lines() {
        let bytes = line.as_bytes();
        let mut clean = String::with_capacity(line.len());
        let mut i = 0;
        let mut in_str = false;
        let mut in_char = false;

        while i < bytes.len() {
            if in_block {
                if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    in_block = false;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            if in_str {
                let ch = line[i..].chars().next().unwrap_or(' ');
                clean.push(ch);
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    let next = line[i + 1..].chars().next().unwrap_or(' ');
                    clean.push(next);
                    i += 1 + next.len_utf8();
                    continue;
                }
                if bytes[i] == b'"' {
                    in_str = false;
                }
                i += ch.len_utf8();
                continue;
            }
            if in_char {
                let ch = line[i..].chars().next().unwrap_or(' ');
                clean.push(ch);
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    let next = line[i + 1..].chars().next().unwrap_or(' ');
                    clean.push(next);
                    i += 1 + next.len_utf8();
                    continue;
                }
                if bytes[i] == b'\'' {
                    in_char = false;
                }
                i += ch.len_utf8();
                continue;
            }
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                break;
            }
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                in_block = true;
                clean.push(' ');
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                in_str = true;
            } else if bytes[i] == b'\'' {
                in_char = true;
            }
            let ch = line[i..].chars().next().unwrap_or(' ');
            clean.push(ch);
            i += ch.len_utf8();
        }
        out.push(clean);
    }

    out
}

fn contains_ident(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs = start + pos;
        let end = abs + needle.len();
        let before_ok = abs == 0 || !is_ident_byte(bytes[abs - 1]);
        let after_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

use nativeview_progress_schema::is_ident_byte;

fn check_toolkit_leaf_no_os_reimpl(rel: &str, content: &str, violations: &mut Vec<Violation>) {
    let raw_lines: Vec<&str> = content.lines().collect();
    for (idx, clean) in strip_c_comments_by_line(content).iter().enumerate() {
        let trimmed = clean.trim();
        let line_no = idx + 1;
        let raw = raw_lines.get(idx).copied().unwrap_or("");

        if let Some(stripped) = trimmed.strip_prefix('#') {
            let after_hash = stripped.trim_start();
            if (after_hash.starts_with("if") || after_hash.starts_with("elif"))
                && (contains_ident(after_hash, "__APPLE__") || contains_ident(after_hash, "_WIN32"))
            {
                let macro_name = if contains_ident(after_hash, "__APPLE__") {
                    "__APPLE__"
                } else {
                    "_WIN32"
                };
                violations.push(Violation::new(
                    rel,
                    line_no,
                    raw,
                    format!(
                        "[INV:os-module-single-source] `{rel}` must not branch on `{macro_name}` inside a `gtk/` or `qt/` leaf; route OS-specific logic through canonical `apple/` or `windows/` leaves via `NvOsModules.cmake`"
                    ),
                ));
                continue;
            }
            if after_hash.starts_with("include") || after_hash.starts_with("import") {
                for header in BANNED_TOOLKIT_HEADERS {
                    if after_hash.contains(header) {
                        violations.push(Violation::new(
                            rel,
                            line_no,
                            raw,
                            format!(
                                "[INV:os-module-single-source] `{rel}` includes Apple/Win32 OS header `{header}` inside a `gtk/` or `qt/` leaf; move OS API usage to `apple/` or `windows/`"
                            ),
                        ));
                    }
                }
            }
        }

        for sym in BANNED_TOOLKIT_OS_APIS {
            if contains_ident(clean, sym) {
                violations.push(Violation::new(
                    rel,
                    line_no,
                    raw,
                    format!(
                        "[INV:os-module-single-source] `{rel}` calls Apple/Win32 OS API `{sym}` inside a `gtk/` or `qt/` leaf; route via canonical OS leaves"
                    ),
                ));
            }
        }
    }
}

struct RustOsFfiVisitor<'a> {
    rel: &'a str,
    src: &'a str,
    violations: &'a mut Vec<Violation>,
}

impl<'a> RustOsFfiVisitor<'a> {
    fn check_link_attrs(&mut self, attrs: &[syn::Attribute]) {
        for attr in attrs {
            if !attr.path().is_ident("link") {
                continue;
            }
            let _ = attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("name") {
                    let val = meta.value()?;
                    let lit: syn::LitStr = val.parse()?;
                    let name = lit.value();
                    if BANNED_WIN32_LINK_LIBS.iter().any(|lib| name.eq_ignore_ascii_case(lib)) {
                        let line = lit.span().start().line;
                        let snippet = crate::line_at(self.src, line);
                        self.violations.push(Violation::new(
                            self.rel,
                            line,
                            snippet,
                            format!(
                                "[INV:os-module-single-source] duplicate Win32 `#[link(name = \"{name}\")]` inside `packages/modules/*/src/`; call the canonical C11 `windows/*_win_core.c` via `cc` in `build.rs`"
                            ),
                        ));
                    }
                }
                Ok(())
            });
        }
    }
}

impl<'ast> Visit<'ast> for RustOsFfiVisitor<'_> {
    fn visit_item_foreign_mod(&mut self, node: &'ast syn::ItemForeignMod) {
        self.check_link_attrs(&node.attrs);
        syn::visit::visit_item_foreign_mod(self, node);
    }
}

fn scan_tokens_for_objc_ffi(
    rel: &str,
    src: &str,
    is_module: bool,
    stream: proc_macro2::TokenStream,
    violations: &mut Vec<Violation>,
) {
    for tt in stream {
        match tt {
            TokenTree::Ident(ident) => {
                let s = ident.to_string();
                if BANNED_OBJC_FFI_SYMBOLS.contains(&s.as_str()) {
                    let line = ident.span().start().line;
                    let snippet = crate::line_at(src, line);
                    let guidance = if is_module {
                        "inside `packages/modules/*/src/`; call the canonical ARC `.m` core via `cc` in `build.rs`"
                    } else {
                        "in Rust source; use the typed `objc2` crate family instead of raw `objc_msgSend` FFI"
                    };
                    violations.push(Violation::new(
                        rel,
                        line,
                        snippet,
                        format!(
                            "[INV:os-module-single-source] raw Objective-C runtime symbol `{s}` {guidance}"
                        ),
                    ));
                }
            }
            TokenTree::Group(g) => {
                scan_tokens_for_objc_ffi(rel, src, is_module, g.stream(), violations);
            }
            _ => {}
        }
    }
}

fn check_rust_no_raw_objc_ffi(
    rel: &str,
    content: &str,
    is_module: bool,
    violations: &mut Vec<Violation>,
) {
    if let Ok(stream) = content.parse::<proc_macro2::TokenStream>() {
        scan_tokens_for_objc_ffi(rel, content, is_module, stream, violations);
    }
}

fn check_module_rust_no_win32_links(rel: &str, content: &str, violations: &mut Vec<Violation>) {
    if let Ok(ast) = syn::parse_file(content) {
        let mut visitor = RustOsFfiVisitor {
            rel,
            src: content,
            violations,
        };
        visitor.visit_file(&ast);
    }
}
