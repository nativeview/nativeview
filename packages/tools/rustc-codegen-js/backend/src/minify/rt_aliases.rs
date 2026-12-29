//! Short top-level aliases for hot `__rt.*` helpers in minified output (`js-minify=on`).
//!
//! Emits a compact prelude immediately after any leading comments and ES module `import`
//! statements:
//! - Immutable function helpers (`sp_alloc`, `lin_copy`, `sp_restore`, `handle_of`, `from_handle`,
//!   `lin_load_slice`, `lin_store_slice`, etc.) are bound once via `const $x = $r.<helper>`.
//! - Live linear-memory views (`DV`, `U8`) are bound to `let` slots kept in sync with
//!   `ArrayBuffer` init and growth via `$r._on_views((_0,_1)=>{$d=_0;$u=_1})`.
//! - Remaining `__rt.<prop>` accesses (`sp`, `__wbg_*`, etc.) share the short `$r` alias.
//!
//! All alias names live in the `$` namespace (disjoint from minified locals) and are emitted
//! before [`item_renames`] runs, so `item_renames` sees them in the corpus and never assigns a
//! colliding item name.

use std::collections::{BTreeMap, BTreeSet};

use super::{IdentKind, Names, for_each_ident_kind};

/// Immutable function properties on `__rt` that never depend on `this` and are bound once at
/// runtime shim load time. Mutable fields (`sp`, `DV`, `U8`, `_ls`, `__wbg_*`) are deliberately
/// excluded from this table (`DV`/`U8` use `_on_views` instead).
const IMMUTABLE_RT_HELPERS: &[&str] = &[
    "sp_alloc",
    "lin_copy",
    "sp_restore",
    "handle_of",
    "from_handle",
    "from_handle_slot",
    "lin_load_slice",
    "lin_store_slice",
    "lin_load_str",
    "lin_write_bytes",
    "lin_slot",
    "lin_tag_slot",
    "lin_zst_enum",
    "lin_niche_enum",
    "lin_load_niche",
    "lin_store_niche",
    "lin_slice",
    "lin_array_view",
    "lin_static",
    "lin_eq",
    "lin_compare_bytes",
    "lin_obj_get",
    "lin_obj_set",
    "ptr_off",
    "to_linear",
    "shallow_copy",
    "clone_val",
    "u",
    "box",
    "box_new",
    "rc_from_raw",
    "slice",
    "slice_ptr",
    "slice_slot",
    "as_str",
    "str_bytes",
    "str_len",
    "str_as_str",
    "str_from_str",
    "str_push_str",
    "str_push_char",
    "str_into_raw",
    "vec_alloc",
    "vec_alloc_zeroed",
    "vec_realloc",
    "vec_dealloc",
    "vec_ptr",
    "vec_from_raw",
    "vec_clear_slot",
    "hmap_new",
    "hmap_len",
    "hmap_clear",
    "hmap_dget",
    "hmap_dset",
    "hmap_ddel",
    "hmap_wrap_key",
    "hmap_dset_tok",
    "hmap_ddel_tok",
    "hmap_blen",
    "hmap_bget",
    "hmap_bpush",
    "hmap_bdel",
    "hmap_bpush_tok",
    "hmap_bdel_tok",
    "hmap_entries",
    "hmap_pairs",
    "hmap_del_kp",
    "hmap_arr_len",
    "hmap_arr_get",
    "hmap_typeid",
    "offset",
    "ptr_eq",
    "ptr_cmp",
    "js_abort",
    "unwindow_slice",
    "copy_nonoverlapping",
    "fat_field_ptr",
    "tail_rec",
    "read_u64",
    "read_i64",
    "overwrite",
    "b64",
    "b64a",
    "utf8",
    "lin_alloc",
    "lin_alloc_zeroed",
    "lin_dealloc",
    "lin_realloc",
    "addr",
    "unscale",
    "scale",
    "unwindow",
    "window",
    "chunk_slice",
    "erase",
    "copy",
    "bytes_str",
    "subslice",
    "tail_slice",
    "unref",
    "retype",
    "retype_rc",
    "alloc",
    "alloc_zeroed",
    "dealloc",
    "realloc",
    "offset_from",
    "f2i",
    "f2i_big",
    "f32_u32",
    "f32_i32",
    "u32_f32",
    "f64_u64",
    "f64_i64",
    "u64_f64",
    "ctpop",
    "bitreverse",
    "copysign",
    "carrying_mul_add",
    "align_offset",
    "dyn_field",
    "from_addr",
    "compare_bytes",
    "write_bytes",
    "read_array",
    "write_array",
    "swap",
    "thin",
    "map_new",
    "map_get",
    "map_set",
    "map_del",
    "map_has",
    "map_len",
    "map_clear",
    "map_keys",
];

