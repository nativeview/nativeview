//! Byte-exact parser for `recipe! { ... }` definitions in Rust source.

use nativeview_view_syntax::{ByteSpan, Lex, is_macro_rules_at};

#[derive(Debug, Clone)]
pub(crate) struct ParsedRecipe {
    pub(crate) name: String,
    pub(crate) extends: Option<String>,
    pub(crate) override_for: Option<String>,
    pub(crate) slots: Vec<String>,
    pub(crate) body_open: usize,
    pub(crate) body_close: usize,
    pub(crate) base_section: Option<BaseSection>,
    pub(crate) variants_section: Option<VariantsSection>,
    pub(crate) compound_variants: Vec<CompoundEntry>,
    pub(crate) compound_slots: Vec<CompoundEntry>,
    pub(crate) default_variants: Option<DefaultVariantsSection>,
}

#[derive(Debug, Clone)]
pub(crate) struct BaseSection {
    /// Byte span covering `base: { ... }` (including optional trailing comma and line).
    pub(crate) full_span: ByteSpan,
    pub(crate) entries: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub(crate) struct VariantsSection {
    pub(crate) open_brace: usize,
    pub(crate) axes: Vec<ParsedAxis>,
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedAxis {
    pub(crate) name: String,
    pub(crate) explicit_ty: Option<String>,
    pub(crate) is_bool: bool,
    pub(crate) arms: Vec<ParsedArm>,
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedArm {
    pub(crate) key: String,
    pub(crate) full_span: ByteSpan,
    pub(crate) styles_brace_span: ByteSpan,
}

#[derive(Debug, Clone)]
pub(crate) struct CompoundEntry {
    pub(crate) full_span: ByteSpan,
    /// `(axis_name, key_text, key_span)` from `when: { ... }`.
    pub(crate) when: Vec<(String, String, ByteSpan)>,
}

#[derive(Debug, Clone)]
pub(crate) struct DefaultVariantsSection {
    pub(crate) open_brace: usize,
    pub(crate) pairs: Vec<(String, String)>,
}

/// Parses every `recipe! { ... }` invocation in `lex`.
pub(crate) fn parse_recipes(lex: &Lex<'_>) -> Vec<ParsedRecipe> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, i, lex.len()) {
            i = behind;
            continue;
        }
        if lex.is_ident(i, "recipe")
            && i + 2 < lex.len()
            && lex.is_punct(i + 1, b'!')
            && lex.is_punct(i + 2, b'{')
        {
            let close = lex.close(i + 2);
            if let Some(parsed) = parse_recipe_body(lex, i + 3, close) {
                out.push(parsed);
            }
            i = close + 1;
            continue;
        }
        i += 1;
    }
    out
}

fn parse_recipe_body(lex: &Lex<'_>, start: usize, end: usize) -> Option<ParsedRecipe> {
    let mut cur = start;
    while cur + 1 < end && lex.is_punct(cur, b'#') && lex.is_punct(cur + 1, b'[') {
        cur = lex.close(cur + 1) + 1;
    }
    if cur < end && lex.is_ident(cur, "pub") {
        cur += 1;
        if cur < end && lex.is_punct(cur, b'(') {
            cur = lex.close(cur) + 1;
        }
    }
    if cur + 1 >= end || !lex.is_ident(cur, "struct") {
        return None;
    }
    let name = lex.ident(cur + 1)?.to_owned();
    cur += 2;
    let mut extends = None;
    let mut override_for = None;
    if cur < end && lex.is_ident(cur, "extends") {
        cur += 1;
        let path_start = lex.tokens.get(cur)?.start;
        while cur < end && !lex.is_punct(cur, b'{') {
            cur += 1;
        }
        let path_end = lex.tokens[cur - 1].end;
        extends = Some(lex.src[path_start..path_end].trim().to_owned());
    } else if cur < end && lex.is_ident(cur, "for") {
        cur += 1;
        let path_start = lex.tokens.get(cur)?.start;
        while cur < end && !lex.is_punct(cur, b'{') {
            cur += 1;
        }
        let path_end = lex.tokens[cur - 1].end;
        override_for = Some(lex.src[path_start..path_end].trim().to_owned());
    }
    if cur >= end || !lex.is_punct(cur, b'{') {
        return None;
    }
    let body_open = cur;
    let body_close = lex.close(body_open);

    let mut slots = Vec::new();
    let mut base_section = None;
    let mut variants_section = None;
    let mut compound_variants = Vec::new();
    let mut compound_slots = Vec::new();
    let mut default_variants = None;

    let mut s = body_open + 1;
    while s < body_close {
        let Some(sec_name) = lex.ident(s) else {
            s += 1;
            continue;
        };
        if s + 2 >= body_close || !lex.is_punct(s + 1, b':') {
            s += 1;
            continue;
        }
        let val_open = s + 2;
        if !matches!(lex.punct_byte(val_open), Some(b'{' | b'[')) {
            s += 1;
            continue;
        }
        let val_close = lex.close(val_open);
        let mut sec_end_tok = val_close;
        if sec_end_tok + 1 < body_close && lex.is_punct(sec_end_tok + 1, b',') {
            sec_end_tok += 1;
        }
        match sec_name {
            "slots" | "extra_slots" => {
                for slot in parse_ident_list(lex, val_open + 1, val_close) {
                    if !slots.contains(&slot) {
                        slots.push(slot);
                    }
                }
            }
            "base" => {
                let tok_start = lex.tokens[s].start;
                let tok_end = lex.tokens[sec_end_tok].end;
                let line_s = lex.src[..tok_start].rfind('\n').map_or(0, |n| n + 1);
                let line_e = lex.src[tok_end..]
                    .find('\n')
                    .map_or(lex.src.len(), |n| tok_end + n + 1);
                let only_ws_before = lex.src[line_s..tok_start]
                    .bytes()
                    .all(|b| b == b' ' || b == b'\t');
                let only_ws_after = lex.src[tok_end..line_e]
                    .bytes()
                    .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'));
                let full_span = if only_ws_before && only_ws_after {
                    ByteSpan::new(line_s, line_e)
                } else {
                    let mut end_off = tok_end;
                    while end_off < lex.src.len()
                        && matches!(lex.src.as_bytes()[end_off], b' ' | b'\t')
                    {
                        end_off += 1;
                    }
                    ByteSpan::new(tok_start, end_off)
                };
                let entries = parse_slot_entries(lex, val_open + 1, val_close);
                base_section = Some(BaseSection { full_span, entries });
            }
            "variants" => {
                let axes = parse_variants_axes(lex, val_open + 1, val_close);
                variants_section = Some(VariantsSection {
                    open_brace: val_open,
                    axes,
                });
            }
            "compound_variants" => {
                compound_variants = parse_compound_entries(lex, val_open + 1, val_close);
            }
            "compound_slots" => {
                compound_slots = parse_compound_entries(lex, val_open + 1, val_close);
            }
            "default_variants" => {
                let pairs = parse_key_pairs(lex, val_open + 1, val_close);
                default_variants = Some(DefaultVariantsSection {
                    open_brace: val_open,
                    pairs,
                });
            }
            _ => {}
        }
        s = sec_end_tok + 1;
    }

    Some(ParsedRecipe {
        name,
        extends,
        override_for,
        slots,
        body_open,
        body_close,
        base_section,
        variants_section,
        compound_variants,
        compound_slots,
        default_variants,
    })
}

fn parse_ident_list(lex: &Lex<'_>, start: usize, end: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = start;
    while i < end {
        if let Some(id) = lex.ident(i) {
            out.push(id.to_owned());
        }
        i += 1;
    }
    out
}

fn parse_slot_entries(lex: &Lex<'_>, start: usize, end: usize) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut i = start;
    while i + 2 < end {
        if let Some(slot) = lex.ident(i)
            && lex.is_punct(i + 1, b':')
            && lex.is_string_lit(i + 2)
        {
            out.push((slot.to_owned(), lex.text(i + 2).to_owned()));
            i += 3;
            if i < end && lex.is_punct(i, b',') {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

fn parse_variants_axes(lex: &Lex<'_>, start: usize, end: usize) -> Vec<ParsedAxis> {
    let mut axes = Vec::new();
    let mut i = start;
    while i < end {
        let Some(axis_name) = lex.ident(i) else {
            i += 1;
            continue;
        };
        if i + 2 >= end || !lex.is_punct(i + 1, b':') {
            i += 1;
            continue;
        }
        let mut cur = i + 2;
        let ty_start = lex.tokens[cur].start;
        while cur < end && !lex.is_punct(cur, b'{') {
            cur += 1;
        }
        if cur >= end {
            break;
        }
        let explicit_ty = if cur > i + 2 {
            Some(lex.src[ty_start..lex.tokens[cur - 1].end].trim().to_owned())
        } else {
            None
        };
        let open_brace = cur;
        let close_brace = lex.close(open_brace);
        let arms = parse_variant_arms(lex, open_brace + 1, close_brace);
        let all_bool = !arms.is_empty() && arms.iter().all(|a| a.key == "true" || a.key == "false");
        let is_bool = explicit_ty.as_deref() == Some("bool") || all_bool;
        axes.push(ParsedAxis {
            name: axis_name.to_owned(),
            explicit_ty: explicit_ty.filter(|t| t != "bool"),
            is_bool,
            arms,
        });
        i = close_brace + 1;
        if i < end && lex.is_punct(i, b',') {
            i += 1;
        }
    }
    axes
}

fn parse_variant_arms(lex: &Lex<'_>, start: usize, end: usize) -> Vec<ParsedArm> {
    let mut arms = Vec::new();
    let mut i = start;
    while i + 3 < end {
        let Some(key) = lex.ident(i) else {
            i += 1;
            continue;
        };
        if lex.is_punct(i + 1, b'=') && lex.is_punct(i + 2, b'>') && lex.is_punct(i + 3, b'{') {
            let styles_open = i + 3;
            let styles_close = lex.close(styles_open);
            let full_span = ByteSpan::new(lex.tokens[i].start, lex.tokens[styles_close].end);
            let styles_brace_span =
                ByteSpan::new(lex.tokens[styles_open].start, lex.tokens[styles_close].end);
            arms.push(ParsedArm {
                key: key.to_owned(),
                full_span,
                styles_brace_span,
            });
            i = styles_close + 1;
            if i < end && lex.is_punct(i, b',') {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    arms
}

fn parse_compound_entries(lex: &Lex<'_>, start: usize, end: usize) -> Vec<CompoundEntry> {
    let mut entries = Vec::new();
    let mut i = start;
    while i < end {
        if lex.is_punct(i, b'{') {
            let close = lex.close(i);
            let full_span = ByteSpan::new(lex.tokens[i].start, lex.tokens[close].end);
            let mut when = Vec::new();
            let mut j = i + 1;
            while j + 2 < close {
                if lex.is_ident(j, "when") && lex.is_punct(j + 1, b':') && lex.is_punct(j + 2, b'{')
                {
                    let wc = lex.close(j + 2);
                    let mut k = j + 3;
                    while k + 2 < wc {
                        if let Some(ax) = lex.ident(k)
                            && lex.is_punct(k + 1, b':')
                            && let Some(val) = lex.ident(k + 2)
                        {
                            when.push((ax.to_owned(), val.to_owned(), lex.span(k + 2)));
                            k += 3;
                            if k < wc && lex.is_punct(k, b',') {
                                k += 1;
                            }
                        } else {
                            k += 1;
                        }
                    }
                    j = wc + 1;
                } else {
                    j = lex.step_over(j);
                }
            }
            entries.push(CompoundEntry { full_span, when });
            i = close + 1;
            if i < end && lex.is_punct(i, b',') {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    entries
}

fn parse_key_pairs(lex: &Lex<'_>, start: usize, end: usize) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let mut i = start;
    while i + 2 < end {
        if let Some(ax) = lex.ident(i)
            && lex.is_punct(i + 1, b':')
            && let Some(val) = lex.ident(i + 2)
        {
            pairs.push((ax.to_owned(), val.to_owned()));
            i += 3;
            if i < end && lex.is_punct(i, b',') {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    pairs
}
