//! Token- and AST-span source rewriting primitives for `nv add` (C1, H4, H5, M7).
//!
//! Every rewrite operates on exact UTF-8 byte ranges derived from `proc_macro2::Span` / `syn`
//! AST nodes so string literals, raw strings, char literals, comments, and `$crate::` macro
//! hygiene tokens are never corrupted.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Delimiter, LineColumn, Span, TokenStream, TokenTree};
use syn::spanned::Spanned;

use super::registry::RegistryFile;

/// Maps 1-based `(line, column)` `proc_macro2::LineColumn` coordinates to UTF-8 byte offsets.
#[doc(hidden)]
pub struct LineIndex {
    line_starts: Vec<usize>,
}

impl LineIndex {
    /// Builds a line-start offset index for `src`.
    pub fn new(src: &str) -> Self {
        let mut line_starts = vec![0usize];
        for (idx, b) in src.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(idx + 1);
            }
        }
        Self { line_starts }
    }

    /// Maps `lc` to a UTF-8 byte offset in `src`.
    pub fn offset(&self, src: &str, lc: LineColumn) -> usize {
        let line_idx = lc.line.saturating_sub(1);
        let Some(&start) = self.line_starts.get(line_idx) else {
            return src.len();
        };
        let line_end = self
            .line_starts
            .get(line_idx + 1)
            .copied()
            .unwrap_or(src.len());
        let slice = &src[start..line_end];
        let mut byte_off = 0usize;
        for (chars_seen, (idx, _)) in slice.char_indices().enumerate() {
            if chars_seen == lc.column {
                return start + idx;
            }
            byte_off = idx;
        }
        if lc.column == 0 {
            start
        } else {
            start
                + slice[byte_off..]
                    .chars()
                    .next()
                    .map_or(slice.len() - byte_off, char::len_utf8)
                + byte_off
        }
    }

    /// Returns `(start, end)` byte offsets for `span` in `src`.
    pub fn span_range(&self, src: &str, span: Span) -> (usize, usize) {
        (self.offset(src, span.start()), self.offset(src, span.end()))
    }

    /// Returns `(start, end)` byte offsets for `node` in `src`.
    pub fn spanned_range<T: Spanned>(&self, src: &str, node: &T) -> (usize, usize) {
        self.span_range(src, node.span())
    }
}

/// Applies non-overlapping byte-span replacements to `src` in a single linear pass.
///
/// If an edit is strictly nested inside an already-selected outer edit, the inner edit is skipped.
#[doc(hidden)]
pub fn apply_edits(src: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    if edits.is_empty() {
        return src.to_owned();
    }
    edits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));

    let mut out = String::with_capacity(src.len() + 64);
    let mut cursor = 0usize;
    for (start, end, replacement) in edits {
        if start < cursor || end < start || end > src.len() {
            continue;
        }
        out.push_str(&src[cursor..start]);
        out.push_str(&replacement);
        cursor = end;
    }
    out.push_str(&src[cursor..]);
    out
}

/// Expands a deletion span `(start, end)` to include leading indentation on its first line and the
/// single trailing newline when the span occupies whole lines.
#[doc(hidden)]
pub fn expand_whole_line_span(src: &str, start: usize, end: usize) -> (usize, usize) {
    let line_start = src[..start].rfind('\n').map_or(0, |i| i + 1);
    let leading_only_ws = src[line_start..start]
        .bytes()
        .all(|b| b == b' ' || b == b'\t');
    let next_start = if leading_only_ws { line_start } else { start };

    let mut next_end = end;
    let bytes = src.as_bytes();
    while next_end < bytes.len() && (bytes[next_end] == b' ' || bytes[next_end] == b'\t') {
        next_end += 1;
    }
    if next_end < bytes.len() && bytes[next_end] == b'\r' {
        next_end += 1;
    }
    if next_end < bytes.len() && bytes[next_end] == b'\n' {
        next_end += 1;
    }
    (next_start, next_end)
}

