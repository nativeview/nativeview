//! Mechanical `[INV:os-module-single-source]` guard enforcing project-wide OS unification across
//! `packages/modules/*`:
//!
//! 1. Pure-OS modules (`secure-store`, `haptics`) MUST NOT contain `gtk/` or `qt/` leaves.
//! 2. Toolkit leaves (`packages/modules/*/{gtk,qt}/`) MUST NOT contain `#if defined(__APPLE__)` /
//!    `#if defined(_WIN32)` branches or Apple/Win32 OS-API re-implementations.
//! 3. Module Rust sources (`packages/modules/*/src/`) MUST NOT contain raw `objc_msgSend` FFI or
//!    duplicate Win32 `#[link(name = "user32" | "advapi32" | "shell32" | "ole32" | "dwmapi" | "shlwapi")]`
//!    bindings (canonical `.m` / `.c` cores are compiled via `cc` in `build.rs`).
//! 4. Every Cargo-compiled Apple core (`packages/modules/*/apple/Sources/*Core/*.m` referenced by
//!    that module's `build.rs`) MUST define a `*_RUST_BUILD` macro and rename every Objective-C
//!    `@interface <Class> : <Super>` it defines under that guard before the `@interface` line.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::TokenTree;
use syn::visit::Visit;

use crate::{RepoIndex, Violation};

const MODULES_PREFIX: &str = "packages/modules/";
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
];

/// Enforces `[INV:os-module-single-source]` across the live or overlaid repository index.
pub fn check_os_module_single_source(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut files_by_path: BTreeMap<&str, String> = BTreeMap::new();

    for rel in &idx.tracked {
        if !rel.starts_with(MODULES_PREFIX) {
            continue;
        }
        check_pure_os_no_toolkit_dirs(rel, &mut violations);

        if is_toolkit_leaf_source(rel)
            && let Some(content) = idx.read_text(rel)
        {
            check_toolkit_leaf_no_os_reimpl(rel, &content, &mut violations);
        }

        if is_module_rust_src(rel)
            && let Some(content) = idx.read_text(rel)
        {
            check_module_rust_no_raw_os_ffi(rel, &content, &mut violations);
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
        if !rel.starts_with(MODULES_PREFIX) {
            continue;
        }
        check_pure_os_no_toolkit_dirs(rel, &mut violations);
        if is_toolkit_leaf_source(rel) {
            check_toolkit_leaf_no_os_reimpl(rel, content, &mut violations);
        }
        if is_module_rust_src(rel) {
            check_module_rust_no_raw_os_ffi(rel, content, &mut violations);
        }
        if rel.ends_with("/build.rs") || is_apple_core_m(rel) || is_apple_core_h(rel) {
            apple_files.insert(rel.as_str(), content.clone());
        }
    }

    check_apple_core_objc_class_namespacing(&apple_files, &mut violations);
    violations
}

fn module_name_and_rest(rel: &str) -> Option<(&str, &str)> {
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

fn is_apple_core_m(rel: &str) -> bool {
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
fn strip_c_comments_by_line(src: &str) -> Vec<String> {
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
                    violations.push(Violation::new(
                        rel,
                        line,
                        snippet,
                        format!(
                            "[INV:os-module-single-source] raw Objective-C runtime symbol `{s}` inside `packages/modules/*/src/`; call the canonical ARC `.m` core via `cc` in `build.rs`"
                        ),
                    ));
                }
            }
            TokenTree::Group(g) => {
                scan_tokens_for_objc_ffi(rel, src, g.stream(), violations);
            }
            _ => {}
        }
    }
}

fn check_module_rust_no_raw_os_ffi(rel: &str, content: &str, violations: &mut Vec<Violation>) {
    if let Ok(ast) = syn::parse_file(content) {
        let mut visitor = RustOsFfiVisitor {
            rel,
            src: content,
            violations,
        };
        visitor.visit_file(&ast);
    }
    if let Ok(stream) = content.parse::<proc_macro2::TokenStream>() {
        scan_tokens_for_objc_ffi(rel, content, stream, violations);
    }
}

/// Extracts `*_RUST_BUILD` macro names passed to `.define("..._RUST_BUILD", ...)` in a `build.rs`.
fn extract_rust_build_macros(build_rs: &str) -> BTreeSet<String> {
    let mut macros = BTreeSet::new();
    let Ok(stream) = build_rs.parse::<proc_macro2::TokenStream>() else {
        return macros;
    };
    collect_rust_build_macros_from_tokens(stream, &mut macros);
    macros
}

