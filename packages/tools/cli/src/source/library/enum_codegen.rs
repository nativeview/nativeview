//! Codegen helpers for opening closed library enums and preserving `<Recipe>Slots` type
//! compatibility when converting an embedded `recipe! { pub struct <R> for ... }` to a
//! standalone `recipe! { pub struct <R> { ... } }`.

use nativeview_view_syntax::LexTables;

use crate::add::recipe_embed::extract_standalone_recipe;
use crate::add::rewrite::{LineIndex, apply_edits, expand_whole_line_span};

/// Replaces the embedded `recipe! { pub struct <R> for ... }` in `def_text` with a standalone
/// `recipe! { pub struct <R> { ... } }`, emits `impl From<<R>Slots> for <ui_crate>::recipes::<R>Slots`
/// (and wraps `<R>.resolve_slots(...)` calls with `From::from` so `CardSlots`, `CheckboxSlots`,
/// `NativeCheckboxMount`, and `CardSlotsContext` stay 100% type-compatible across all 22 copyable
/// components), and when the recipe's primary variant axis uses a closed library enum accepted as a
/// component prop, emits a local `pub enum <EnumName>` plus `From` + `IntoProp` interop impls.
pub(super) fn convert_for_recipe_and_open_enum(
    def_text: &str,
    recipe_name: &str,
    ui_crate: &str,
) -> Result<(String, Option<String>), String> {
    let mut standalone_recipe = extract_standalone_recipe(recipe_name, ui_crate)
        .ok_or_else(|| format!("recipe `{recipe_name}` not found in `nativeview-ui` catalog"))?;

    let slot_names = extract_recipe_slot_names(&standalone_recipe);
    let slots_from_impl = render_slots_from_impl(recipe_name, ui_crate, &slot_names);

    let axis_info = extract_primary_external_enum_axis(&standalone_recipe, ui_crate);
    let should_open_enum = axis_info
        .as_ref()
        .is_some_and(|info| component_uses_enum_prop(def_text, &info.enum_name));

    let mut opened_enum_name = None;
    let replacement_block = if should_open_enum && let Some(info) = axis_info {
        standalone_recipe = standalone_recipe.replace(
            &format!("{}: {}", info.axis_name, info.full_ty),
            &format!("{}: {}", info.axis_name, info.enum_name),
        );
        let needs_native_conv = def_text.contains("NativeButton::builder()")
            || def_text.contains("ToggleGroupContext::provide(");
        let enum_def = render_local_enum_def(&info, ui_crate, needs_native_conv);
        opened_enum_name = Some(info.enum_name);
        format!("{enum_def}\n{standalone_recipe}{slots_from_impl}")
    } else {
        format!("{standalone_recipe}{slots_from_impl}")
    };

    let mut out = replace_embedded_recipe_block(def_text, recipe_name, &replacement_block)?;
    if !slot_names.is_empty() {
        out = wrap_resolve_slots_into_ui_slots(&out, recipe_name, ui_crate);
    }
    if let Some(ref enum_name) = opened_enum_name {
        out = strip_enum_import(&out, enum_name);
        if out.contains("NativeButton::builder()") {
            out = rewrite_native_button_variant_prop(&out);
        }
        if out.contains("ToggleGroupContext::provide(") {
            out = rewrite_toggle_group_context_interop(&out, ui_crate);
        }
    }

    Ok((out, opened_enum_name))
}

struct ExternalEnumAxis {
    axis_name: String,
    full_ty: String,
    enum_name: String,
    variants: Vec<String>,
    default_variant: String,
}

fn extract_recipe_slot_names(recipe_src: &str) -> Vec<String> {
    let Ok(tables) = LexTables::tokenize(recipe_src) else {
        return Vec::new();
    };
    let lex = tables.lex(recipe_src);
    let mut slots = Vec::new();
    for i in 0..lex.len().saturating_sub(2) {
        if lex.is_ident(i, "slots") && lex.is_punct(i + 1, b':') && lex.is_punct(i + 2, b'{') {
            let close = lex.close(i + 2);
            for k in (i + 3)..close {
                if let Some(name) = lex.ident(k) {
                    slots.push(name.to_owned());
                }
            }
            break;
        }
    }
    slots
}