/// Static JS builtin methods that never depend on `this` and are frequently emitted in arithmetic
/// and BigInt masking (`BigInt.asUintN(64, x)`, `Math.imul(a, b)`, `Math.fround(x)`).
const IMMUTABLE_BUILTIN_METHODS: &[(&str, &str)] = &[
    ("BigInt", "asUintN"),
    ("BigInt", "asIntN"),
    ("Math", "imul"),
    ("Math", "fround"),
];

#[derive(Clone, Copy)]
struct RtSite<'a> {
    rt_start: usize,
    prop_end: usize,
    /// `"__rt"` for runtime shim accesses, or `"BigInt"` / `"Math"` for static builtin methods.
    root: &'a str,
    prop: &'a str,
}

/// Rewrites hot `__rt.*` member accesses in `body` to 2-char `$`-prefixed top-level aliases and
/// prepends the compact alias prelude right after leading comments / `import` lines.
///
/// `excluded` must contain every existing `$`-prefixed identifier and fixed item name that the
/// allocator must avoid; newly allocated alias names are inserted into `excluded` so callers
/// handling multiple units (chunks) never collide.
pub(crate) fn shorten_rt_helpers(body: &str, excluded: &mut BTreeSet<String>) -> String {
    let sites = collect_rt_sites(body);
    if sites.is_empty() {
        return body.to_owned();
    }

    let mut counts: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for site in &sites {
        *counts.entry((site.root, site.prop)).or_default() += 1;
    }

    // Decide which immutable helpers, static builtins, and live views (`DV`, `U8`) occur
    // frequently enough to pay for their prelude binding.
    let dv_count = counts.get(&("__rt", "DV")).copied().unwrap_or(0);
    let u8_count = counts.get(&("__rt", "U8")).copied().unwrap_or(0);
    let use_dv = dv_count >= 2;
    let use_u8 = u8_count >= 2;

    let mut hot: Vec<((&str, &str), usize)> = Vec::new();
    if use_dv {
        hot.push((("__rt", "DV"), dv_count));
    }
    if use_u8 {
        hot.push((("__rt", "U8"), u8_count));
    }
    for &helper in IMMUTABLE_RT_HELPERS {
        if let Some(&c) = counts.get(&("__rt", helper))
            && c >= 2
        {
            hot.push((("__rt", helper), c));
        }
    }
    for &(root, method) in IMMUTABLE_BUILTIN_METHODS {
        if let Some(&c) = counts.get(&(root, method))
            && c >= 3
        {
            hot.push(((root, method), c));
        }
    }

    let aliased_set: BTreeSet<(&str, &str)> = hot.iter().map(|(k, _)| *k).collect();
    let remaining_rt_count = sites
        .iter()
        .filter(|s| s.root == "__rt" && !aliased_set.contains(&(s.root, s.prop)))
        .count();
    let has_rt_hot = hot.iter().any(|((root, _), _)| *root == "__rt");
    let use_rt_alias = has_rt_hot || remaining_rt_count >= 3;
    if !use_rt_alias && hot.is_empty() {
        return body.to_owned();
    }

    // Assign shortest `$` names in descending frequency order so the hottest helpers (and `__rt`
    // itself when it has many remaining refs) claim the shortest spellings.
    let mut ranked: Vec<((&str, &str), usize)> = hot;
    if use_rt_alias {
        let rt_refs = remaining_rt_count
            + ranked.iter().filter(|((root, _), _)| *root == "__rt").count();
        ranked.push((("__rt", ""), rt_refs));
    }
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut names = Names::items(excluded);
    let mut alias_of: BTreeMap<(&str, &str), String> = BTreeMap::new();
    for (key, _) in ranked {
        alias_of.insert(key, names.take());
    }
    for alias in alias_of.values() {
        excluded.insert(alias.clone());
    }

    let rt_alias = alias_of.get(&("__rt", "")).map(String::as_str);
    let dv_alias = use_dv.then(|| alias_of[&("__rt", "DV")].as_str());
    let u8_alias = use_u8.then(|| alias_of[&("__rt", "U8")].as_str());

    // Build compact prelude:
    //   let $d,$u;const $r=__rt,$a=$r.sp_alloc,$b=BigInt.asUintN,...;$r._on_views(...);\n
    let mut prelude = String::new();
    match (dv_alias, u8_alias) {
        (Some(d), Some(u)) => prelude.push_str(&format!("let {d},{u};")),
        (Some(d), None) => prelude.push_str(&format!("let {d};")),
        (None, Some(u)) => prelude.push_str(&format!("let {u};")),
        (None, None) => {}
    }

    let mut const_decls: Vec<String> = Vec::new();
    if let Some(ra) = rt_alias {
        const_decls.push(format!("{ra}=__rt"));
    }
    for (&(root, prop), alias) in &alias_of {
        if prop.is_empty() || (root == "__rt" && (prop == "DV" || prop == "U8")) {
            continue;
        }
        if root == "__rt" {
            let ra = rt_alias.unwrap_or("__rt");
            const_decls.push(format!("{alias}={ra}.{prop}"));
        } else {
            const_decls.push(format!("{alias}={root}.{prop}"));
        }
    }
    if !const_decls.is_empty() {
        prelude.push_str("const ");
        prelude.push_str(&const_decls.join(","));
        prelude.push(';');
    }

    if let Some(ra) = rt_alias {
        match (dv_alias, u8_alias) {
            (Some(d), Some(u)) => {
                prelude.push_str(&format!("{ra}._on_views((_0,_1)=>{{{d}=_0;{u}=_1}});"));
            }
            (Some(d), None) => {
                prelude.push_str(&format!("{ra}._on_views(_0=>{{{d}=_0}});"));
            }
            (None, Some(u)) => {
                prelude.push_str(&format!("{ra}._on_views((_0,_1)=>{{{u}=_1}});"));
            }
            (None, None) => {}
        }
    }
    prelude.push('\n');

    let insert_at = prelude_insert_offset(body);
    let mut out = String::with_capacity(body.len() + prelude.len());
    let mut cursor = 0usize;
    let mut inserted = false;

    for site in sites {
        if !inserted && site.rt_start >= insert_at {
            out.push_str(&body[cursor..insert_at]);
            out.push_str(&prelude);
            cursor = insert_at;
            inserted = true;
        }
        if site.rt_start < cursor {
            continue;
        }
        if let Some(alias) = alias_of.get(&(site.root, site.prop)) {
            out.push_str(&body[cursor..site.rt_start]);
            out.push_str(alias);
            cursor = site.prop_end;
        } else if site.root == "__rt"
            && let Some(ra) = rt_alias
        {
            out.push_str(&body[cursor..site.rt_start]);
            out.push_str(ra);
            cursor = site.rt_start + 4; // "__rt"
        }
    }
    if !inserted {
        out.push_str(&body[cursor..insert_at]);
        out.push_str(&prelude);
        cursor = insert_at;
    }
    out.push_str(&body[cursor..]);
    out
}