fn push_rust_build_lit(stream: proc_macro2::TokenStream, out: &mut BTreeSet<String>) {
    if let Some(TokenTree::Literal(lit)) = stream.into_iter().next()
        && let Ok(parsed) = syn::parse_str::<syn::LitStr>(&lit.to_string())
    {
        let name = parsed.value();
        if name.ends_with("_RUST_BUILD") {
            out.insert(name);
        }
    }
}

fn collect_rust_build_macros_from_tokens(
    stream: proc_macro2::TokenStream,
    out: &mut BTreeSet<String>,
) {
    let trees: Vec<TokenTree> = stream.into_iter().collect();
    for (idx, tt) in trees.iter().enumerate() {
        match tt {
            TokenTree::Ident(id) if id == "define" => {
                if let Some(TokenTree::Group(g)) = trees.get(idx + 1) {
                    push_rust_build_lit(g.stream(), out);
                }
            }
            TokenTree::Ident(id) if id == "defines" => {
                if let Some(TokenTree::Group(arr)) = trees[idx + 1..trees.len().min(idx + 4)]
                    .iter()
                    .find(|t| matches!(t, TokenTree::Group(g) if g.delimiter() == proc_macro2::Delimiter::Bracket))
                {
                    for item in arr.stream() {
                        if let TokenTree::Group(tuple) = item {
                            push_rust_build_lit(tuple.stream(), out);
                        }
                    }
                }
            }
            TokenTree::Group(g) => collect_rust_build_macros_from_tokens(g.stream(), out),
            _ => {}
        }
    }
}

/// Collects `(old_class_name -> first_line_1based)` renamed via `#define Old New` (`Old != New`)
/// strictly inside an active `#ifdef <MACRO>` / `#if defined(<MACRO>)` branch for `macros`.
fn collect_guarded_defines(src: &str, macros: &BTreeSet<String>) -> BTreeMap<String, usize> {
    let mut defined = BTreeMap::new();
    // Stack of preprocessor `#if` scopes: `Some(true)` = inside matching RUST_BUILD branch,
    // `Some(false)` = inside its `#else` branch, `None` = unrelated `#if`.
    let mut stack: Vec<Option<bool>> = Vec::new();

    for (idx, clean) in strip_c_comments_by_line(src).iter().enumerate() {
        let line_no = idx + 1;
        let trimmed = clean.trim();
        let Some(after_hash) = trimmed.strip_prefix('#').map(str::trim_start) else {
            continue;
        };

        if let Some(rest) = after_hash.strip_prefix("ifdef").filter(|r| r.starts_with(char::is_whitespace)) {
            let sym = rest.split_whitespace().next().unwrap_or("");
            stack.push(if macros.contains(sym) { Some(true) } else { None });
        } else if after_hash.starts_with("ifndef")
            && after_hash["ifndef".len()..].starts_with(char::is_whitespace)
        {
            stack.push(None);
        } else if let Some(rest) = after_hash.strip_prefix("if").filter(|r| r.starts_with(char::is_whitespace)) {
            let matches_macro = !rest.contains("!defined")
                && macros.iter().any(|m| {
                    rest.contains(&format!("defined({m})"))
                        || rest.contains(&format!("defined ({m})"))
                        || rest.contains(&format!("defined {m}"))
                });
            stack.push(if matches_macro { Some(true) } else { None });
        } else if let Some(stripped) = after_hash.strip_prefix("elif") {
            if let Some(top) = stack.last_mut() {
                let rest = stripped.trim();
                let matches_macro = !rest.contains("!defined")
                    && macros.iter().any(|m| {
                        rest.contains(&format!("defined({m})"))
                            || rest.contains(&format!("defined ({m})"))
                            || rest.contains(&format!("defined {m}"))
                    });
                *top = if matches_macro { Some(true) } else { Some(false) };
            }
        } else if after_hash.starts_with("else") {
            if let Some(top) = stack.last_mut() {
                *top = match *top {
                    Some(true) => Some(false),
                    Some(false) => Some(false),
                    None => None,
                };
            }
        } else if after_hash.starts_with("endif") {
            let _ = stack.pop();
        } else if let Some(rest) = after_hash.strip_prefix("define").filter(|r| r.starts_with(char::is_whitespace))
            && stack.contains(&Some(true))
            && !stack.contains(&Some(false))
        {
            let mut parts = rest.split_whitespace();
            if let (Some(old), Some(new)) = (parts.next(), parts.next())
                && !old.contains('(')
                && old != new
            {
                defined.entry(old.to_string()).or_insert(line_no);
            }
        }
    }

    defined
}

