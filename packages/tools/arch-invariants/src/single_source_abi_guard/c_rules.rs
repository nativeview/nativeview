//! Rule A and Rule B C/C++/ObjC token scanners for `[INV:single-source-generated-abi]`.
//!
//! Uses `crate::dup_functions::tokenize::Tokens` (`Lang::Cpp`) so comments, string literals,
//! preprocessor directives, and UTF-8 text are handled by the repo's shared zero-copy lexer with
//! O(1) bracket pairing.

use std::collections::BTreeSet;

use crate::dup_functions::tokenize::{Kind, Tokens};
use crate::source_lexer::Lang;
use crate::{line_at, Violation};

use super::is_nve_type_name;

const ASSERT_MACROS: &[&str] = &["NVE_STATIC_ASSERT", "static_assert", "_Static_assert", "C_ASSERT"];
const OFFSETOF_FUNCS: &[&str] = &["offsetof", "NVE_OFFSETOF", "__builtin_offsetof"];
const ATTR_WITH_PARENS: &[&str] = &[
    "__attribute__",
    "__attribute",
    "__declspec",
    "alignas",
    "_Alignas",
    "NVE_ALIGNAS",
];

fn strip_bom(raw: &str) -> &str {
    raw.strip_prefix('\u{feff}').unwrap_or(raw)
}

pub(super) fn lex_cpp(raw: &str) -> (&str, Tokens<'_>) {
    let text = strip_bom(raw);
    let tokens = Tokens::new(Lang::Cpp, text).expect("Lang::Cpp tokenizer is infallible");
    (text, tokens)
}

/// Rule A: scans a C/C++/ObjC source or header for static assertions containing `offsetof(`,
/// `NVE_OFFSETOF(`, or `__builtin_offsetof(`.
pub fn scan_c_offsetof_asserts(rel: &str, raw: &str) -> Vec<Violation> {
    let (text, tokens) = lex_cpp(raw);
    scan_c_offsetof_asserts_tokens(rel, text, &tokens)
}

pub(super) fn scan_c_offsetof_asserts_tokens(
    rel: &str,
    text: &str,
    tokens: &Tokens<'_>,
) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        let kw = tokens.text(i);
        if tokens.is_ident(i) && ASSERT_MACROS.contains(&kw) && tokens.is(i + 1, "(") {
            let close = tokens.partner(i + 1).unwrap_or(tokens.len());
            let has_offsetof = ((i + 2)..close).any(|k| {
                tokens.is_ident(k)
                    && OFFSETOF_FUNCS.contains(&tokens.text(k))
                    && tokens.is(k + 1, "(")
            });
            if has_offsetof {
                let start_line = line_number_at(text, tokens.toks[i].offset as usize);
                violations.push(Violation::new(
                    rel,
                    start_line,
                    line_at(text, start_line),
                    format!(
                        "Hand-written `{kw}(offsetof(...))` ABI layout lock in non-generated C/C++/ObjC file ([INV:single-source-generated-abi]); define the struct in `packages/core/abi` with `#[derive(NveAbi)]` or `packages/modules/<cap>/spec/*.nve.rs` and run `nve codegen abi`"
                    ),
                ));
            }
            i = close.saturating_add(1);
            continue;
        }
        i += 1;
    }
    violations
}

/// Rule B helper: extracts every `Nve<Name>` `struct`/`enum`/`union`/`class` **definition** (with
/// `{ ... }`) from a C/C++ header, ignoring forward declarations, opaque pointer typedefs, inline
/// function parameter types, template type parameters, and `sizeof(struct NveFoo)` expressions.
pub fn extract_header_nve_definitions(raw: &str) -> Vec<(String, usize)> {
    let (text, tokens) = lex_cpp(raw);
    extract_header_nve_definitions_tokens(text, &tokens)
}

