//! Shared scanner for permanent core/backend capability-eviction invariants
//! (`[INV:no-image-in-core-or-backends]`, `[INV:no-link-in-core-or-backends]`, etc.).

pub mod image;
pub mod link;
pub mod table_semantics;
pub mod text_input;

use syn::Item;

use crate::source_lexer::{strip_path, Strip};
use crate::{is_cfg_test_attr, is_self_invariant_file, line_at, RepoIndex, Violation};

/// Declarative spec for a capability evicted from `packages/core/*` and `packages/backends/*`.
pub(crate) struct EvictionSpec {
    pub inv_id: &'static str,
    pub capability: &'static str,
    pub owner_hint: &'static str,
    pub exact_idents: &'static [&'static str],
    pub ident_prefixes: &'static [&'static str],
    pub qualified_spells: &'static [&'static str],
    pub string_keys: &'static [&'static str],
    pub rust_item_names: &'static [&'static str],
    pub rust_mod_names: &'static [&'static str],
    pub non_rust_type_names: &'static [&'static str],
    pub enum_variants: &'static [(&'static str, &'static [&'static str])],
}

/// Returns `true` when `rel` sits inside `packages/core/` or `packages/backends/`.
pub fn is_guarded_path(rel: &str) -> bool {
    rel.starts_with("packages/core/") || rel.starts_with("packages/backends/")
}

/// Scans every tracked production source file under `packages/core/` and `packages/backends/`
/// against `spec`.
pub(crate) fn run_eviction_check(idx: &RepoIndex, spec: &EvictionSpec) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned = 0usize;
    for rel in &idx.tracked {
        if !is_guarded_path(rel) || is_self_invariant_file(rel) || !idx.is_production_source(rel) {
            continue;
        }
        let Some(raw) = idx.read_text_arc(rel) else {
            continue;
        };
        scanned += 1;
        let hits = crate::source::memo::memo_file_scan(spec.inv_id, rel, &raw, |r, text| {
            let mut local = Vec::new();
            scan_eviction_source(spec, r, text, &mut local);
            local
        });
        violations.extend(hits.iter().cloned());
    }
    assert!(
        scanned > 50,
        "[INV:{}] must scan production core/backend sources (got {scanned})",
        spec.inv_id
    );
    violations
}

/// Scans one production source file (any language supported by `source_lexer`) against `spec`.
pub(crate) fn scan_eviction_source(
    spec: &EvictionSpec,
    rel: &str,
    raw: &str,
    out: &mut Vec<Violation>,
) {
    let Some(code_no_strings) = strip_path(rel, raw, Strip::CommentsAndStrings) else {
        return;
    };
    let Some(code_with_strings) = strip_path(rel, raw, Strip::Comments) else {
        return;
    };

    for (line_idx, line) in code_no_strings.lines().enumerate() {
        let ln = line_idx + 1;
        for &qual in spec.qualified_spells {
            if line.contains(qual) {
                out.push(Violation::new(
                    rel,
                    ln,
                    line_at(raw, ln),
                    format!(
                        "`{qual}` is banned in packages/core/* and packages/backends/* ([INV:{}]); {} lives exclusively in {}",
                        spec.inv_id, spec.capability, spec.owner_hint
                    ),
                ));
            }
        }
        let toks: Vec<&str> = ident_tokens(line).collect();
        for tok in &toks {
            if spec.exact_idents.contains(tok)
                || spec.ident_prefixes.iter().any(|p| tok.starts_with(p))
            {
                out.push(Violation::new(
                    rel,
                    ln,
                    line_at(raw, ln),
                    format!(
                        "{} capability identifier `{tok}` is banned in packages/core/* and packages/backends/* ([INV:{}]); move it to {}",
                        spec.capability, spec.inv_id, spec.owner_hint
                    ),
                ));
            }
        }
        if !rel.ends_with(".rs") && !spec.non_rust_type_names.is_empty() {
            for pair in toks.windows(2) {
                if matches!(pair[0], "struct" | "class")
                    && spec.non_rust_type_names.contains(&pair[1])
                {
                    out.push(Violation::new(
                        rel,
                        ln,
                        line_at(raw, ln),
                        format!(
                            "`{} {}` definition is banned in packages/core/* and packages/backends/* ([INV:{}]); {} lives exclusively in {}",
                            pair[0], pair[1], spec.inv_id, spec.capability, spec.owner_hint
                        ),
                    ));
                }
            }
        }
    }

    if !rel.ends_with(".rs") {
        for &(name, variants) in spec.enum_variants {
            if !variants.is_empty() {
                scan_non_rust_named_enum(
                    EnumRule { spec, name, variants },
                    rel,
                    raw,
                    &code_no_strings,
                    out,
                );
            }
        }
    }

    for (line_idx, line) in code_with_strings.lines().enumerate() {
        let ln = line_idx + 1;
        for &lit in spec.string_keys {
            if line.contains(lit) {
                out.push(Violation::new(
                    rel,
                    ln,
                    line_at(raw, ln),
                    format!(
                        "{} table/resource key or header {lit} is banned in packages/core/* and packages/backends/* ([INV:{}])",
                        spec.capability, spec.inv_id
                    ),
                ));
            }
        }
    }

    // The item scan only reports `struct` / `enum` / `type` / `mod` names listed in the spec, which
    // must then occur in the text: files naming none of them are not parsed.
    let may_define = spec.rust_item_names.iter().chain(spec.rust_mod_names).any(|name| raw.contains(name));
    if rel.ends_with(".rs")
        && may_define
        && let Ok(ast) = syn::parse_file(raw)
        && !is_cfg_test_attr(&ast.attrs)
    {
        scan_rust_items(spec, rel, raw, &ast.items, out);
    }
}

