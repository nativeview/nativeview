//! Permanent `[INV:single-source-generated-abi]` mechanical guard preventing hand-written
//! cross-language C/C++ ABI mirrors and ad-hoc `offset_of!` FFI structs outside `packages/core/abi`.
//!
//! Enforces three rules at zero tolerance for new violations AND zero stale baseline entries:
//! - **Rule A**: Non-generated production `.h`/`.hpp` headers under `packages/` or `hosts/` MUST
//!   NOT contain static `offsetof(...)` layout assertions (C ABI structs belong in
//!   `packages/core/abi` via `#[derive(NveAbi)]` or `packages/modules/*/spec/*.nve.rs`).
//! - **Rule B**: Non-generated production `.h`/`.hpp` headers MUST NOT define `struct`/`enum`/
//!   `union` types named `Nve<Name>` that duplicate a Rust `#[repr(C)]` or `#[repr(<int>)]` item
//!   (or `#[nve_abi(name = "Nve...")]` ABI name) in `packages/`.
//! - **Rule C**: Production Rust files outside `packages/core/abi/` MUST NOT hand-lock `offset_of!`
//!   on structs unless explicitly listed as an internal parity/cache-line lock or pre-existing
//!   shrink-only debt.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{TokenStream, TokenTree};
use syn::visit::Visit;
use syn::{Attribute, Item, Lit};

use crate::ast_layout::has_attr_list_ident;
use crate::source_lexer::{strip, Lang, Strip};
use crate::{is_cfg_test_attr, is_nve_spec_rs, is_self_invariant_file, line_at, RepoIndex, Violation};

/// Shrink-only Rule A allowlist: pre-existing non-generated C/C++ headers carrying `offsetof`
/// static assertions pending migration to `packages/core/abi`.
pub const RULE_A_LEGACY_HEADERS: &[&str] = &[
    // Pre-existing X9 inbound image-cache C ABI (`NveImageLookupResult`, paired with `packages/core/resources/src/c_api.rs`).
    "packages/core/host-cxx/include/nve/host/image_cache_abi.h",
];

/// Shrink-only Rule B allowlist: pre-existing `(header_rel, type_name)` hand-written C/C++
/// definitions mirroring a Rust `#[repr(C)]` / `#[repr(<int>)]` item.
pub const RULE_B_LEGACY_MIRRORS: &[(&str, &str)] = &[
    // Pre-existing X9 inbound image-cache C ABI (`packages/core/resources/src/c_api.rs`).
    ("packages/core/host-cxx/include/nve/host/image_cache_abi.h", "NveImageLookupStatus"),
    ("packages/core/host-cxx/include/nve/host/image_cache_abi.h", "NveImageLookupResult"),
    // Pre-existing Windows UIA C ABI (`packages/modules/accessibility/windows/src/action.rs`).
    ("packages/modules/accessibility/windows/include/nve_a11y_win.h", "NveA11yWinActionKind"),
    ("packages/modules/accessibility/windows/include/nve_a11y_win.h", "NveA11yWinAction"),
];

