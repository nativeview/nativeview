//! Deriving the first variant of a `#[component]` and adding further variants to a `recipe!`.
//!
//! Every edit preserves comments and surrounding formatting and bundles all affected files
//! (definition file, enum file, re-export files, and call-site file) into one atomic
//! [`Project::apply_step`](crate::Project::apply_step) so a single `undo` restores every byte.

mod closures;
mod derive;
mod enum_match;
mod extend;
mod imports;
mod recipe_parse;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nativeview_view_syntax::{is_macro_rules_at, is_rust_keyword, ByteSpan, Lex, LexTables, SyntaxError};

use crate::change::{display_position, Change, Patch};
use crate::edit::EditError;
use crate::project::{DiskOp, Project, StepOp};

pub(crate) use extend::recipe_arm_at;

/// A style expression inside a component that stays shared across all variants
/// (`TypedStyle` builder chains, helper functions, `const` styles, or dynamic props).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedStyle {
    /// Byte offset in the component's definition file (in the post-edit text for [`VariantAdded`],
    /// or in the current text for [`shared_styles`]).
    pub offset: usize,
    /// 1-based line number in the component's definition file.
    pub line: u32,
    /// 1-based rustc display-width column in the component's definition file.
    pub col: u32,
    /// First line of source code of the shared expression.
    pub code: String,
}

/// Result of deriving a first variant or adding another variant to a component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantAdded {
    /// Name of the `#[component]` function (e.g. `"KpiCard"`).
    pub component: String,
    /// Name of the `recipe!` struct (e.g. `"KpiCardRecipe"`).
    pub recipe: String,
    /// Prop / variant axis name (e.g. `"variant"` or `"look"`).
    pub axis: String,
    /// Enum type name (e.g. `"KpiCardVariant"` or an app-defined enum name).
    pub enum_name: String,
    /// Name of the newly created variant (e.g. `"Compact"`).
    pub variant: String,
    /// `true` when this created a new `recipe!`, `false` when it extended an existing one.
    pub created_recipe: bool,
    /// Style expressions inside the component that stayed shared across variants.
    pub shared: Vec<SharedStyle>,
    /// Disk operations produced by applying the single atomic [`Project`] step.
    pub disk_ops: Vec<DiskOp>,
}

/// Parsed boundaries of one `#[component] fn ... { ... }` item in source text.
#[derive(Debug, Clone)]
pub(crate) struct ComponentFn {
    /// Byte offset where the outer attributes (including `///` doc comments) begin.
    pub(crate) item_start: usize,
    /// Raw visibility text (`""`, `"pub "`, `"pub(crate) "`, etc.).
    pub(crate) vis_prefix: String,
    /// Function name identifier.
    pub(crate) name: String,
    /// Byte span of the function name identifier.
    pub(crate) name_span: ByteSpan,
    /// Token index of `(` opening the parameter list.
    pub(crate) params_open: usize,
    /// Token index of `)` closing the parameter list.
    pub(crate) params_close: usize,
    /// Token index of `{` opening the function body.
    pub(crate) body_open: usize,
    /// Token index of `}` closing the function body.
    pub(crate) body_close: usize,
}

/// Validates that `name` is a valid PascalCase Rust enum variant identifier.
pub(crate) fn validate_variant_name(name: &str) -> Result<(), EditError> {
    if name.is_empty() {
        return Err(EditError::Variant("variant name cannot be empty".into()));
    }
    if is_rust_keyword(name) || matches!(name, "Self" | "self" | "super" | "crate") {
        return Err(EditError::Variant(format!("`{name}` is a Rust keyword and cannot be a variant name")));
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap();
    if !first.is_ascii_uppercase() || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(EditError::Variant(format!(
            "variant name must be a PascalCase Rust identifier (e.g. `Compact`), got `{name}`"
        )));
    }
    if syn::parse_str::<syn::Ident>(name).is_err() {
        return Err(EditError::Variant(format!("`{name}` is not a valid Rust identifier")));
    }
    Ok(())
}

