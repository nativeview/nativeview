//! `syn::Pat` coverage analysis for exhaustive `match` detection.

use std::collections::BTreeSet;

use syn::Pat;

pub(crate) fn flatten_or_pat(pat: Pat, out: &mut Vec<Pat>) {
    match pat {
        Pat::Or(or) => {
            for case in or.cases {
                flatten_or_pat(case, out);
            }
        }
        Pat::Paren(p) => flatten_or_pat(*p.pat, out),
        other => out.push(other),
    }
}

pub(crate) fn pat_mentions_enum(
    pat: &Pat,
    enum_names: &BTreeSet<String>,
    variants: &BTreeSet<&str>,
    unqualified_variants: &BTreeSet<String>,
) -> bool {
    if is_direct_enum_pat(pat, enum_names, variants, unqualified_variants) {
        return true;
    }
    match pat {
        Pat::Ident(pi) => pi.subpat.as_ref().is_some_and(|(_, sub)| {
            pat_mentions_enum(sub, enum_names, variants, unqualified_variants)
        }),
        Pat::Tuple(t) => t
            .elems
            .iter()
            .any(|e| pat_mentions_enum(e, enum_names, variants, unqualified_variants)),
        Pat::TupleStruct(ts) => ts
            .elems
            .iter()
            .any(|e| pat_mentions_enum(e, enum_names, variants, unqualified_variants)),
        Pat::Struct(st) => st
            .fields
            .iter()
            .any(|f| pat_mentions_enum(&f.pat, enum_names, variants, unqualified_variants)),
        Pat::Slice(sl) => sl
            .elems
            .iter()
            .any(|e| pat_mentions_enum(e, enum_names, variants, unqualified_variants)),
        Pat::Reference(r) => pat_mentions_enum(&r.pat, enum_names, variants, unqualified_variants),
        Pat::Paren(p) => pat_mentions_enum(&p.pat, enum_names, variants, unqualified_variants),
        Pat::Or(or) => or
            .cases
            .iter()
            .any(|c| pat_mentions_enum(c, enum_names, variants, unqualified_variants)),
        _ => false,
    }
}

/// Returns `true` if `unguarded_pats` collectively cover a brand-new enum variant in the same
/// wrapper context as `target` (either via a single covering pattern or via split sibling arms
/// such as `(_, true)` + `(_, false)`).
pub(crate) fn pats_cover_new_variant(
    unguarded_pats: &[Pat],
    target: &Pat,
    enum_names: &BTreeSet<String>,
    variants: &BTreeSet<&str>,
    unqualified_variants: &BTreeSet<String>,
) -> bool {
    if unguarded_pats.iter().any(|cover| {
        pat_covers_new_variant(cover, target, enum_names, variants, unqualified_variants)
    }) {
        return true;
    }
    let Pat::Tuple(tt) = unwrap_pat_wrappers(target) else {
        return false;
    };
    let n = tt.elems.len();
    let enum_indices: Vec<usize> = (0..n)
        .filter(|&j| pat_mentions_enum(&tt.elems[j], enum_names, variants, unqualified_variants))
        .collect();
    if enum_indices.is_empty() {
        return false;
    }
    let covering_tuples: Vec<&syn::PatTuple> = unguarded_pats
        .iter()
        .filter_map(|p| match unwrap_pat_wrappers(p) {
            Pat::Tuple(ct)
                if ct.elems.len() == n
                    && enum_indices.iter().all(|&j| {
                        pat_covers_new_variant(
                            &ct.elems[j],
                            &tt.elems[j],
                            enum_names,
                            variants,
                            unqualified_variants,
                        )
                    }) =>
            {
                Some(ct)
            }
            _ => None,
        })
        .collect();
    if covering_tuples.is_empty() {
        return false;
    }
    let non_enum_indices: Vec<usize> = (0..n).filter(|j| !enum_indices.contains(j)).collect();
    if non_enum_indices.len() == 1 {
        let sib_idx = non_enum_indices[0];
        let sib_pats: Vec<&Pat> = covering_tuples
            .iter()
            .map(|ct| &ct.elems[sib_idx])
            .collect();
        return sibling_pats_exhaust(&sib_pats, &tt.elems[sib_idx], unqualified_variants);
    }
    false
}