/// Explicit Rule C allowlist: `(rust_rel, struct_name)` entries permitted to invoke `offset_of!`
/// outside `packages/core/abi/`. Every entry is checked for staleness so retiring debt shrinks it.
pub const RULE_C_ALLOWED_OFFSET_OF: &[(&str, &str)] = &[
    // Internal store parity lock proving `NodeRow` matches `nve_abi::NveNodeRow` (`[INV:abi-repr-c-locks]`).
    ("packages/core/store/src/node_row.rs", "NodeRow"),
    ("packages/core/store/src/node_row.rs", "ChildSpan"),
    ("packages/core/store/src/node_row.rs", "NveNodeRow"),
    // Rust-only cache-line & binary wire header locks enforced by `[INV:sync-layout-locks]`.
    ("packages/framework/sync/src/doc/mod.rs", "SyncSlotMeta"),
    ("packages/framework/sync/src/presence/mod.rs", "PresenceSlotMeta"),
    ("packages/framework/sync/src/wire/presence_frame.rs", "PresenceFrameHeader"),
    ("packages/framework/sync/src/wire/presence_frame.rs", "PresenceEntryHeader"),
    // Rust-only binary window-event payload structs (no C struct mirror).
    ("packages/core/tables/src/keyboard.rs", "KeyboardInsets"),
    ("packages/core/interop/src/surface/types.rs", "SafeAreaInsets"),
    // Layout assertions verifying module POD wrappers match `spec/*.nve.rs` codegen output.
    ("packages/modules/system-env/src/lib.rs", "ThemeSnapshot"),
    ("packages/modules/system-env/src/lib.rs", "RawThemeSnapshot"),
    ("packages/modules/camera/src/lib.rs", "CameraCapabilities"),
    ("packages/modules/desktop-menu/src/lib.rs", "DesktopMenuCapabilities"),
    // Pre-existing legacy C-FFI debt (shrink-only).
    ("packages/core/resources/src/c_api.rs", "NveImageLookupResult"),
    ("packages/modules/layout-yoga/src/ffi.rs", "NveYogaMeasureHook"),
    ("packages/modules/layout-yoga/src/ffi.rs", "NveYogaRect"),
    ("packages/modules/layout-yoga/src/ffi.rs", "NveYogaLayoutProps"),
    ("packages/modules/layout-yoga/src/ffi.rs", "NveYogaLayoutExt"),
];

const RUST_REPR_INTS: &[&str] = &["u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64"];

/// Returns `true` when `rel` is a non-generated production C/C++ header under `packages/` or `hosts/`.
pub fn is_non_generated_prod_header(rel: &str) -> bool {
    if !(rel.starts_with("packages/") || rel.starts_with("hosts/")) {
        return false;
    }
    if !(rel.ends_with(".h") || rel.ends_with(".hpp")) {
        return false;
    }
    if rel.contains(".generated.")
        || rel.starts_with("packages/core/codegen/templates/")
        || is_self_invariant_file(rel)
    {
        return false;
    }
    !rel.split('/').any(|seg| {
        seg.eq_ignore_ascii_case("tests")
            || seg.eq_ignore_ascii_case("test")
            || seg.eq_ignore_ascii_case("third_party")
            || seg.eq_ignore_ascii_case("fixtures")
    })
}

fn is_rule_c_excluded_rust_path(rel: &str) -> bool {
    rel.starts_with("packages/core/abi/")
        || rel.starts_with("packages/core/abi-macros/")
        || rel.starts_with("packages/core/codegen/")
        || is_self_invariant_file(rel)
}