/// Inserts `insert` immediately after any leading `//!` inner doc-comment / blank-line header.
pub(crate) fn insert_after_inner_docs(src: &str, insert: &str) -> String {
    let mut split_at = 0usize;
    for line in src.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//!") || trimmed.is_empty() {
            split_at += line.len();
        } else {
            break;
        }
    }
    let mut out = String::with_capacity(src.len() + insert.len());
    out.push_str(&src[..split_at]);
    out.push_str(insert);
    out.push_str(&src[split_at..]);
    out
}

/// Parses `source` as a `proc_macro2::TokenStream`, runs `collect` to gather byte-span edits, and
/// applies them in a single linear pass.
fn rewrite_token_stream(
    source: &str,
    collect: impl FnOnce(&str, &LineIndex, TokenStream, &mut Vec<(usize, usize, String)>),
) -> String {
    let Ok(stream) = source.parse::<TokenStream>() else {
        return source.to_owned();
    };
    let index = LineIndex::new(source);
    let mut edits = Vec::new();
    collect(source, &index, stream, &mut edits);
    apply_edits(source, edits)
}

/// Rewrites root paths and imports without changing aliases, nested path segments or macro hygiene.
pub fn rewrite_ident_path(source: &str, from_ident: &str, to_path: &str) -> String {
    rewrite_token_stream(source, |src, index, stream, edits| {
        visit_path_roots(stream, false, &mut |root| {
            if root.ident != from_ident {
                return;
            }
            // An extern declaration cannot name a module. Change just its keywords so
            // visibility, attributes and comments between the tokens survive.
            if let Some((external, krate)) = root.extern_crate {
                let (start, end) = index.span_range(src, external);
                let (c, e) = index.span_range(src, krate);
                edits.push((start, end, "use".to_owned()));
                let c = if src[end..c].trim().is_empty() { end } else { c };
                edits.push((c, e, String::new()));
            }
            let mut path = to_path;
            if let Some((first, last)) = root.absolute {
                if external_root(to_path).is_none() {
                    let start = index.offset(src, first.start());
                    let end = index.offset(src, last.end());
                    edits.push((start, end, String::new()));
                } else {
                    path = path.trim_start_matches("::");
                }
            }
            let (s, e) = index.span_range(src, root.ident.span());
            let replacement = if root.bare && path.rsplit("::").next() != Some(from_ident) {
                format!("{path} as {from_ident}")
            } else {
                path.to_owned()
            };
            edits.push((s, e, replacement));
        });
    })
}

fn colons(tokens: &[TokenTree]) -> bool {
    matches!(tokens, [TokenTree::Punct(a), TokenTree::Punct(b), ..]
        if a.as_char() == ':' && a.spacing() == proc_macro2::Spacing::Joint && b.as_char() == ':')
}

/// Returns true for a path continuation, field access or macro variable, excluding ranges.
#[doc(hidden)]
pub fn is_preceded_by_path_sep(trees: &[TokenTree], i: usize) -> bool {
    let before = &trees[..i];
    matches!(before, [.., TokenTree::Punct(p)] if p.as_char() == '$')
        || (matches!(before, [.., TokenTree::Punct(p)] if p.as_char() == '.')
            && !matches!(before, [.., TokenTree::Punct(p), _] if p.as_char() == '.'))
        || (i >= 2 && colons(&before[i - 2..]))
}

struct PathRoot<'a> {
    ident: &'a proc_macro2::Ident,
    absolute: Option<(Span, Span)>,
    extern_crate: Option<(Span, Span)>,
    bare: bool,
}