fn render_slots_from_impl(recipe_name: &str, ui_crate: &str, slots: &[String]) -> String {
    if slots.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    out.push_str(&format!(
        "\n\nimpl From<{recipe_name}Slots> for {ui_crate}::recipes::{recipe_name}Slots {{\n"
    ));
    out.push_str("    #[inline]\n");
    out.push_str(&format!("    fn from(s: {recipe_name}Slots) -> Self {{\n"));
    out.push_str("        Self {\n");
    for s in slots {
        out.push_str(&format!("            {s}: s.{s},\n"));
    }
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n");
    out
}

/// Wraps every `<RecipeName>.resolve_slots(<arg>)` call in `src` with
/// `<ui_crate>::recipes::<RecipeName>Slots::from(...)` so components passing resolved slots to
/// `CardSlots`, `CheckboxSlots`, `NativeCheckboxMount`, etc. compile without slot-struct mismatch.
fn wrap_resolve_slots_into_ui_slots(src: &str, recipe_name: &str, ui_crate: &str) -> String {
    let Ok(tables) = LexTables::tokenize(src) else {
        return src.to_owned();
    };
    let lex = tables.lex(src);
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let prefix = format!("{ui_crate}::recipes::{recipe_name}Slots::from(");
    let mut i = 0usize;
    while i + 3 < lex.len() {
        if lex.is_ident(i, recipe_name)
            && lex.is_punct(i + 1, b'.')
            && lex.is_ident(i + 2, "resolve_slots")
            && lex.is_punct(i + 3, b'(')
        {
            let close = lex.close(i + 3);
            let call_start = lex.tokens[i].start;
            let call_end = lex.tokens[close].end;
            let call_text = &src[call_start..call_end];
            edits.push((call_start, call_end, format!("{prefix}{call_text})")));
            i = close + 1;
            continue;
        }
        i += 1;
    }
    if edits.is_empty() {
        return src.to_owned();
    }
    apply_edits(src, edits)
}

fn extract_primary_external_enum_axis(
    recipe_src: &str,
    ui_crate: &str,
) -> Option<ExternalEnumAxis> {
    let tables = LexTables::tokenize(recipe_src).ok()?;
    let lex = tables.lex(recipe_src);
    let mut variants_brace = None;
    let mut default_variant_map: Vec<(String, String)> = Vec::new();

    for i in 0..lex.len() {
        if lex.is_ident(i, "variants") && lex.is_punct(i + 1, b':') && lex.is_punct(i + 2, b'{') {
            variants_brace = Some(i + 2);
        }
        if lex.is_ident(i, "default_variants")
            && lex.is_punct(i + 1, b':')
            && lex.is_punct(i + 2, b'{')
        {
            let close = lex.close(i + 2);
            let mut k = i + 3;
            while k + 2 < close {
                if let Some(a) = lex.ident(k)
                    && lex.is_punct(k + 1, b':')
                    && let Some(v) = lex.ident(k + 2)
                {
                    default_variant_map.push((a.to_owned(), v.to_owned()));
                    k += 3;
                    continue;
                }
                k += 1;
            }
        }
    }

    let vb = variants_brace?;
    let vb_close = lex.close(vb);
    let mut k = vb + 1;
    while k < vb_close {
        let Some(axis_name) = lex.ident(k) else {
            k += 1;
            continue;
        };
        if !lex.is_punct(k + 1, b':') {
            k += 1;
            continue;
        }
        let mut brace = k + 2;
        while brace < vb_close && !lex.is_punct(brace, b'{') {
            brace += 1;
        }
        if brace >= vb_close {
            break;
        }
        let axis_close = lex.close(brace);
        let ty_slice = recipe_src[lex.tokens[k + 2].start..lex.tokens[brace].start]
            .trim()
            .to_owned();
        if axis_name == "variant" && ty_slice.starts_with(ui_crate) {
            let enum_name = ty_slice.rsplit("::").next()?.trim().to_owned();
            let mut variants = Vec::new();
            let mut a = brace + 1;
            while a < axis_close {
                if let Some(v) = lex.ident(a)
                    && a + 2 < axis_close
                    && lex.is_punct(a + 1, b'=')
                    && lex.is_punct(a + 2, b'>')
                {
                    variants.push(v.to_owned());
                    a = lex.step_over(a + 3);
                    continue;
                }
                a = lex.step_over(a);
            }
            if !variants.is_empty() {
                let default_variant = default_variant_map
                    .iter()
                    .find(|(a, _)| a == axis_name)
                    .map(|(_, v)| v.clone())
                    .unwrap_or_else(|| variants[0].clone());
                return Some(ExternalEnumAxis {
                    axis_name: axis_name.to_owned(),
                    full_ty: ty_slice,
                    enum_name,
                    variants,
                    default_variant,
                });
            }
        }
        k = axis_close + 1;
    }
    None
}