/// Returns the byte offset of the name of the `#[component]` function enclosing `offset`, if any.
pub fn enclosing_component(text: &str, offset: usize) -> Option<usize> {
    let tables = LexTables::tokenize(text).ok()?;
    let lex = tables.lex(text);
    find_all_components(&lex)
        .into_iter()
        .find(|c| offset >= c.item_start && offset <= lex.tokens[c.body_close].end)
        .map(|c| c.name_span.start)
}

/// Returns style expressions in the `#[component]` at `def_offset` that remain shared across
/// variants (`TypedStyle` chains, helper functions, `const` styles, dynamic `style:` / `class:`).
pub fn shared_styles(text: &str, def_offset: usize) -> Vec<SharedStyle> {
    let Ok(tables) = LexTables::tokenize(text) else { return Vec::new() };
    let lex = tables.lex(text);
    let Some(comp) = locate_component(&lex, def_offset).ok() else { return Vec::new() };
    derive::collect_shared_styles(&lex, &comp)
}

impl Project {
    /// Derives the first variant (emitting a new `recipe!`) or adds another variant to an existing
    /// `recipe!` for the `#[component]` at `(def_path, def_offset)`, optionally switching
    /// `call_site` to the new variant and updating `use` / `pub use` imports across tracked files.
    ///
    /// All file edits are applied as a single atomic [`Project::apply_step`] so one `undo` restores
    /// every byte across every file.
    pub fn add_variant(
        &mut self,
        def_path: &Path,
        def_offset: usize,
        call_site: Option<(&Path, usize)>,
        variant_name: &str,
    ) -> Result<VariantAdded, EditError> {
        validate_variant_name(variant_name)?;
        let def_doc = self
            .document(def_path)
            .ok_or_else(|| EditError::MissingFile(def_path.to_path_buf()))?;
        let def_text = def_doc.text().to_owned();
        let tables =
            LexTables::tokenize(&def_text).map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
        let lex = tables.lex(&def_text);
        let comp = locate_component(&lex, def_offset)?;

        let existing_recipe = extend::find_component_recipe(self, def_path, &lex, &comp);

        let mut file_changes: BTreeMap<PathBuf, Vec<Change>> = BTreeMap::new();
        let (recipe_name, axis, enum_name, created_recipe, shared_raw) = if let Some(found) = existing_recipe {
            let active_at_call = call_site.and_then(|(use_path, use_off)| {
                let use_text = self.document(use_path)?.text();
                imports::active_variant_at_call(use_text, use_off, &found.recipe)
            });
            let plan = extend::plan_extend_recipe(
                self,
                def_path,
                &lex,
                &comp,
                found,
                variant_name,
                active_at_call.as_deref(),
            )?;
            for (path, changes) in plan.file_changes {
                file_changes.entry(path).or_default().extend(changes);
            }
            let shared = derive::collect_shared_styles(&lex, &comp);
            (plan.recipe, plan.axis, plan.enum_name, false, shared)
        } else {
            let plan = derive::plan_first_variant(&lex, &comp, variant_name)?;
            file_changes.entry(def_path.to_path_buf()).or_default().extend(plan.changes);
            (plan.recipe, plan.axis, plan.enum_name, true, plan.shared)
        };

        // Build the definition patch first so we can map shared style offsets to post-edit positions.
        let def_patch = file_changes
            .get(def_path)
            .map(|cs| Patch::new(cs.clone()))
            .unwrap_or_default();

        // Optionally switch the call site and propagate `use` / `pub use` imports.
        if let Some((use_path, use_offset)) = call_site {
            let wire_changes = imports::plan_call_site_and_imports(
                self,
                def_path,
                &comp.name,
                &axis,
                &enum_name,
                variant_name,
                use_path,
                use_offset,
            )?;
            for (path, changes) in wire_changes {
                file_changes.entry(path).or_default().extend(changes);
            }
        }

        let mut ops: Vec<StepOp> = Vec::with_capacity(file_changes.len());
        for (path, changes) in file_changes {
            if changes.is_empty() {
                continue;
            }
            let patch = Patch::new(changes);
            ops.push(StepOp::Edited { path, patch });
        }

        let disk_ops = self.apply_step(ops)?;

        // Map shared-style byte offsets to the post-edit definition text.
        let post_def_text = self.document(def_path).map(|d| d.text()).unwrap_or(&def_text);
        let shared = shared_raw
            .into_iter()
            .map(|s| {
                let mapped = def_patch.map(s.offset).unwrap_or(s.offset).min(post_def_text.len());
                let (line, col) = display_position(post_def_text, mapped);
                SharedStyle { offset: mapped, line, col, code: s.code }
            })
            .collect();

        Ok(VariantAdded {
            component: comp.name,
            recipe: recipe_name,
            axis,
            enum_name,
            variant: variant_name.to_owned(),
            created_recipe,
            shared,
            disk_ops,
        })
    }
}