/// Walk Rust paths once per pass, including paths inside unparsed macro bodies. Use groups
/// with a prefix contain only suffixes, whereas an unqualified group can import several crates.
fn visit_path_roots(stream: TokenStream, use_group: bool, visit: &mut impl FnMut(PathRoot<'_>)) {
    use TokenTree::{Group, Ident, Punct};
    let trees: Vec<_> = stream.into_iter().collect();
    for (i, token) in trees.iter().enumerate() {
        let before = &trees[..i];
        let after = &trees[i + 1..];
        let absolute = i >= 2 && colons(&before[i - 2..]);
        let prefix = if absolute { &before[..i - 2] } else { before };
        let imported = matches!(prefix.last(), Some(Ident(kw)) if kw == "use")
            || (use_group && (prefix.is_empty() || matches!(prefix.last(), Some(Punct(p)) if p.as_char() == ',')));
        if let Group(group) = token {
            if !absolute || group.delimiter() != Delimiter::Brace {
                visit_path_roots(group.stream(), imported, visit);
            }
            continue;
        }
        let Ident(ident) = token else { continue };
        if absolute {
            if !imported && matches!(prefix.last(), Some(Ident(_)) | Some(Group(_))) {
                continue;
            }
            if matches!(prefix.last(), Some(Punct(p)) if p.as_char() == '>') {
                continue;
            }
        } else if is_preceded_by_path_sep(&trees, i) {
            continue;
        }
        let extern_crate = match before {
            [.., Ident(e), Ident(c)] if e == "extern" && c == "crate" => Some((e.span(), c.span())),
            _ => None,
        };
        let qualified = colons(after);
        if qualified || imported || extern_crate.is_some() {
            visit(PathRoot {
                ident,
                absolute: absolute.then(|| (trees[i - 2].span(), trees[i - 1].span())),
                extern_crate,
                bare: !qualified && !matches!(after.first(), Some(Ident(kw)) if kw == "as"),
            });
        }
    }
}

pub(super) fn external_root(path: &str) -> Option<&str> {
    path.trim_start_matches("::")
        .split("::")
        .next()
        .filter(|root| !matches!(*root, "" | "crate" | "self" | "super"))
}

/// Returns the sorted Cargo crate names used by a built-in registry item.
pub fn scan_nativeview_crate_deps(files: &[RegistryFile]) -> Vec<String> {
    let mut crates = BTreeSet::new();
    for file in files {
        collect_nativeview_crates(&file.content, None, &mut crates);
    }
    crates.into_iter().collect()
}

pub(super) fn collect_nativeview_crates(source: &str, custom: Option<&str>, out: &mut BTreeSet<String>) {
    if let Ok(stream) = source.parse::<TokenStream>() {
        visit_path_roots(stream, false, &mut |root| {
            let name = root.ident.to_string();
            if name == "nativeview" || name.starts_with("nativeview_") || Some(name.as_str()) == custom {
                out.insert(name.replace('_', "-"));
            }
        });
    }
}

/// Maps a built-in component registry name to the public component functions exported from its
/// copied local module.
#[doc(hidden)]
pub fn local_component_exports(dep: &str) -> (&'static str, &'static [&'static str]) {
    match dep {
        "button" => ("button", &["Button"]),
        "badge" => ("badge", &["Badge"]),
        "card" => (
            "card",
            &[
                "Card",
                "CardHeader",
                "CardTitle",
                "CardDescription",
                "CardContent",
                "CardFooter",
            ],
        ),
        "input" => ("input", &["Input"]),
        "pin_input" | "pin-input" => ("pin_input", &["PinInput", "OtpInput"]),
        "separator" => ("separator", &["Separator"]),
        "progress" => ("progress", &["Progress"]),
        "gauge" => ("gauge", &["Gauge"]),
        "checkbox" => ("checkbox", &["Checkbox"]),
        "switch" => ("switch", &["Switch"]),
        "radio_group" | "radio-group" => ("radio_group", &["RadioGroup"]),
        "slider" => ("slider", &["Slider"]),
        "range_slider" | "range-slider" => ("range_slider", &["RangeSlider"]),
        "collapsible" => ("collapsible", &["Collapsible"]),
        "accordion" => ("accordion", &["Accordion", "AccordionItem", "Disclosure"]),
        "tabs" => ("tabs", &["TabsRoot", "TabList", "TabTrigger", "TabPanel"]),
        "sidebar" => (
            "sidebar",
            &[
                "SidebarLayout",
                "Sidebar",
                "SidebarHeader",
                "SidebarBody",
                "SidebarFooter",
                "SidebarGroup",
                "SidebarGroupLabel",
                "SidebarItem",
                "SidebarSubgroup",
                "SidebarTrigger",
                "SidebarContent",
                "SidebarSearchTrigger",
            ],
        ),
        "navbar" => ("navbar", &["Navbar"]),
        "toolbar" => ("toolbar", &["Toolbar", "ToolbarGroup"]),
        "dialog" => ("dialog", &["Dialog", "Modal"]),
        "alert_dialog" | "alert-dialog" => ("alert_dialog", &["AlertDialog"]),
        "popover" => ("popover", &["Popover"]),
        "sheet" => ("sheet", &["Sheet", "SheetDock"]),
        "drawer" => ("drawer", &["Drawer"]),
        "rounded_screen" | "rounded-screen" => ("rounded_screen", &["RoundedScreen"]),
        "select" => ("select", &["Select"]),
        "dropdown_menu" | "dropdown-menu" => ("dropdown_menu", &["DropdownMenu"]),
        "tooltip" => ("tooltip", &["Tooltip", "TooltipTrigger"]),
        "hover_card" | "hover-card" => ("hover_card", &["HoverCard"]),
        "toast" => ("toast", &["ToastViewport"]),
        "skeleton" => ("skeleton", &["Skeleton"]),
        "spinner" => ("spinner", &["Spinner"]),
        "empty_state" | "empty-state" => ("empty_state", &["EmptyState"]),
        "toggle" => ("toggle", &["Toggle", "ToggleGroup", "ToggleGroupItem"]),
        "password_input" | "password-input" => ("password_input", &["PasswordInput"]),
        "hold_to_confirm" | "hold-to-confirm" => ("hold_to_confirm", &["HoldToConfirm"]),
        "breadcrumb" => ("breadcrumb", &["Breadcrumb"]),
        "skip_link" | "skip-link" => ("skip_link", &["SkipLink"]),
        "linkified_text" | "linkified-text" => ("linkified_text", &["LinkifiedText"]),
        _ => ("", &[]),
    }
}

/// Rewrites `use nativeview_ui::{...};` imports inside copied `nativeview-blocks` items so any
/// component installed alongside the block via `registry_deps` is imported from the local copied
/// module (`super::super::<dep>::...`) instead of the library crate (H4).
pub fn rewrite_block_local_deps(
    source: &str,
    rel_path: &str,
    registry_deps: &[&str],
) -> String {
    if registry_deps.is_empty() {
        return source.to_owned();
    }
    let mut symbol_to_mod: BTreeMap<&str, &str> = BTreeMap::new();
    for &dep in registry_deps {
        let (mod_name, symbols) = local_component_exports(dep);
        if !mod_name.is_empty() {
            for &sym in symbols {
                symbol_to_mod.insert(sym, mod_name);
            }
        }
    }
    if symbol_to_mod.is_empty() {
        return source.to_owned();
    }

    let Ok(ast) = syn::parse_file(source) else {
        return source.to_owned();
    };
    let depth = rel_path.matches('/').count();
    let super_prefix = "super::".repeat(depth + 1);
    let index = LineIndex::new(source);
    let mut edits = Vec::new();

    for item in &ast.items {
        let syn::Item::Use(u) = item else {
            continue;
        };
        if !matches!(u.vis, syn::Visibility::Inherited) {
            continue;
        }
        let syn::UseTree::Path(root) = &u.tree else {
            continue;
        };
        if root.ident != "nativeview_ui" {
            continue;
        }

        let mut leaves = Vec::new();
        collect_flat_use_leaves(&root.tree, &mut Vec::new(), &mut leaves);

        let mut local_by_mod: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        let mut remaining_ui: Vec<String> = Vec::new();
        for (path_segs, display) in leaves {
            if path_segs.len() == 1
                && let Some(&mod_name) = symbol_to_mod.get(path_segs[0].as_str())
            {
                local_by_mod.entry(mod_name).or_default().push(display);
            } else {
                remaining_ui.push(display);
            }
        }

        if local_by_mod.is_empty() {
            continue;
        }

        let mut replacement = String::new();
        for (mod_name, mut syms) in local_by_mod {
            syms.sort();
            syms.dedup();
            if syms.len() == 1 {
                replacement.push_str(&format!("use {super_prefix}{mod_name}::{};\n", syms[0]));
            } else {
                replacement.push_str(&format!(
                    "use {super_prefix}{mod_name}::{{{}}};\n",
                    syms.join(", ")
                ));
            }
        }
        if !remaining_ui.is_empty() {
            if remaining_ui.len() == 1 {
                replacement.push_str(&format!("use nativeview_ui::{};\n", remaining_ui[0]));
            } else {
                replacement.push_str(&format!(
                    "use nativeview_ui::{{{}}};\n",
                    remaining_ui.join(", ")
                ));
            }
        }

        let (s, e) = index.spanned_range(source, u);
        let (ws, we) = expand_whole_line_span(source, s, e);
        edits.push((ws, we, replacement));
    }

    apply_edits(source, edits)
}

/// Flattens a `syn::UseTree` into `(path_segments, display_text)` leaf entries.
#[doc(hidden)]
pub fn collect_flat_use_leaves(
    tree: &syn::UseTree,
    prefix: &mut Vec<String>,
    out: &mut Vec<(Vec<String>, String)>,
) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            collect_flat_use_leaves(&p.tree, prefix, out);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            let mut full = prefix.clone();
            full.push(n.ident.to_string());
            let disp = full.join("::");
            out.push((full, disp));
        }
        syn::UseTree::Rename(r) => {
            let mut full = prefix.clone();
            full.push(r.ident.to_string());
            let disp = format!("{} as {}", full.join("::"), r.rename);
            out.push((full, disp));
        }
        syn::UseTree::Glob(_) => {
            let mut full = prefix.clone();
            full.push("*".to_owned());
            let disp = full.join("::");
            out.push((full, disp));
        }
        syn::UseTree::Group(g) => {
            for item in &g.items {
                collect_flat_use_leaves(item, prefix, out);
            }
        }
    }
}