fn is_catch_all_pat(pat: &Pat, unqualified_variants: &BTreeSet<String>) -> bool {
    match pat {
        Pat::Wild(_) | Pat::Rest(_) => true,
        Pat::Paren(p) => is_catch_all_pat(&p.pat, unqualified_variants),
        Pat::Reference(r) => is_catch_all_pat(&r.pat, unqualified_variants),
        Pat::Ident(pi) => {
            if let Some((_, sub)) = &pi.subpat {
                return is_catch_all_pat(sub, unqualified_variants);
            }
            let name = pi.ident.to_string();
            if name == "_" {
                return true;
            }
            if unqualified_variants.contains(&name) {
                return false;
            }
            name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        }
        _ => false,
    }
}

fn path_is_enum_variant(
    path: &syn::Path,
    enum_names: &BTreeSet<String>,
    variants: &BTreeSet<&str>,
    unqualified_variants: &BTreeSet<String>,
) -> bool {
    let segs: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
    match segs.as_slice() {
        [single] => unqualified_variants.contains(single),
        [.., parent, leaf] => enum_names.contains(parent) && variants.contains(leaf.as_str()),
        _ => false,
    }
}

fn is_direct_enum_pat(
    pat: &Pat,
    enum_names: &BTreeSet<String>,
    variants: &BTreeSet<&str>,
    unqualified_variants: &BTreeSet<String>,
) -> bool {
    match pat {
        Pat::Path(p) => path_is_enum_variant(&p.path, enum_names, variants, unqualified_variants),
        Pat::TupleStruct(ts) => {
            path_is_enum_variant(&ts.path, enum_names, variants, unqualified_variants)
        }
        Pat::Struct(st) => {
            path_is_enum_variant(&st.path, enum_names, variants, unqualified_variants)
        }
        Pat::Ident(pi) if pi.subpat.is_none() => {
            unqualified_variants.contains(&pi.ident.to_string())
        }
        Pat::Reference(r) => is_direct_enum_pat(&r.pat, enum_names, variants, unqualified_variants),
        Pat::Paren(p) => is_direct_enum_pat(&p.pat, enum_names, variants, unqualified_variants),
        _ => false,
    }
}

fn unwrap_pat_wrappers(mut pat: &Pat) -> &Pat {
    loop {
        match pat {
            Pat::Paren(p) => pat = &p.pat,
            Pat::Reference(r) => pat = &r.pat,
            Pat::Ident(pi) => match &pi.subpat {
                Some((_, sub)) => pat = sub,
                None => return pat,
            },
            _ => return pat,
        }
    }
}