/// Locates the `#[component]` function at `offset`, refusing macro-generated components clearly.
pub(crate) fn locate_component(lex: &Lex<'_>, offset: usize) -> Result<ComponentFn, EditError> {
    let comps = find_all_components(lex);
    if let Some(comp) = comps.into_iter().find(|c| {
        let header_end = lex.tokens[c.params_open].start;
        offset >= c.item_start && offset <= header_end
    }) {
        return Ok(comp);
    }
    if is_inside_or_at_macro(lex, offset) {
        return Err(EditError::Variant(
            "cannot derive a variant for a macro-generated component".into(),
        ));
    }
    Err(EditError::Variant("no `#[component]` function found at this place".into()))
}

/// Whether `offset` starts at or sits inside a macro invocation (`foo!(...)`) or `macro_rules!`.
fn is_inside_or_at_macro(lex: &Lex<'_>, offset: usize) -> bool {
    let mut i = 0usize;
    while i < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, i, lex.len()) {
            let start = lex.tokens[i].start;
            let end = lex.tokens[behind.saturating_sub(1)].end;
            if offset >= start && offset < end {
                return true;
            }
            i = behind;
            continue;
        }
        // Path followed by `!` and a delimiter `(...)` / `[...]` / `{...}`.
        if lex.ident(i).is_some() {
            let mut end_path = i + 1;
            while end_path + 2 < lex.len()
                && lex.is_punct(end_path, b':')
                && lex.is_punct(end_path + 1, b':')
                && lex.ident(end_path + 2).is_some()
            {
                end_path += 3;
            }
            if end_path + 1 < lex.len()
                && lex.is_punct(end_path, b'!')
                && matches!(lex.punct_byte(end_path + 1), Some(b'(' | b'[' | b'{'))
            {
                let close = lex.close(end_path + 1);
                let start = lex.tokens[i].start;
                let end = lex.tokens[close].end;
                if offset >= start && offset < end {
                    return true;
                }
                i = close + 1;
                continue;
            }
        }
        i += 1;
    }
    false
}

/// Finds all real (non-macro-generated) `#[component]` functions in `lex` (including inside `mod`).
pub(crate) fn find_all_components(lex: &Lex<'_>) -> Vec<ComponentFn> {
    let mut out = Vec::new();
    scan_items_for_components(lex, 0, lex.len(), &mut out);
    out
}

fn scan_items_for_components(lex: &Lex<'_>, start: usize, end: usize, out: &mut Vec<ComponentFn>) {
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            i = behind;
            continue;
        }
        // Skip macro invocations (`foo! { ... }`, `view! { ... }`, `recipe! { ... }`).
        if lex.ident(i).is_some() {
            let mut p = i + 1;
            while p + 2 < end
                && lex.is_punct(p, b':')
                && lex.is_punct(p + 1, b':')
                && lex.ident(p + 2).is_some()
            {
                p += 3;
            }
            if p + 1 < end
                && lex.is_punct(p, b'!')
                && matches!(lex.punct_byte(p + 1), Some(b'(' | b'[' | b'{'))
            {
                i = lex.close(p + 1) + 1;
                continue;
            }
        }
        // Recurse into inline `mod foo { ... }`.
        if lex.is_ident(i, "mod") && i + 2 < end && lex.ident(i + 1).is_some() && lex.is_punct(i + 2, b'{') {
            let close = lex.close(i + 2);
            scan_items_for_components(lex, i + 3, close, out);
            i = close + 1;
            continue;
        }
        // Check attribute run for `#[component]` (or `#[...::component]`).
        if lex.is_punct(i, b'#') && lex.is_punct(i + 1, b'[') {
            let attrs_token = i;
            let mut has_component = false;
            let mut cur = i;
            while cur + 1 < end && lex.is_punct(cur, b'#') && lex.is_punct(cur + 1, b'[') {
                let close = lex.close(cur + 1);
                if is_component_attr(lex, cur + 2, close) {
                    has_component = true;
                }
                cur = close + 1;
            }
            if has_component
                && let Some(comp) = parse_component_after_attrs(lex, attrs_token, cur, end)
            {
                let next_i = comp.body_close + 1;
                out.push(comp);
                i = next_i;
                continue;
            }
            i = cur;
            continue;
        }
        if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
            i = lex.close(i) + 1;
        } else {
            i += 1;
        }
    }
}