/// Scans `body` for every `__rt.<prop>` member read/call in code position (never inside strings,
/// comments, or after another `.`).
fn collect_rt_sites(body: &str) -> Vec<RtSite<'_>> {
    let bytes = body.as_bytes();
    let is_start = |c: u8| c.is_ascii_alphabetic() || c == b'_' || c == b'$';
    let is_part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    let mut sites = Vec::new();
    for_each_ident_kind(body, |at, ident, kind| {
        if kind != IdentKind::Code || !matches!(ident, "__rt" | "BigInt" | "Math") {
            return;
        }
        let dot = at + ident.len();
        if bytes.get(dot) != Some(&b'.') {
            return;
        }
        let prop_start = dot + 1;
        if !bytes.get(prop_start).copied().is_some_and(is_start) {
            return;
        }
        let mut prop_end = prop_start + 1;
        while prop_end < bytes.len() && is_part(bytes[prop_end]) {
            prop_end += 1;
        }
        let prop = &body[prop_start..prop_end];
        if ident != "__rt" && !IMMUTABLE_BUILTIN_METHODS.contains(&(ident, prop)) {
            return;
        }
        if (ident != "__rt" || prop == "DV" || prop == "U8" || IMMUTABLE_RT_HELPERS.contains(&prop))
            && is_direct_assign(bytes, prop_end)
        {
            return;
        }
        sites.push(RtSite { rt_start: at, prop_end, root: ident, prop });
    });
    sites
}