fn sibling_pats_exhaust(
    covers: &[&Pat],
    target: &Pat,
    unqualified_variants: &BTreeSet<String>,
) -> bool {
    if covers
        .iter()
        .any(|c| pat_subsumes_sibling(c, target, unqualified_variants))
    {
        return true;
    }
    let mut has_true = false;
    let mut has_false = false;
    let mut has_some_any = false;
    let mut has_none = false;
    let mut has_ok_any = false;
    let mut has_err_any = false;
    for &c in covers {
        match unwrap_pat_wrappers(c) {
            Pat::Lit(pl) => match &pl.lit {
                syn::Lit::Bool(b) if b.value => has_true = true,
                syn::Lit::Bool(b) if !b.value => has_false = true,
                _ => {}
            },
            Pat::Path(pp) if path_last_ident(&pp.path).as_deref() == Some("None") => {
                has_none = true;
            }
            Pat::Ident(pi) if pi.subpat.is_none() && pi.ident == "None" => {
                has_none = true;
            }
            Pat::TupleStruct(ts) if ts.elems.len() == 1 => {
                let inner_any = is_catch_all_pat(&ts.elems[0], unqualified_variants);
                match path_last_ident(&ts.path).as_deref() {
                    Some("Some") if inner_any => has_some_any = true,
                    Some("Ok") if inner_any => has_ok_any = true,
                    Some("Err") if inner_any => has_err_any = true,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    (has_true && has_false) || (has_some_any && has_none) || (has_ok_any && has_err_any)
}

fn pat_covers_new_variant(
    cover: &Pat,
    target: &Pat,
    enum_names: &BTreeSet<String>,
    variants: &BTreeSet<&str>,
    unqualified_variants: &BTreeSet<String>,
) -> bool {
    if is_catch_all_pat(cover, unqualified_variants) {
        return true;
    }
    if is_direct_enum_pat(target, enum_names, variants, unqualified_variants) {
        return false;
    }
    match (cover, target) {
        (Pat::Paren(c), t) => {
            pat_covers_new_variant(&c.pat, t, enum_names, variants, unqualified_variants)
        }
        (c, Pat::Paren(t)) => {
            pat_covers_new_variant(c, &t.pat, enum_names, variants, unqualified_variants)
        }
        (Pat::Reference(c), Pat::Reference(t)) => {
            pat_covers_new_variant(&c.pat, &t.pat, enum_names, variants, unqualified_variants)
        }
        (Pat::Ident(ci), t) if ci.subpat.is_some() => {
            if let Some((_, sub)) = &ci.subpat {
                pat_covers_new_variant(sub, t, enum_names, variants, unqualified_variants)
            } else {
                false
            }
        }
        (c, Pat::Ident(ti)) if ti.subpat.is_some() => {
            if let Some((_, sub)) = &ti.subpat {
                pat_covers_new_variant(c, sub, enum_names, variants, unqualified_variants)
            } else {
                false
            }
        }
        (Pat::Or(co), t) => co
            .cases
            .iter()
            .any(|c| pat_covers_new_variant(c, t, enum_names, variants, unqualified_variants)),
        (Pat::Tuple(ct), Pat::Tuple(tt)) if ct.elems.len() == tt.elems.len() => {
            ct.elems.iter().zip(&tt.elems).all(|(ce, te)| {
                if pat_mentions_enum(te, enum_names, variants, unqualified_variants) {
                    pat_covers_new_variant(ce, te, enum_names, variants, unqualified_variants)
                } else {
                    pat_subsumes_sibling(ce, te, unqualified_variants)
                }
            })
        }
        (Pat::TupleStruct(cts), Pat::TupleStruct(tts))
            if path_last_ident(&cts.path) == path_last_ident(&tts.path)
                && cts.elems.len() == tts.elems.len() =>
        {
            cts.elems.iter().zip(&tts.elems).all(|(ce, te)| {
                if pat_mentions_enum(te, enum_names, variants, unqualified_variants) {
                    pat_covers_new_variant(ce, te, enum_names, variants, unqualified_variants)
                } else {
                    pat_subsumes_sibling(ce, te, unqualified_variants)
                }
            })
        }
        (Pat::Struct(cs), Pat::Struct(ts))
            if path_last_ident(&cs.path) == path_last_ident(&ts.path) =>
        {
            let target_fields_ok = ts.fields.iter().all(|tf| {
                if let Some(cf) = cs.fields.iter().find(|f| f.member == tf.member) {
                    if pat_mentions_enum(&tf.pat, enum_names, variants, unqualified_variants) {
                        pat_covers_new_variant(
                            &cf.pat,
                            &tf.pat,
                            enum_names,
                            variants,
                            unqualified_variants,
                        )
                    } else {
                        pat_subsumes_sibling(&cf.pat, &tf.pat, unqualified_variants)
                    }
                } else {
                    cs.rest.is_some()
                }
            });
            let extra_cover_fields_ok = cs.fields.iter().all(|cf| {
                ts.fields.iter().any(|tf| tf.member == cf.member)
                    || is_catch_all_pat(&cf.pat, unqualified_variants)
            });
            target_fields_ok && extra_cover_fields_ok
        }
        (Pat::Slice(csl), Pat::Slice(tsl)) => {
            slice_pat_covers_new_variant(csl, tsl, enum_names, variants, unqualified_variants)
        }
        _ => false,
    }
}

fn is_rest_pat(pat: &Pat) -> bool {
    match pat {
        Pat::Rest(_) => true,
        Pat::Ident(pi) => pi.subpat.as_ref().is_some_and(|(_, sub)| is_rest_pat(sub)),
        _ => false,
    }
}

/// Checks whether slice pattern `csl` covers a new variant in slice pattern `tsl` (handling `[..]`,
/// `[_, ..]`, `[.., _]`, and fixed-length slice patterns).
fn slice_pat_covers_new_variant(
    csl: &syn::PatSlice,
    tsl: &syn::PatSlice,
    enum_names: &BTreeSet<String>,
    variants: &BTreeSet<&str>,
    unqualified_variants: &BTreeSet<String>,
) -> bool {
    let c_elems: Vec<&Pat> = csl.elems.iter().collect();
    let t_elems: Vec<&Pat> = tsl.elems.iter().collect();
    let c_rest = c_elems.iter().position(|p| is_rest_pat(p));
    let t_rest = t_elems.iter().position(|p| is_rest_pat(p));

    if let Some(cr) = c_rest {
        let c_pre = &c_elems[..cr];
        let c_suf = &c_elems[cr + 1..];
        if c_pre.is_empty() && c_suf.is_empty() {
            return true;
        }
        let (t_pre, t_suf) = match t_rest {
            Some(tr) => (&t_elems[..tr], &t_elems[tr + 1..]),
            None => (&t_elems[..], &t_elems[t_elems.len()..]),
        };
        let min_target_len = if t_rest.is_some() {
            t_pre.len() + t_suf.len()
        } else {
            t_elems.len()
        };
        if min_target_len < c_pre.len() + c_suf.len() {
            return false;
        }
        let check_elem = |ce: &Pat, te: &Pat| {
            if pat_mentions_enum(te, enum_names, variants, unqualified_variants) {
                pat_covers_new_variant(ce, te, enum_names, variants, unqualified_variants)
            } else {
                pat_subsumes_sibling(ce, te, unqualified_variants)
            }
        };
        let pre_ok = c_pre.iter().enumerate().all(|(idx, ce)| {
            t_pre.get(idx).map_or_else(
                || is_catch_all_pat(ce, unqualified_variants),
                |te| check_elem(ce, te),
            )
        });
        let suf_ok = c_suf.iter().rev().enumerate().all(|(ridx, ce)| {
            let te_opt = if t_rest.is_some() {
                t_suf.get(t_suf.len().wrapping_sub(1 + ridx))
            } else {
                t_elems.get(t_elems.len().wrapping_sub(1 + ridx))
            };
            te_opt.map_or_else(
                || is_catch_all_pat(ce, unqualified_variants),
                |te| check_elem(ce, te),
            )
        });
        return pre_ok && suf_ok;
    }

    if t_rest.is_some() || c_elems.len() != t_elems.len() {
        return false;
    }
    c_elems.iter().zip(&t_elems).all(|(ce, te)| {
        if pat_mentions_enum(te, enum_names, variants, unqualified_variants) {
            pat_covers_new_variant(ce, te, enum_names, variants, unqualified_variants)
        } else {
            pat_subsumes_sibling(ce, te, unqualified_variants)
        }
    })
}

fn pat_subsumes_sibling(
    cover: &Pat,
    target: &Pat,
    unqualified_variants: &BTreeSet<String>,
) -> bool {
    if is_catch_all_pat(cover, unqualified_variants) {
        return true;
    }
    match (cover, target) {
        (Pat::Paren(c), t) => pat_subsumes_sibling(&c.pat, t, unqualified_variants),
        (c, Pat::Paren(t)) => pat_subsumes_sibling(c, &t.pat, unqualified_variants),
        (Pat::Reference(c), Pat::Reference(t)) => {
            pat_subsumes_sibling(&c.pat, &t.pat, unqualified_variants)
        }
        (Pat::Rest(_), Pat::Rest(_)) => true,
        (Pat::Lit(cl), Pat::Lit(tl)) => cl.lit == tl.lit,
        (Pat::Path(cp), Pat::Path(tp)) => path_last_ident(&cp.path) == path_last_ident(&tp.path),
        (Pat::Tuple(ct), Pat::Tuple(tt)) if ct.elems.len() == tt.elems.len() => ct
            .elems
            .iter()
            .zip(&tt.elems)
            .all(|(ce, te)| pat_subsumes_sibling(ce, te, unqualified_variants)),
        (Pat::TupleStruct(cts), Pat::TupleStruct(tts))
            if path_last_ident(&cts.path) == path_last_ident(&tts.path)
                && cts.elems.len() == tts.elems.len() =>
        {
            cts.elems
                .iter()
                .zip(&tts.elems)
                .all(|(ce, te)| pat_subsumes_sibling(ce, te, unqualified_variants))
        }
        _ => false,
    }
}

fn path_last_ident(path: &syn::Path) -> Option<String> {
    path.segments.last().map(|s| s.ident.to_string())
}