fn is_component_attr(lex: &Lex<'_>, start: usize, end: usize) -> bool {
    if start >= end {
        return false;
    }
    // `#[component]` or `#[component(...)]` or `#[nativeview_view::component]`
    let mut cur = start;
    let mut last_ident = None;
    while cur < end {
        if let Some(id) = lex.ident(cur) {
            last_ident = Some(id);
            cur += 1;
            if cur + 1 < end && lex.is_punct(cur, b':') && lex.is_punct(cur + 1, b':') {
                cur += 2;
                continue;
            }
        }
        break;
    }
    last_ident == Some("component") && (cur == end || lex.is_punct(cur, b'('))
}

fn parse_component_after_attrs(
    lex: &Lex<'_>,
    attrs_token: usize,
    mut cur: usize,
    end: usize,
) -> Option<ComponentFn> {
    let vis_start = lex.tokens.get(cur)?.start;
    let mut vis_end = vis_start;
    if cur < end && lex.is_ident(cur, "pub") {
        cur += 1;
        if cur < end && lex.is_punct(cur, b'(') {
            cur = lex.close(cur) + 1;
        }
        vis_end = lex.tokens[cur - 1].end;
    }
    let vis_prefix = if vis_end > vis_start {
        format!("{} ", &lex.src[vis_start..vis_end])
    } else {
        String::new()
    };
    while cur < end && matches!(lex.ident(cur), Some("async" | "unsafe" | "const")) {
        cur += 1;
    }
    if cur + 1 >= end || !lex.is_ident(cur, "fn") {
        return None;
    }
    let name_tok = cur + 1;
    let name = lex.ident(name_tok)?.to_owned();
    let name_span = lex.span(name_tok);
    // Find `(` outside generic `<...>`.
    let mut p = name_tok + 1;
    let mut angles = 0usize;
    while p < end {
        match lex.punct_byte(p) {
            Some(b'<') => angles += 1,
            Some(b'>') if p > 0 && !lex.is_punct(p - 1, b'-') => angles = angles.saturating_sub(1),
            Some(b'(') if angles == 0 => break,
            _ => {}
        }
        p = lex.step_over(p);
    }
    if p >= end || !lex.is_punct(p, b'(') {
        return None;
    }
    let params_open = p;
    let params_close = lex.close(params_open);
    // Find body `{` after return type / where clause.
    let mut b = params_close + 1;
    while b < end && !lex.is_punct(b, b'{') {
        if lex.is_punct(b, b';') {
            return None;
        }
        b = lex.step_over(b);
    }
    if b >= end || !lex.is_punct(b, b'{') {
        return None;
    }
    let body_open = b;
    let body_close = lex.close(body_open);
    let item_start = doc_block_start(lex, attrs_token);
    Some(ComponentFn {
        item_start,
        vis_prefix,
        name,
        name_span,
        params_open,
        params_close,
        body_open,
        body_close,
    })
}

/// Byte offset of the start of any contiguous `///` doc comments directly above `token`, or the
/// start of `token`'s line if none.
pub(crate) fn doc_block_start(lex: &Lex<'_>, token: usize) -> usize {
    let tok_start = lex.tokens[token].start;
    let prev_end = token.checked_sub(1).map_or(0, |i| lex.tokens[i].end);
    let line_start = lex.src[..tok_start].rfind('\n').map_or(0, |i| i + 1);
    if line_start <= prev_end {
        return tok_start;
    }
    // Walk upwards through contiguous `///` lines immediately above `line_start`.
    let mut start = line_start;
    let mut cursor = line_start;
    while cursor > prev_end {
        let prev_nl = lex.src[..cursor - 1].rfind('\n').map_or(0, |i| i + 1);
        let line = &lex.src[prev_nl..cursor];
        if line.trim_start().starts_with("///") {
            start = prev_nl;
            cursor = prev_nl;
        } else {
            break;
        }
    }
    start
}