fn is_direct_assign(bytes: &[u8], mut pos: usize) -> bool {
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t' | b'\n' | b'\r') {
        pos += 1;
    }
    bytes.get(pos) == Some(&b'=') && bytes.get(pos + 1) != Some(&b'=')
}

/// Byte offset immediately after any leading `//` prologue comments and ES module `import` lines.
fn prelude_insert_offset(body: &str) -> usize {
    let mut offset = 0usize;
    for line in body.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let is_import = trimmed.starts_with("import")
            && trimmed
                .as_bytes()
                .get(6)
                .is_some_and(|&c| matches!(c, b' ' | b'*' | b'{' | b'"' | b'\''));
        if trimmed.is_empty() || trimmed.starts_with("//") || is_import {
            offset += line.len();
        } else {
            break;
        }
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_hot_rt_helpers_and_views_after_esm_imports() {
        let input = concat!(
            "// rustc_codegen_js — program\n",
            "import{__rt}from\"./shim.js\";\n",
            "function f(a){let b=__rt.sp_alloc(8,4),c=__rt.sp_alloc(4,4);",
            "__rt.DV.setUint32(b,a,!0);__rt.DV.setUint32(c,__rt.U8[b]+__rt.U8[b+1],!0);",
            "__rt.lin_copy(b,c,4);__rt.lin_copy(c,b,4);let s=\"__rt.sp_alloc\";",
            "return __rt.sp}\n",
        );
        let mut excluded = BTreeSet::new();
        let out = shorten_rt_helpers(input, &mut excluded);
        assert!(out.starts_with("// rustc_codegen_js — program\nimport{__rt}from\"./shim.js\";\nlet "));
        assert!(out.contains("._on_views((_0,_1)=>{"), "{out}");
        assert!(out.contains("let s=\"__rt.sp_alloc\";"), "string literal mutated:\n{out}");
        assert!(!out.contains("__rt.DV"), "{out}");
        assert!(!out.contains("__rt.U8"), "{out}");
        assert!(!out.contains("__rt.lin_copy("), "{out}");
        assert!(!out.contains("return __rt.sp}"), "remaining __rt.sp should use short alias:\n{out}");
    }

    #[test]
    fn aliases_hot_bigint_and_math_static_methods() {
        let input = concat!(
            "function f(a,b){return BigInt.asUintN(64,BigInt.asUintN(64,a)+BigInt.asUintN(64,b))",
            "+BigInt(Math.imul(1,Math.imul(2,Math.imul(3,4))))}\n",
        );
        let mut excluded = BTreeSet::new();
        let out = shorten_rt_helpers(input, &mut excluded);
        assert!(out.contains("=BigInt.asUintN"), "{out}");
        assert!(out.contains("=Math.imul"), "{out}");
        assert_eq!(out.matches("BigInt.asUintN").count(), 1, "{out}");
        assert_eq!(out.matches("Math.imul").count(), 1, "{out}");
    }
}