#[derive(Clone, Copy)]
struct EnumRule<'a> {
    spec: &'a EvictionSpec,
    name: &'a str,
    variants: &'a [&'a str],
}

/// Catches `enum [class] <name> [: ...] { ... <Variant> ... }` in non-Rust host sources even
/// when `<name>::<Variant>` is never referenced elsewhere in the same file.
fn scan_non_rust_named_enum(
    rule: EnumRule<'_>,
    rel: &str,
    raw: &str,
    code_no_strings: &str,
    out: &mut Vec<Violation>,
) {
    let mut awaiting_brace = false;
    let mut in_enum_body = false;
    let mut brace_depth = 0usize;
    for (line_idx, line) in code_no_strings.lines().enumerate() {
        let ln = line_idx + 1;
        let mut scan_from = 0usize;
        if !in_enum_body {
            let spans: Vec<(&str, usize)> = ident_token_spans(line).collect();
            let matched_end = spans
                .windows(2)
                .find(|w| w[0].0 == "enum" && w[1].0 == rule.name)
                .map(|w| w[1].1)
                .or_else(|| {
                    spans
                        .windows(3)
                        .find(|w| w[0].0 == "enum" && w[1].0 == "class" && w[2].0 == rule.name)
                        .map(|w| w[2].1)
                });
            if let Some(end) = matched_end {
                awaiting_brace = true;
                scan_from = end;
            }
        }
        if awaiting_brace || in_enum_body {
            let mut body_start = if in_enum_body { Some(0usize) } else { None };
            for (rel_idx, ch) in line[scan_from..].char_indices() {
                let idx = scan_from + rel_idx;
                if ch == ';' && awaiting_brace && !in_enum_body {
                    awaiting_brace = false;
                } else if ch == '{' {
                    if awaiting_brace && !in_enum_body {
                        in_enum_body = true;
                        awaiting_brace = false;
                        brace_depth = 1;
                        body_start = Some(idx + 1);
                    } else if in_enum_body {
                        brace_depth += 1;
                    }
                } else if ch == '}' && in_enum_body {
                    brace_depth -= 1;
                    if brace_depth == 0 {
                        if let Some(start) = body_start {
                            check_enum_body_slice(rule, rel, raw, ln, &line[start..idx], out);
                        }
                        in_enum_body = false;
                        body_start = None;
                    }
                }
            }
            if in_enum_body && let Some(start) = body_start {
                check_enum_body_slice(rule, rel, raw, ln, &line[start..], out);
            }
        }
    }
}

fn check_enum_body_slice(
    rule: EnumRule<'_>,
    rel: &str,
    raw: &str,
    ln: usize,
    slice: &str,
    out: &mut Vec<Violation>,
) {
    for tok in ident_tokens(slice) {
        if rule.variants.contains(&tok) {
            out.push(Violation::new(
                rel,
                ln,
                line_at(raw, ln),
                format!(
                    "`enum {}` variant `{tok}` is banned in packages/core/* and packages/backends/* ([INV:{}])",
                    rule.name, rule.spec.inv_id
                ),
            ));
        }
    }
}

fn scan_rust_items(
    spec: &EvictionSpec,
    rel: &str,
    raw: &str,
    items: &[Item],
    out: &mut Vec<Violation>,
) {
    for item in items {
        match item {
            Item::Mod(m) if !is_cfg_test_attr(&m.attrs) => {
                let mod_name = m.ident.to_string();
                if spec.rust_mod_names.contains(&mod_name.as_str()) {
                    let ln = m.ident.span().start().line;
                    out.push(Violation::new(
                        rel,
                        ln,
                        line_at(raw, ln),
                        format!(
                            "Core/backend `mod {mod_name}` is banned ([INV:{}]); {} lives exclusively in {}",
                            spec.inv_id, spec.capability, spec.owner_hint
                        ),
                    ));
                }
                if let Some((_, sub)) = &m.content {
                    scan_rust_items(spec, rel, raw, sub, out);
                }
            }
            Item::Struct(st) if !is_cfg_test_attr(&st.attrs) => {
                check_rust_item_ident(spec, rel, raw, &st.ident, "struct", out);
            }
            Item::Enum(en) if !is_cfg_test_attr(&en.attrs) => {
                check_rust_item_ident(spec, rel, raw, &en.ident, "enum", out);
            }
            Item::Type(ty) if !is_cfg_test_attr(&ty.attrs) => {
                check_rust_item_ident(spec, rel, raw, &ty.ident, "type", out);
            }
            _ => {}
        }
    }
}

fn check_rust_item_ident(
    spec: &EvictionSpec,
    rel: &str,
    raw: &str,
    ident: &syn::Ident,
    kind: &str,
    out: &mut Vec<Violation>,
) {
    let name = ident.to_string();
    if spec.rust_item_names.contains(&name.as_str()) {
        let ln = ident.span().start().line;
        out.push(Violation::new(
            rel,
            ln,
            line_at(raw, ln),
            format!(
                "Core/backend `{kind} {name}` definition is banned ([INV:{}]); {} types live exclusively in {}",
                spec.inv_id, spec.capability, spec.owner_hint
            ),
        ));
    }
}

fn ident_tokens(line: &str) -> impl Iterator<Item = &str> {
    ident_token_spans(line).map(|(tok, _)| tok)
}

fn ident_token_spans(line: &str) -> impl Iterator<Item = (&str, usize)> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    std::iter::from_fn(move || {
        while i < bytes.len() && !(bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let start = i;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        Some((&line[start..i], i))
    })
}