/// Leading indentation of the line containing `offset`.
pub(crate) fn line_indent(src: &str, offset: usize) -> &str {
    let ls = src[..offset].rfind('\n').map_or(0, |i| i + 1);
    let rest = &src[ls..];
    let n = rest.bytes().take_while(|b| *b == b' ' || *b == b'\t').count();
    &rest[..n]
}

/// Line ending style used in `src` (`"\r\n"` or `"\n"`).
pub(crate) fn detect_newline(src: &str) -> &'static str {
    if src.contains("\r\n") { "\r\n" } else { "\n" }
}

/// Converts `snake_case` to `PascalCase`, matching `nativeview-style-macros`.
pub(crate) fn to_pascal_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for part in s.split(['_', '-']).filter(|p| !p.is_empty()) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() { "Variant".to_owned() } else { out }
}

/// Generated enum name for `recipe! { struct <recipe_name> { variants: { <axis>: { ... } } } }`.
pub(crate) fn generated_enum_name(recipe_name: &str, axis_name: &str) -> String {
    let stem = recipe_name
        .strip_suffix("Recipe")
        .filter(|s| !s.is_empty())
        .unwrap_or(recipe_name);
    format!("{stem}{}", to_pascal_case(axis_name))
}

/// Collects all parameter names and local variable bindings inside `comp` to detect name collisions.
pub(crate) fn component_bound_names(lex: &Lex<'_>, comp: &ComponentFn) -> Vec<String> {
    let mut names = Vec::new();
    // 1. Function parameter names.
    if let Some(ps) = crate::signature::params(lex.src, comp.name_span.start) {
        names.extend(ps.into_iter().map(|p| p.name));
    }
    // 2. Local bindings (`let <name>`, `let mut <name>`, `for <name> in`, closure `|<name>|`).
    let mut i = comp.body_open + 1;
    while i < comp.body_close {
        if lex.is_ident(i, "let") || lex.is_ident(i, "for") {
            let mut j = i + 1;
            if lex.is_ident(j, "mut") {
                j += 1;
            }
            if let Some(id) = lex.ident(j) {
                names.push(id.to_owned());
            }
        }
        i += 1;
    }
    names
}

/// Builds a [`Change`] inserting `#[prop(default)] <axis>: <enum_name>` into `comp`'s parameter list.
pub(crate) fn insert_variant_prop_change(
    lex: &Lex<'_>,
    comp: &ComponentFn,
    axis: &str,
    enum_name: &str,
) -> Change {
    let src = lex.src;
    let open = lex.tokens[comp.params_open].end;
    let close = lex.tokens[comp.params_close].start;
    let prop_text = format!("#[prop(default)] {axis}: {enum_name}");
    if comp.params_open + 1 == comp.params_close {
        return Change::new(open..open, prop_text);
    }
    let last_tok = comp.params_close - 1;
    let has_trailing_comma = lex.is_punct(last_tok, b',');
    let last_content_tok = if has_trailing_comma { last_tok - 1 } else { last_tok };
    let last_end = lex.tokens[last_content_tok].end;
    let between = &src[open..close];
    let is_multiline = between.contains('\n');
    if !is_multiline {
        return if has_trailing_comma {
            Change::new(lex.tokens[last_tok].end..lex.tokens[last_tok].end, format!(" {prop_text}"))
        } else {
            Change::new(last_end..last_end, format!(", {prop_text}"))
        };
    }
    let nl = detect_newline(src);
    let first_param_start = lex.tokens[comp.params_open + 1].start;
    let indent = line_indent(src, first_param_start);
    if has_trailing_comma {
        let comma_end = lex.tokens[last_tok].end;
        Change::new(comma_end..comma_end, format!("{nl}{indent}{prop_text},"))
    } else {
        Change::new(last_end..last_end, format!(",{nl}{indent}{prop_text}"))
    }
}