/// Rule A: scans a single C/C++ header for static assertions containing `offsetof(` or `NVE_OFFSETOF(`.
pub fn scan_header_offsetof_asserts(rel: &str, raw: &str) -> Vec<Violation> {
    let code = strip(Lang::Cpp, raw, Strip::CommentsAndStrings);
    let bytes = code.as_bytes();
    let mut violations = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        if let Some((kw, kw_len)) = match_assert_keyword(&code, i) {
            let mut j = skip_ws(bytes, i + kw_len);
            if bytes.get(j) == Some(&b'(') {
                let start_line = line_number_at(&code, i);
                let paren_start = j;
                let mut depth = 0usize;
                while j < bytes.len() {
                    match bytes[j] {
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                j += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                let args = &code[paren_start..j];
                if contains_call_ident(args, "offsetof") || contains_call_ident(args, "NVE_OFFSETOF")
                {
                    violations.push(Violation::new(
                        rel,
                        start_line,
                        line_at(raw, start_line),
                        format!(
                            "Hand-written `{kw}(offsetof(...))` ABI layout lock in non-generated header ([INV:single-source-generated-abi]); define the struct in `packages/core/abi` with `#[derive(NveAbi)]` or `packages/modules/<cap>/spec/*.nve.rs` and run `nve codegen abi`"
                        ),
                    ));
                }
                i = j;
                continue;
            }
        }
        i += 1;
    }
    violations
}

/// Rule B helper: extracts every `Nve<Name>` `struct`/`enum`/`union` **definition** (with `{ ... }`)
/// from a C/C++ header. Forward declarations (`struct NveFoo;`) and opaque pointer typedefs
/// (`typedef struct NveFooHandle NveFoo;`) are ignored.
pub fn extract_header_nve_definitions(raw: &str) -> Vec<(String, usize)> {
    let code = strip(Lang::Cpp, raw, Strip::CommentsAndStrings);
    let tokens = tokenize_c_code(&code);
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut i = 0usize;

    while i < tokens.len() {
        let tok = &tokens[i];
        if matches!(tok.text.as_str(), "struct" | "enum" | "union") {
            let mut j = i + 1;
            // C++ scoped enum: `enum class Foo` / `enum struct Foo`
            if tok.text == "enum"
                && tokens
                    .get(j)
                    .is_some_and(|t| t.text == "class" || t.text == "struct")
            {
                j += 1;
            }
            // Skip optional attributes / visibility macros before the tag name or `{`
            let mut name_tok: Option<&CTok> = None;
            while let Some(cur) = tokens.get(j) {
                if cur.text == "{" || cur.text == ";" {
                    break;
                }
                if cur.text == ":" {
                    // C++ underlying enum type (`enum Foo : uint8_t {`) or inheritance
                    while let Some(t) = tokens.get(j) {
                        if t.text == "{" || t.text == ";" {
                            break;
                        }
                        j += 1;
                    }
                    break;
                }
                if is_ident_word(&cur.text) {
                    name_tok = Some(cur);
                }
                j += 1;
            }
            if tokens.get(j).is_some_and(|t| t.text == "{") {
                if let Some(nt) = name_tok
                    && is_nve_type_name(&nt.text)
                    && seen.insert(nt.text.clone())
                {
                    out.push((nt.text.clone(), nt.line));
                }
                // Handle anonymous `typedef struct { ... } NveFoo;`
                let is_typedef = i > 0 && tokens[i - 1].text == "typedef";
                if is_typedef {
                    let close = skip_balanced_braces(&tokens, j);
                    if let Some(alias_tok) = tokens.get(close)
                        && is_nve_type_name(&alias_tok.text)
                        && tokens.get(close + 1).is_some_and(|t| t.text == ";")
                        && seen.insert(alias_tok.text.clone())
                    {
                        out.push((alias_tok.text.clone(), alias_tok.line));
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// Rule B helper: collects every Rust `#[repr(C)]` or `#[repr(<int>)]` `struct`/`enum`/`union`
/// name starting with `Nve` (plus any explicit `#[nve_abi(name = "Nve...")]` ABI name).
pub fn collect_rust_repr_nve_types(rel: &str, ast: &syn::File, out: &mut BTreeMap<String, String>) {
    if is_cfg_test_attr(&ast.attrs) {
        return;
    }
    collect_rust_repr_items(rel, &ast.items, out);
}

fn collect_rust_repr_items(rel: &str, items: &[Item], out: &mut BTreeMap<String, String>) {
    for item in items {
        match item {
            Item::Mod(m) if !is_cfg_test_attr(&m.attrs) => {
                if let Some((_, sub)) = &m.content {
                    collect_rust_repr_items(rel, sub, out);
                }
            }
            Item::Struct(s) if !is_cfg_test_attr(&s.attrs) && has_abi_repr(&s.attrs) => {
                record_rust_abi_names(rel, &s.ident.to_string(), &s.attrs, out);
            }
            Item::Enum(e) if !is_cfg_test_attr(&e.attrs) && has_abi_repr(&e.attrs) => {
                record_rust_abi_names(rel, &e.ident.to_string(), &e.attrs, out);
            }
            Item::Union(u) if !is_cfg_test_attr(&u.attrs) && has_abi_repr(&u.attrs) => {
                record_rust_abi_names(rel, &u.ident.to_string(), &u.attrs, out);
            }
            _ => {}
        }
    }
}

fn record_rust_abi_names(
    rel: &str,
    rust_name: &str,
    attrs: &[Attribute],
    out: &mut BTreeMap<String, String>,
) {
    if is_nve_type_name(rust_name) {
        out.entry(rust_name.to_owned()).or_insert_with(|| rel.to_owned());
    }
    if let Some(abi_name) = extract_nve_abi_name(attrs)
        && is_nve_type_name(&abi_name)
    {
        out.entry(abi_name).or_insert_with(|| rel.to_owned());
    }
}

fn has_abi_repr(attrs: &[Attribute]) -> bool {
    has_attr_list_ident(attrs, "repr", "C")
        || RUST_REPR_INTS
            .iter()
            .any(|int_ty| has_attr_list_ident(attrs, "repr", int_ty))
}

fn extract_nve_abi_name(attrs: &[Attribute]) -> Option<String> {
    for a in attrs {
        if !a.path().is_ident("nve_abi") {
            continue;
        }
        let mut found = None;
        let _ = a.parse_nested_meta(|meta| {
            if meta.path.is_ident("name")
                && let Ok(val) = meta.value()
                && let Ok(Lit::Str(s)) = val.parse::<Lit>()
            {
                found = Some(s.value());
            } else if meta.input.peek(syn::Token![=]) {
                let _: Result<syn::Expr, _> = meta.value().and_then(|v| v.parse());
            } else if meta.input.peek(syn::token::Paren) {
                let _ = meta.parse_nested_meta(|_| Ok(()));
            }
            Ok(())
        });
        if found.is_some() {
            return found;
        }
    }
    None
}

/// Rule C helper: extracts every `(struct_name, line)` referenced as the first argument of
/// `offset_of!(StructName, ...)` in non-`#[cfg(test)]` Rust AST items.
pub fn extract_rust_offset_of_targets(ast: &syn::File) -> Vec<(String, usize)> {
    if is_cfg_test_attr(&ast.attrs) {
        return Vec::new();
    }
    struct OffsetOfVisitor {
        hits: Vec<(String, usize)>,
    }
    impl<'ast> Visit<'ast> for OffsetOfVisitor {
        fn visit_item_mod(&mut self, i: &'ast syn::ItemMod) {
            if !is_cfg_test_attr(&i.attrs) {
                syn::visit::visit_item_mod(self, i);
            }
        }
        fn visit_item_fn(&mut self, i: &'ast syn::ItemFn) {
            if !is_cfg_test_attr(&i.attrs) {
                syn::visit::visit_item_fn(self, i);
            }
        }
        fn visit_item_const(&mut self, i: &'ast syn::ItemConst) {
            if !is_cfg_test_attr(&i.attrs) {
                syn::visit::visit_item_const(self, i);
            }
        }
        fn visit_item_impl(&mut self, i: &'ast syn::ItemImpl) {
            if !is_cfg_test_attr(&i.attrs) {
                syn::visit::visit_item_impl(self, i);
            }
        }
        fn visit_macro(&mut self, m: &'ast syn::Macro) {
            if m.path.segments.last().is_some_and(|s| s.ident == "offset_of") {
                if let Some(ty) = first_type_ident_before_comma(m.tokens.clone()) {
                    let line = m.path.segments.last().map_or(1, |s| s.ident.span().start().line);
                    self.hits.push((ty, line));
                }
            } else {
                // Recurse into outer macro bodies such as `assert!(offset_of!(Foo, x) == 0)`.
                scan_token_stream_for_offset_of(m.tokens.clone(), &mut self.hits);
            }
        }
    }
    let mut visitor = OffsetOfVisitor { hits: Vec::new() };
    visitor.visit_file(ast);
    visitor.hits
}

fn scan_token_stream_for_offset_of(ts: TokenStream, hits: &mut Vec<(String, usize)>) {
    let trees: Vec<TokenTree> = ts.into_iter().collect();
    let mut i = 0usize;
    while i < trees.len() {
        match &trees[i] {
            TokenTree::Ident(id) if id == "offset_of" => {
                if matches!(trees.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!')
                    && let Some(TokenTree::Group(g)) = trees.get(i + 2)
                {
                    if let Some(ty) = first_type_ident_before_comma(g.stream()) {
                        hits.push((ty, id.span().start().line));
                    }
                    i += 3;
                    continue;
                }
            }
            TokenTree::Group(g) => {
                scan_token_stream_for_offset_of(g.stream(), hits);
            }
            _ => {}
        }
        i += 1;
    }
}

fn first_type_ident_before_comma(ts: TokenStream) -> Option<String> {
    let mut last_ident = None;
    for tt in ts {
        match tt {
            TokenTree::Punct(p) if p.as_char() == ',' => break,
            TokenTree::Ident(id) => last_ident = Some(id.to_string()),
            _ => {}
        }
    }
    last_ident
}

/// Runs all three `[INV:single-source-generated-abi]` rules across the live repository index.
pub fn check_single_source_generated_abi(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();

    // Collect all non-generated production C/C++ headers (including untracked files on disk).
    let mut headers = Vec::new();
    for rel in idx.live_files(&["packages", "hosts"]) {
        if is_non_generated_prod_header(&rel) {
            headers.push(rel);
        }
    }
    assert!(
        !headers.is_empty(),
        "[INV:single-source-generated-abi] scanner must visit production headers"
    );

    // Collect all Rust `#[repr(C)]` / `#[repr(<int>)]` `Nve*` types across production `packages/`.
    let mut rust_nve_types: BTreeMap<String, String> = BTreeMap::new();
    let mut rule_c_seen: BTreeSet<(String, String)> = BTreeSet::new();
    let mut rust_files_scanned = 0usize;

    for rel in idx.rs_files_under("packages") {
        if is_nve_spec_rs(&rel)
            || rel.contains(".generated.")
            || idx.is_test_tooling(&rel)
            || is_self_invariant_file(&rel)
        {
            continue;
        }
        let Some(parsed) = idx.parse_rust(&rel) else {
            continue;
        };
        rust_files_scanned += 1;
        collect_rust_repr_nve_types(&rel, &parsed.ast, &mut rust_nve_types);

        // Rule C: `offset_of!` in production Rust outside `packages/core/abi/`.
        if !is_rule_c_excluded_rust_path(&rel) && parsed.raw.contains("offset_of!") {
            let mut reported_types = BTreeSet::new();
            for (ty, line) in extract_rust_offset_of_targets(&parsed.ast) {
                rule_c_seen.insert((rel.clone(), ty.clone()));
                let allowed = RULE_C_ALLOWED_OFFSET_OF
                    .iter()
                    .any(|&(r, t)| r == rel && t == ty);
                if !allowed && reported_types.insert(ty.clone()) {
                    violations.push(Violation::new(
                        &rel,
                        line,
                        line_at(&parsed.raw, line),
                        format!(
                            "Hand-locked `offset_of!({ty}, ...)` outside `packages/core/abi` ([INV:single-source-generated-abi]); move FFI structs to `packages/core/abi` with `#[derive(NveAbi)]` or `packages/modules/<cap>/spec/*.nve.rs`"
                        ),
                    ));
                }
            }
        }
    }
    assert!(
        rust_files_scanned > 0 && !rust_nve_types.is_empty(),
        "[INV:single-source-generated-abi] scanner must visit production Rust ABI types"
    );

    // Rules A & B over every non-generated production header.
    let mut rule_a_seen_legacy: BTreeSet<String> = BTreeSet::new();
    let mut rule_b_seen_legacy: BTreeSet<(String, String)> = BTreeSet::new();

    for rel in &headers {
        let Some(content) = idx.read_text(rel) else {
            continue;
        };

        // Rule A
        let a_hits = scan_header_offsetof_asserts(rel, &content);
        if !a_hits.is_empty() {
            if RULE_A_LEGACY_HEADERS.contains(&rel.as_str()) {
                rule_a_seen_legacy.insert(rel.clone());
            } else {
                violations.extend(a_hits);
            }
        }

        // Rule B
        for (name, line) in extract_header_nve_definitions(&content) {
            if let Some(rust_rel) = rust_nve_types.get(&name) {
                let is_legacy = RULE_B_LEGACY_MIRRORS
                    .iter()
                    .any(|&(h, t)| h == rel && t == name);
                if is_legacy {
                    rule_b_seen_legacy.insert((rel.clone(), name));
                } else {
                    violations.push(Violation::new(
                        rel,
                        line,
                        line_at(&content, line),
                        format!(
                            "Hand-written C/C++ definition `{name}` duplicates Rust ABI type in `{rust_rel}` ([INV:single-source-generated-abi]); use `#[derive(NveAbi)]` in `packages/core/abi` or `spec/*.nve.rs` and `nve codegen abi`"
                        ),
                    ));
                }
            }
        }
    }

    // Stale-baseline checks: shrink-only allowlists must delete retired entries immediately.
    for &hdr in RULE_A_LEGACY_HEADERS {
        if !rule_a_seen_legacy.contains(hdr) {
            violations.push(Violation::new(
                hdr,
                0,
                hdr,
                "Stale `RULE_A_LEGACY_HEADERS` entry in `single_source_abi_guard.rs`: delete it ([INV:single-source-generated-abi])",
            ));
        }
    }
    for &(hdr, ty) in RULE_B_LEGACY_MIRRORS {
        if !rule_b_seen_legacy.contains(&(hdr.to_owned(), ty.to_owned())) {
            violations.push(Violation::new(
                hdr,
                0,
                ty,
                format!(
                    "Stale `RULE_B_LEGACY_MIRRORS` entry `({hdr}, {ty})` in `single_source_abi_guard.rs`: delete it ([INV:single-source-generated-abi])"
                ),
            ));
        }
    }
    for &(rs, ty) in RULE_C_ALLOWED_OFFSET_OF {
        if !rule_c_seen.contains(&(rs.to_owned(), ty.to_owned())) {
            violations.push(Violation::new(
                rs,
                0,
                ty,
                format!(
                    "Stale `RULE_C_ALLOWED_OFFSET_OF` entry `({rs}, {ty})` in `single_source_abi_guard.rs`: delete it ([INV:single-source-generated-abi])"
                ),
            ));
        }
    }

    violations
}

// ============================================================================
// Lightweight C/C++ token helpers (operating on comment/string-stripped code)
// ============================================================================

struct CTok {
    text: String,
    line: usize,
}

fn tokenize_c_code(code: &str) -> Vec<CTok> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut line = 1usize;
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line += 1;
            i += 1;
        } else if c.is_ascii_whitespace() {
            i += 1;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push(CTok {
                text: code[start..i].to_owned(),
                line,
            });
        } else {
            out.push(CTok {
                text: code[i..i + 1].to_owned(),
                line,
            });
            i += 1;
        }
    }
    out
}

fn skip_balanced_braces(tokens: &[CTok], open_idx: usize) -> usize {
    let mut i = open_idx;
    let mut depth = 0usize;
    while i < tokens.len() {
        if tokens[i].text == "{" {
            depth += 1;
        } else if tokens[i].text == "}" {
            depth -= 1;
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    tokens.len()
}

fn is_ident_word(s: &str) -> bool {
    let mut bs = s.bytes();
    bs.next().is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        && bs.all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn is_nve_type_name(s: &str) -> bool {
    s.starts_with("Nve")
        && s.as_bytes().get(3).is_some_and(u8::is_ascii_uppercase)
        && is_ident_word(s)
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn match_assert_keyword(code: &str, pos: usize) -> Option<(&'static str, usize)> {
    const KWS: &[&str] = &["NVE_STATIC_ASSERT", "static_assert", "_Static_assert"];
    let bytes = code.as_bytes();
    if pos > 0 && is_word_byte(bytes[pos - 1]) {
        return None;
    }
    for &kw in KWS {
        if code[pos..].starts_with(kw)
            && !bytes.get(pos + kw.len()).copied().is_some_and(is_word_byte)
        {
            return Some((kw, kw.len()));
        }
    }
    None
}

fn skip_ws(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    pos
}

fn contains_call_ident(haystack: &str, ident: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut pos = 0usize;
    while let Some(rel) = haystack[pos..].find(ident) {
        let start = pos + rel;
        let end = start + ident.len();
        let prev_ok = start == 0 || !is_word_byte(bytes[start - 1]);
        let next_ws = skip_ws(bytes, end);
        if prev_ok && bytes.get(next_ws) == Some(&b'(') {
            return true;
        }
        pos = end;
    }
    false
}

fn line_number_at(text: &str, byte_offset: usize) -> usize {
    1 + text.as_bytes()[..byte_offset.min(text.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
}