fn component_uses_enum_prop(def_text: &str, enum_name: &str) -> bool {
    def_text.contains(&format!("Prop<{enum_name}>"))
        || def_text.contains(&format!("OptProp<{enum_name}>"))
        || def_text.contains(&format!(": {enum_name},"))
}

fn render_local_enum_def(
    info: &ExternalEnumAxis,
    ui_crate: &str,
    needs_native_conversion: bool,
) -> String {
    let view_crate = if ui_crate == "nativeview::ui" {
        "nativeview::view"
    } else {
        "nativeview_view"
    };
    let mut out = String::new();
    out.push_str("#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]\n");
    out.push_str(&format!("pub enum {} {{\n", info.enum_name));
    for v in &info.variants {
        if v == &info.default_variant {
            out.push_str("    #[default]\n");
        }
        out.push_str(&format!("    {v},\n"));
    }
    out.push_str("}\n\n");

    // Bidirectional interop with the library enum (`From` + `PropConvertFrom`) so static values,
    // reactive closures (`move || ...`), `LocalSignal`, `Signal`, `ReadSignal`, `Memo`, and
    // `Prop` of `<ui_crate>::<EnumName>` all convert seamlessly into `Prop<Self>` even when
    // sibling controls like `IconButton` coexist in the same crate.
    out.push_str(&format!(
        "impl From<{}> for {} {{\n",
        info.full_ty, info.enum_name
    ));
    out.push_str("    #[inline]\n");
    out.push_str(&format!("    fn from(v: {}) -> Self {{\n", info.full_ty));
    out.push_str("        match v {\n");
    for v in &info.variants {
        out.push_str(&format!(
            "            {}::{v} => Self::{v},\n",
            info.full_ty
        ));
    }
    out.push_str("            #[allow(unreachable_patterns)]\n");
    out.push_str(&format!(
        "            _ => Self::{},\n",
        info.default_variant
    ));
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");

    out.push_str(&format!(
        "impl {view_crate}::PropConvertFrom<{}> for {} {{\n",
        info.full_ty, info.enum_name
    ));
    out.push_str("    #[inline]\n");
    out.push_str(&format!(
        "    fn prop_convert_from(src: {}) -> Self {{\n",
        info.full_ty
    ));
    out.push_str("        src.into()\n");
    out.push_str("    }\n");
    out.push_str("}\n");

    if needs_native_conversion {
        out.push('\n');
        out.push_str(&format!("impl {} {{\n", info.enum_name));
        out.push_str(&format!(
            "    /// Maps this app-owned variant back to `{}` for OS-native leaf rendering.\n",
            info.full_ty
        ));
        out.push_str("    #[inline]\n");
        out.push_str(&format!(
            "    pub fn to_native_variant(self) -> {} {{\n",
            info.full_ty
        ));
        out.push_str("        match self {\n");
        for v in &info.variants {
            out.push_str(&format!(
                "            Self::{v} => {}::{v},\n",
                info.full_ty
            ));
        }
        out.push_str("            #[allow(unreachable_patterns)]\n");
        out.push_str(&format!(
            "            _ => {}::{},\n",
            info.full_ty, info.default_variant
        ));
        out.push_str("        }\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }
    out
}

fn replace_embedded_recipe_block(
    src: &str,
    recipe_name: &str,
    replacement: &str,
) -> Result<String, String> {
    let ast = syn::parse_file(src).map_err(|e| format!("failed to parse copied component: {e}"))?;
    let index = LineIndex::new(src);
    for item in &ast.items {
        let syn::Item::Macro(m) = item else { continue };
        if !m.mac.path.is_ident("recipe") {
            continue;
        }
        let (s, e) = index.spanned_range(src, m);
        if src[s..e].contains(&format!("struct {recipe_name}")) {
            return Ok(apply_edits(src, vec![(s, e, replacement.to_owned())]));
        }
    }
    Err(format!(
        "could not locate embedded `recipe! {{ ... struct {recipe_name} ... }}`"
    ))
}

fn strip_enum_import(src: &str, enum_name: &str) -> String {
    let Ok(ast) = syn::parse_file(src) else {
        return src.to_owned();
    };
    let index = LineIndex::new(src);
    let mut edits = Vec::new();
    for item in &ast.items {
        let syn::Item::Use(u) = item else { continue };
        let (s, e) = index.spanned_range(src, u);
        let stmt = &src[s..e];
        if !stmt.contains(enum_name) {
            continue;
        }
        if !stmt.contains('{') {
            let (ws, we) = expand_whole_line_span(src, s, e);
            edits.push((ws, we, String::new()));
            continue;
        }
        let updated = stmt
            .replace(&format!("{enum_name}, "), "")
            .replace(&format!(", {enum_name}"), "")
            .replace(&format!("{enum_name},"), "");
        if updated != stmt {
            edits.push((s, e, updated));
        }
    }
    apply_edits(src, edits)
}

fn rewrite_native_button_variant_prop(src: &str) -> String {
    let Some(start) = src.find("NativeButton::builder()") else {
        return src.to_owned();
    };
    let tail = &src[start..];
    let Some(rel) = tail.find(".variant(variant)") else {
        return src.to_owned();
    };
    let abs_start = start + rel;
    let abs_end = abs_start + ".variant(variant)".len();
    apply_edits(
        src,
        vec![(
            abs_start,
            abs_end,
            ".variant(Prop::Derived(Box::new(move || variant.get().to_native_variant())))"
                .to_owned(),
        )],
    )
}

fn rewrite_toggle_group_context_interop(src: &str, ui_crate: &str) -> String {
    let reactive = if ui_crate == "nativeview::ui" {
        "nativeview::reactive"
    } else {
        "nativeview_reactive"
    };
    let mut out = src.to_owned();
    let provide_needle = "ToggleGroupContext::provide(variant_copy, size_copy);";
    if out.contains(provide_needle) {
        let provide_repl = format!(
            "{{\n        {reactive}::provide_context(variant_copy);\n        let __nv_native_variant = Prop::Derived(Box::new(move || variant_copy.get().to_native_variant())).into_copy();\n        ToggleGroupContext::provide(__nv_native_variant, size_copy);\n    }}"
        );
        out = out.replacen(provide_needle, &provide_repl, 1);
    }
    let read_needle = "group_ctx.map_or(ToggleVariant::Default, |c| c.variant.get())";
    if out.contains(read_needle) {
        let read_repl = format!(
            "{reactive}::try_use_context::<{reactive}::CopyProp<ToggleVariant>>().map_or_else(|| group_ctx.map_or(ToggleVariant::Default, |c| c.variant.get().into()), |v| v.get())"
        );
        out = out.replacen(read_needle, &read_repl, 1);
    }
    out
}

/// Qualifies an unqualified `<EnumName>::<VariantName>` inside the call starting at `call_offset`
/// to `<local_mod_path>::<EnumName>::<VariantName>` (used when the call-site file keeps
/// `nativeview_ui::ButtonVariant` imported for sibling consumers such as `IconButton`).
pub(super) fn qualify_call_site_enum_variant(
    src: &str,
    call_offset: usize,
    enum_name: &str,
    variant_name: &str,
    local_mod_path: &str,
) -> Option<String> {
    let tables = LexTables::tokenize(src).ok()?;
    let lex = tables.lex(src);
    let start_tok = lex.tokens.partition_point(|t| t.start < call_offset);
    // Find the `(` of the call (supporting both `Comp(...)` and `Comp::builder()...`).
    let mut paren = None;
    let mut k = start_tok;
    while k < lex.len() && k < start_tok + 8 {
        if lex.is_punct(k, b'(') {
            paren = Some(k);
            break;
        }
        if lex.is_punct(k, b';') || lex.is_punct(k, b'{') {
            break;
        }
        k += 1;
    }
    let scan_end = match paren {
        Some(open) => lex.close(open),
        None => (start_tok + 40).min(lex.len()),
    };

    let mut edits = Vec::new();
    let mut i = start_tok;
    while i + 3 < scan_end {
        if lex.is_ident(i, enum_name)
            && lex.is_punct(i + 1, b':')
            && lex.is_punct(i + 2, b':')
            && lex.is_ident(i + 3, variant_name)
        {
            let already_qualified =
                i >= 2 && lex.is_punct(i - 1, b':') && lex.is_punct(i - 2, b':');
            if !already_qualified {
                let s = lex.tokens[i].start;
                edits.push((s, s, format!("{local_mod_path}::")));
            }
            i += 4;
            continue;
        }
        i += 1;
    }
    if edits.is_empty() {
        return None;
    }
    Some(apply_edits(src, edits))
}