/// Removes named top-level sections (`slots:`, `default_variants:`) from inside a `recipe! { ... }`
/// macro body using `proc_macro2` token spans (immune to comments and string literals).
pub(crate) fn strip_recipe_sections(recipe_src: &str, sections: &[&str]) -> String {
    rewrite_token_stream(recipe_src, |s, idx, stream, edits| {
        strip_recipe_sections_in_stream(s, idx, stream, sections, edits);
    })
}

fn strip_recipe_sections_in_stream(
    src: &str,
    index: &LineIndex,
    stream: TokenStream,
    sections: &[&str],
    edits: &mut Vec<(usize, usize, String)>,
) {
    let trees: Vec<TokenTree> = stream.into_iter().collect();
    let mut i = 0usize;
    while i < trees.len() {
        if let TokenTree::Group(g) = &trees[i] {
            if g.delimiter() == Delimiter::Brace {
                strip_recipe_sections_in_stream(src, index, g.stream(), sections, edits);
            }
            i += 1;
            continue;
        }
        if let TokenTree::Ident(id) = &trees[i]
            && sections.iter().any(|s| id == s)
            && matches!(trees.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == ':')
            && let Some(TokenTree::Group(body)) = trees.get(i + 2)
        {
            let start = index.offset(src, id.span().start());
            let end_span = if matches!(trees.get(i + 3), Some(TokenTree::Punct(p)) if p.as_char() == ',')
            {
                trees[i + 3].span()
            } else {
                body.span()
            };
            let end = index.offset(src, end_span.end());
            let (ws, we) = expand_whole_line_span(src, start, end);
            edits.push((ws, we, String::new()));
            i += 3;
            continue;
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_crate_rewrite_preserves_strings_comments_and_macro_hygiene() {
        let src = r##"
// crate::comment should stay untouched
/* block crate::comment stays untouched */
const A: &str = "crate::inside_string";
const B: &str = r#"crate::inside_raw_string"#;
macro_rules! m { () => { $crate::hygiene::foo() }; }
use crate::parts::FieldText;
use other::crate_like::Thing;
recipe! { struct R { variants: { variant: crate::ButtonVariant {} } } }
"##;
        let out = rewrite_ident_path(src, "crate", "nativeview_ui");
        assert!(out.contains("// crate::comment should stay untouched"), "{out}");
        assert!(out.contains("/* block crate::comment stays untouched */"), "{out}");
        assert!(out.contains("\"crate::inside_string\""), "{out}");
        assert!(out.contains("r#\"crate::inside_raw_string\"#"), "{out}");
        assert!(out.contains("$crate::hygiene::foo()"), "{out}");
        assert!(out.contains("use nativeview_ui::parts::FieldText;"), "{out}");
        assert!(out.contains("use other::crate_like::Thing;"), "{out}");
        assert!(out.contains("variant: nativeview_ui::ButtonVariant"), "{out}");
    }

    #[test]
    fn primitive_imports_preserve_bindings_and_only_rewrite_path_roots() {
        let rewrite = |src| rewrite_ident_path(src, "nativeview_primitives", "crate::controls");
        for (src, expected) in [
            ("use nativeview_primitives as prims;", "use crate::controls as prims;"),
            ("use nativeview_primitives;", "use crate::controls as nativeview_primitives;"),
            ("extern crate nativeview_primitives;", "use crate::controls as nativeview_primitives;"),
            ("pub extern crate nativeview_primitives as p;", "pub use crate::controls as p;"),
            ("use ::nativeview_primitives::c;", "use crate::controls::c;"),
            ("use ::nativeview_primitives as p;", "use crate::controls as p;"),
            ("use other::nativeview_primitives::c;", "use other::nativeview_primitives::c;"),
        ] {
            assert_eq!(rewrite(src), expected, "{src}");
        }
        let untouched = r##"// extern crate nativeview_primitives;
const S: &str = r#"use ::nativeview_primitives::c;"#;
/* use nativeview_primitives as prims; */
const T: &str = "use nativeview_primitives;";"##;
        assert_eq!(rewrite(untouched), untouched);
    }

    #[test]
    fn imports_and_reported_roots_agree_for_absolute_and_grouped_paths() {
        let src = r#"use ::nativeview_primitives::c;
use {nativeview_primitives as p, nativeview_ui::Button};
use other::{nativeview_primitives::Keep};
extern /* keep */ crate nativeview_primitives as alias;
const TEXT: &str = "use nativeview_phantom;";"#;
        let output = rewrite_ident_path(src, "nativeview_primitives", "::acme::headless");
        syn::parse_file(&output).unwrap();
        assert!(output.contains("use ::acme::headless::c;"), "{output}");
        assert!(output.contains("use {::acme::headless as p,"), "{output}");
        assert!(output.contains("use other::{nativeview_primitives::Keep};"), "{output}");
        assert!(output.contains("/* keep */"), "{output}");
        let mut crates = BTreeSet::new();
        collect_nativeview_crates(&output, Some("acme"), &mut crates);
        assert_eq!(crates.into_iter().collect::<Vec<_>>(), ["acme", "nativeview-ui"]);
    }

    #[test]
    fn block_local_dep_rewrite_routes_installed_components_locally() {
        let src = "use nativeview_ui::{Button, ButtonVariant, Card, CardHeader, Input};\n";
        let out = rewrite_block_local_deps(src, "blocks/auth_card.rs", &["card", "input", "button"]);
        assert!(out.contains("use super::super::button::Button;"), "{out}");
        assert!(out.contains("use super::super::card::{Card, CardHeader};"), "{out}");
        assert!(out.contains("use super::super::input::Input;"), "{out}");
        assert!(out.contains("use nativeview_ui::ButtonVariant;"), "{out}");
    }
}