/// Extracts `(class_name, line_1based)` for every ObjC `@interface <ClassName> : <Super>` definition.
/// Ignores class extensions `@interface <ClassName> ()` and categories `@interface <ClassName> (Cat)`.
fn extract_objc_interface_defs(src: &str) -> Vec<(String, usize)> {
    let mut defs = Vec::new();
    for (idx, clean) in strip_c_comments_by_line(src).iter().enumerate() {
        let trimmed = clean.trim();
        let Some(rest) = trimmed.strip_prefix("@interface") else {
            continue;
        };
        if !rest.starts_with(char::is_whitespace) {
            continue;
        }
        let rest = rest.trim_start();
        let name_end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let name = &rest[..name_end];
        if name.is_empty() {
            continue;
        }
        let after_name = rest[name_end..].trim_start();
        if after_name.starts_with(':') {
            defs.push((name.to_string(), idx + 1));
        }
    }
    defs
}

fn check_apple_core_objc_class_namespacing(
    files: &BTreeMap<&str, String>,
    violations: &mut Vec<Violation>,
) {
    for (&rel, m_src) in files {
        if !is_apple_core_m(rel) {
            continue;
        }
        let Some((module, _)) = module_name_and_rest(rel) else {
            continue;
        };
        let build_rs_path = format!("{MODULES_PREFIX}{module}/build.rs");
        let Some(build_rs) = files.get(build_rs_path.as_str()) else {
            continue;
        };
        let filename = rel.rsplit('/').next().unwrap_or(rel);
        if !build_rs.contains(filename) {
            continue;
        }

        let rust_build_macros = extract_rust_build_macros(build_rs);
        if rust_build_macros.is_empty() {
            violations.push(Violation::new(
                &build_rs_path,
                1,
                filename,
                format!(
                    "[INV:os-module-single-source] `{build_rs_path}` compiles `{filename}` via Cargo without defining a `*_RUST_BUILD` macro for symbol/class namespacing"
                ),
            ));
            continue;
        }

        let mut header_guarded = BTreeSet::new();
        let core_dir = rel.rsplit_once('/').map_or("", |(d, _)| d);
        let core_prefix = format!("{core_dir}/");
        let include_prefix = format!("{core_dir}/include/");
        for (&h_rel, h_src) in files {
            if !h_rel.ends_with(".h") {
                continue;
            }
            let in_include = h_rel.starts_with(&include_prefix);
            let in_core_dir = h_rel.strip_prefix(&core_prefix).is_some_and(|r| !r.contains('/'));
            let h_name = h_rel.rsplit('/').next().unwrap_or(h_rel);
            if in_include || (in_core_dir && m_src.contains(&format!("\"{h_name}\""))) {
                header_guarded.extend(collect_guarded_defines(h_src, &rust_build_macros).into_keys());
            }
        }
        let m_guarded = collect_guarded_defines(m_src, &rust_build_macros);
        let macro_list = rust_build_macros.iter().cloned().collect::<Vec<_>>().join(" / ");

        for (class_name, iface_line) in extract_objc_interface_defs(m_src) {
            let guarded_in_header = header_guarded.contains(&class_name);
            let guarded_before_iface = m_guarded
                .get(&class_name)
                .is_some_and(|&def_line| def_line < iface_line);
            if !guarded_in_header && !guarded_before_iface {
                violations.push(Violation::new(
                    rel,
                    iface_line,
                    crate::line_at(m_src, iface_line),
                    format!(
                        "[INV:os-module-single-source] ObjC `@interface {class_name}` in Cargo-compiled `{rel}` is not renamed under `#ifdef {macro_list}` before its declaration (prevents duplicate ObjC runtime class warnings when Rust cdylibs load alongside native Apple hosts)"
                    ),
                ));
            }
        }
    }
}