pub(super) fn extract_header_nve_definitions_tokens(
    text: &str,
    tokens: &Tokens<'_>,
) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();

    for i in 0..tokens.len() {
        if !tokens.is_ident(i) {
            continue;
        }
        let kw = tokens.text(i);
        if !matches!(kw, "struct" | "enum" | "union" | "class") {
            continue;
        }
        // Ignore Objective-C `@class` / `@interface` directives and `enum class`/`enum struct`.
        if i > 0 && matches!(tokens.text(i - 1), "@" | "enum") {
            continue;
        }

        let is_typedef = statement_has_leading_typedef(tokens, i);
        let mut j = i + 1;
        if kw == "enum" && matches!(tokens.text(j), "class" | "struct") {
            j += 1;
        }

        let mut tag_name: Option<(&str, usize)> = None;
        let mut open_brace: Option<usize> = None;
        let mut after_colon = false;

        while j < tokens.len() {
            let t = tokens.text(j);
            if t == "{" {
                open_brace = Some(j);
                break;
            }
            if t == ";" || t == "}" || t == "=" {
                break;
            }
            // Skip C++ `[[...]]` and GNU/MSVC `__attribute__((...))` / `alignas(...)` / `__declspec(...)`.
            if t == "[" && tokens.is(j + 1, "[") {
                j = tokens.partner(j).map_or(tokens.len(), |p| p + 1);
                continue;
            }
            if tokens.is_ident(j) && ATTR_WITH_PARENS.contains(&t) && tokens.is(j + 1, "(") {
                j = tokens.partner(j + 1).map_or(tokens.len(), |p| p + 1);
                continue;
            }
            if t == ":" && !after_colon {
                after_colon = true;
                j += 1;
                continue;
            }
            if after_colon {
                // Inside base-class list or enum underlying type: abort on function/expr tokens.
                if t == "(" || t == ")" {
                    break;
                }
                if t == "<" {
                    j = tokens.skip_angles(j).unwrap_or(tokens.len());
                    continue;
                }
                j += 1;
                continue;
            }
            // Before `:` and `{`: `(`, `)`, `*`, `,`, `>` mean a parameter/return type, template
            // parameter (`template <class NveParam>`), or expression (`sizeof(struct NveFoo)`).
            if matches!(t, "(" | ")" | "*" | "," | ">") {
                break;
            }
            // Template specialization args (`template <> struct NveFoo<int> {`): skip after tag.
            if t == "<" {
                if tag_name.is_some() {
                    j = tokens.skip_angles(j).unwrap_or(tokens.len());
                    continue;
                }
                break;
            }
            if t == "::" {
                j += 1;
                continue;
            }
            if tokens.is_ident(j) {
                if tag_name.is_none() {
                    // Qualified name (`class Outer::Inner {`): walk to the final segment.
                    if tokens.is(j + 1, "::") {
                        let mut end = j;
                        while tokens.is(end + 1, "::") && tokens.is_ident(end + 2) {
                            end += 2;
                        }
                        tag_name = Some((tokens.text(end), tokens.toks[end].offset as usize));
                        j = end + 1;
                        continue;
                    }
                    // Skip leading visibility/export macro (`struct NVE_API NveFoo {`) when another
                    // identifier follows that is not a post-name keyword/attribute.
                    let next = tokens.text(j + 1);
                    if tokens.is_ident(j + 1)
                        && next != "final"
                        && !ATTR_WITH_PARENS.contains(&next)
                    {
                        j += 1;
                        continue;
                    }
                    tag_name = Some((t, tokens.toks[j].offset as usize));
                }
                // After `tag_name` is captured, ignore post-name contextual keywords (`final`).
                j += 1;
                continue;
            }
            j += 1;
        }

        let Some(brace_idx) = open_brace else {
            continue;
        };
        if let Some((name, off)) = tag_name
            && is_nve_type_name(name)
            && seen.insert(name.to_owned())
        {
            out.push((name.to_owned(), line_number_at(text, off)));
        }
        if is_typedef && let Some(close_idx) = tokens.partner(brace_idx) {
            for (alias, off) in extract_typedef_value_aliases(tokens, close_idx + 1) {
                if is_nve_type_name(alias) && seen.insert(alias.to_owned()) {
                    out.push((alias.to_owned(), line_number_at(text, off)));
                }
            }
        }
    }

    out
}

/// Returns `true` if the statement containing token `kw_idx` begins with `typedef` (allowing
/// qualifiers or attributes such as `typedef __attribute__((packed)) struct { ... } NveFoo;`).
fn statement_has_leading_typedef(tokens: &Tokens<'_>, kw_idx: usize) -> bool {
    let mut k = kw_idx;
    while k > 0 {
        k -= 1;
        let t = tokens.text(k);
        if tokens.kind(k) == Some(Kind::Opaque) || matches!(t, ";" | "{" | "}" | "," | "(" | "=") {
            return false;
        }
        if matches!(t, ")" | "]") {
            let Some(open) = tokens.partner(k) else {
                return false;
            };
            k = open;
            continue;
        }
        if tokens.is_ident(k) && t == "typedef" {
            return true;
        }
    }
    false
}

/// Extracts non-pointer typedef declarator names between `}` and `;` (e.g. `NveFoo, *NveFooPtr;`
/// yields `NveFoo`, skipping pointer alias `*NveFooPtr`).
fn extract_typedef_value_aliases<'a>(tokens: &Tokens<'a>, start: usize) -> Vec<(&'a str, usize)> {
    let mut aliases = Vec::new();
    let mut i = start;
    let mut is_pointer = false;
    let mut current: Option<(&'a str, usize)> = None;

    while i < tokens.len() {
        let t = tokens.text(i);
        if t == ";" || t == "," {
            if !is_pointer && let Some(name) = current.take() {
                aliases.push(name);
            }
            if t == ";" {
                break;
            }
            is_pointer = false;
            current = None;
            i += 1;
            continue;
        }
        if matches!(t, "{" | "}") {
            break;
        }
        if t == "*" || t == "&" {
            is_pointer = true;
            i += 1;
            continue;
        }
        if t == "(" || t == "[" {
            i = tokens.partner(i).map_or(tokens.len(), |p| p + 1);
            continue;
        }
        if tokens.is_ident(i) && ATTR_WITH_PARENS.contains(&t) && tokens.is(i + 1, "(") {
            i = tokens.partner(i + 1).map_or(tokens.len(), |p| p + 1);
            continue;
        }
        if tokens.is_ident(i) && !matches!(t, "const" | "volatile" | "restrict") {
            current = Some((t, tokens.toks[i].offset as usize));
        }
        i += 1;
    }
    aliases
}

fn line_number_at(text: &str, byte_offset: usize) -> usize {
    1 + text.as_bytes()[..byte_offset.min(text.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
}
