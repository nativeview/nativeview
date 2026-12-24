//! Compile-time schema validation checks for `#[derive(NvTable)]`.

use crate::tok::{is_punct, render_tokens, Delim, Tok};

use super::Field;

pub(super) fn natural_int_bits(short_ty: &str, full_ty: &str) -> Option<u32> {
    if full_ty.contains('<') {
        return None;
    }
    match short_ty {
        "u8" | "i8" => Some(8),
        "u16" | "i16" => Some(16),
        "u32" | "i32" => Some(32),
        _ => None,
    }
}

fn strip_outer_parens(mut toks: &[Tok]) -> &[Tok] {
    while let [Tok::Group(Delim::Paren | Delim::None, inner)] = toks {
        toks = inner.as_slice();
    }
    toks
}

fn flatten_none_groups<'a>(toks: &'a [Tok], out: &mut Vec<&'a Tok>) {
    for t in toks {
        if let Tok::Group(Delim::None, inner) = t {
            flatten_none_groups(inner, out);
        } else {
            out.push(t);
        }
    }
}

fn trailing_two_path_idents(mut toks: &[Tok]) -> Option<(&str, &str)> {
    toks = strip_outer_parens(toks);
    let mut negated = false;
    while is_punct(toks, 0, '-') {
        negated = true;
        toks = strip_outer_parens(&toks[1..]);
    }
    let mut flat = Vec::with_capacity(toks.len());
    flatten_none_groups(toks, &mut flat);
    let mut segs: Vec<&str> = Vec::new();
    let mut i = 0;
    if matches!(flat.first(), Some(Tok::Punct(':', _)))
        && matches!(flat.get(1), Some(Tok::Punct(':', _)))
    {
        i = 2;
    }
    while i < flat.len() {
        let Tok::Ident(id) = flat[i] else {
            return None;
        };
        segs.push(id.as_str());
        i += 1;
        if i == flat.len() {
            break;
        }
        if matches!(flat.get(i), Some(Tok::Punct(':', _)))
            && matches!(flat.get(i + 1), Some(Tok::Punct(':', _)))
        {
            i += 2;
        } else {
            return None;
        }
    }
    if segs.len() < 2 {
        return None;
    }
    let ty = segs[segs.len() - 2];
    let item = segs[segs.len() - 1];
    if negated
        && !matches!(
            (ty, item),
            ("f32" | "f64", "NAN" | "INFINITY" | "NEG_INFINITY")
        )
    {
        return None;
    }
    Some((ty, item))
}

pub(super) fn check_no_magic_sentinel(field_name: &str, toks: &[Tok]) -> Result<(), String> {
    if let Some((ty, item)) = trailing_two_path_idents(toks) {
        let banned = matches!(
            (ty, item),
            ("f32" | "f64", "NAN" | "INFINITY" | "NEG_INFINITY")
                | ("u8" | "u16" | "u32" | "u64", "MAX")
                | ("i8" | "i16" | "i32" | "i64", "MIN")
        );
        if banned {
            return Err(format!(
                "field `{field_name}`: magic sentinel default `{}` is forbidden; use `Option<T>` instead",
                render_tokens(toks)
            ));
        }
    }
    Ok(())
}

pub(super) fn check_no_split_bool_pairs(fields: &[Field]) -> Result<(), String> {
    for f in fields {
        if f.short_ty != "bool" || f.inner_opt_short.is_some() {
            continue;
        }
        let candidates = [
            f.name.strip_suffix("_enabled"),
            f.name.strip_suffix("_set"),
            f.name.strip_suffix("_present"),
            f.name.strip_suffix("_specified"),
            f.name.strip_prefix("has_"),
        ];
        for base in candidates.into_iter().flatten() {
            if !base.is_empty() && fields.iter().any(|other| other.name == base) {
                return Err(format!(
                    "field `{}`: split-bool sentinel pair with `{base}` is forbidden; use `Option<T>` or `#[nv_table(inherited)]` instead",
                    f.name
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn check_no_method_collisions(
    inherited: bool,
    has_events: bool,
    fields: &[Field],
) -> Result<(), String> {
    for f in fields {
        if f.name == "get" {
            return Err("field `get` collides with generated `*Mut::get()` method".into());
        }
        if inherited && f.name == "explicit_mask" {
            return Err(
                "field `explicit_mask` collides with generated `*Ref::explicit_mask()` method on inherited table"
                    .into(),
            );
        }
        if has_events && matches!(f.name.as_str(), "listeners" | "listen" | "unlisten") {
            return Err(format!(
                "field `{}` collides with generated `{}()` method on event-bearing table",
                f.name, f.name
            ));
        }
    }
    if inherited {
        for f in fields {
            let clear_name = format!("clear_{}", f.name);
            if fields.iter().any(|other| other.name == clear_name) {
                return Err(format!(
                    "field `{clear_name}` collides with generated `clear_{}()` method on inherited table",
                    f.name
                ));
            }
            let explicit_name = format!("is_{}_explicit", f.name);
            if fields.iter().any(|other| other.name == explicit_name) {
                return Err(format!(
                    "field `{explicit_name}` collides with generated `is_{}_explicit()` method on inherited table",
                    f.name
                ));
            }
        }
    }
    Ok(())
}
