//! Cargo-compiled Apple core Objective-C `@interface` `*_RUST_BUILD` namespacing checks for
//! `[INV:os-module-single-source]`.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::TokenTree;

use crate::Violation;

use super::{is_apple_core_m, module_name_and_rest, strip_c_comments_by_line, MODULES_PREFIX};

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
                    .find(|t| {
                        matches!(
                            t,
                            TokenTree::Group(g) if g.delimiter() == proc_macro2::Delimiter::Bracket
                        )
                    })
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

        if let Some(rest) = after_hash
            .strip_prefix("ifdef")
            .filter(|r| r.starts_with(char::is_whitespace))
        {
            let sym = rest.split_whitespace().next().unwrap_or("");
            stack.push(if macros.contains(sym) {
                Some(true)
            } else {
                None
            });
        } else if after_hash.starts_with("ifndef")
            && after_hash["ifndef".len()..].starts_with(char::is_whitespace)
        {
            stack.push(None);
        } else if let Some(rest) = after_hash
            .strip_prefix("if")
            .filter(|r| r.starts_with(char::is_whitespace))
        {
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
                *top = if matches_macro {
                    Some(true)
                } else {
                    Some(false)
                };
            }
        } else if after_hash.starts_with("else") {
            if let Some(top) = stack.last_mut() {
                *top = match *top {
                    Some(true) | Some(false) => Some(false),
                    None => None,
                };
            }
        } else if after_hash.starts_with("endif") {
            let _ = stack.pop();
        } else if let Some(rest) = after_hash
            .strip_prefix("define")
            .filter(|r| r.starts_with(char::is_whitespace))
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

/// Private headers directly inside `core_prefix` that `m_src` imports by quoted name, followed
/// transitively (`a.m` -> `"internal.h"` -> `"internal_rust_syms.h"`).
fn imported_private_headers<'a>(
    files: &BTreeMap<&'a str, String>,
    core_prefix: &str,
    m_src: &str,
) -> BTreeSet<&'a str> {
    let private: Vec<(&'a str, &str, &str)> = files
        .iter()
        .filter_map(|(&rel, src)| {
            let name = rel.strip_prefix(core_prefix)?;
            (name.ends_with(".h") && !name.contains('/')).then_some((rel, name, src.as_str()))
        })
        .collect();
    let mut seen = BTreeSet::new();
    let mut pending = vec![m_src];
    while let Some(src) = pending.pop() {
        for &(rel, name, h_src) in &private {
            if !seen.contains(rel) && src.contains(&format!("\"{name}\"")) {
                seen.insert(rel);
                pending.push(h_src);
            }
        }
    }
    seen
}

pub(super) fn check_apple_core_objc_class_namespacing(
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
        let imported_private = imported_private_headers(files, &core_prefix, m_src);
        for (&h_rel, h_src) in files {
            if !h_rel.ends_with(".h") {
                continue;
            }
            if h_rel.starts_with(&include_prefix) || imported_private.contains(h_rel) {
                header_guarded
                    .extend(collect_guarded_defines(h_src, &rust_build_macros).into_keys());
            }
        }
        let m_guarded = collect_guarded_defines(m_src, &rust_build_macros);
        let macro_list = rust_build_macros
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(" / ");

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
