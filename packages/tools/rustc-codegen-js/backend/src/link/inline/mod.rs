//! Link-time tiny-function and pure tail-call wrapper inlining (`js-minify=on`).
//!
//! Runs after ICF on compact local-minified function definitions:
//! - Inlines tiny single-return functions (`<= 64` bytes), pure tail-call return wrappers
//!   (`function F(a,b){return G(a,b,...)}` up to `96` bytes), single-use tiny returns (up to `120`
//!   bytes), and void tail-call wrappers (`function F(a){G(a,...)}`) in statement position.
//! - Strictly preserves JavaScript evaluation order and side effects: parameters must appear at
//!   most once in the body, and any body that reorders, drops, or conditionally evaluates a
//!   parameter only inlines at call sites whose arguments are pure atomic expressions.
//! - Removes inlined functions once zero references remain across all surviving reachable items.

mod syntax;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::item::{ItemKind, JsName, LinkItem};
use crate::minify::{IdentKind, for_each_ident_kind};

pub(in crate::link) use syntax::{find_matching_delim, next_non_ws, prev_non_ws};
use syntax::{
    analyze_param_uses, find_matching_paren, is_atomic_pure, is_decl_or_new, is_simple_call_expr,
    is_unsafe_expr, is_void_stmt_pos, needs_outer_parens, split_args, substitute_params,
};

const MAX_ROUNDS: usize = 5;
const MAX_TINY_RET_BYTES: usize = 64;
const MAX_TAIL_CALL_BYTES: usize = 96;
const MAX_SINGLE_USE_BYTES: usize = 256;

enum InlineKind {
    /// `function F(p...){return <expr>}`
    RetExpr { params: Vec<String>, expr: String, in_order_strict: bool },
    /// `function F(p...){<call>}` (no `return`; only inlined in void statement position)
    VoidCall { params: Vec<String>, expr: String, in_order_strict: bool },
    /// `function F(p...){}` (empty no-op; dropped in void statement position when all args are pure)
    EmptyNoop { arity: usize },
}

/// Inlines eligible tiny functions and tail-call wrappers across `table` / `reachable`, returning
/// the number of eliminated functions.
pub(super) fn inline_tiny_functions(
    table: &mut BTreeMap<JsName, LinkItem>,
    reachable: &mut Vec<JsName>,
) -> usize {
    let mut eliminated = 0usize;
    for _ in 0..MAX_ROUNDS {
        let mut properties: HashSet<String> = HashSet::new();
        let mut ref_counts: HashMap<String, usize> = HashMap::new();
        for name in reachable.iter() {
            let Some(item) = table.get(name) else { continue };
            for_each_ident_kind(&item.js, |_, ident, kind| {
                if kind == IdentKind::Property {
                    properties.insert(ident.to_owned());
                } else if ident != name.as_str() {
                    *ref_counts.entry(ident.to_owned()).or_default() += 1;
                }
            });
        }

        let mut candidates: HashMap<String, InlineKind> = HashMap::new();
        for name in reachable.iter() {
            let Some(item) = table.get(name) else { continue };
            let uses = ref_counts.get(name.as_str()).copied().unwrap_or(0);
            if uses == 0 || item.kind != ItemKind::Fn || properties.contains(item.name.as_str()) {
                continue;
            }
            let Some(kind) = classify_fn(item, uses) else { continue };
            // Allow dropping void calls to fixed-name zero-arg empty no-ops (e.g.
            // `___rust_no_alloc_shim_is_unstable_v2`), and all internal inlinable functions.
            if is_inlinable_item(item, &properties)
                || matches!(kind, InlineKind::EmptyNoop { arity: 0 })
            {
                candidates.insert(name.as_str().to_owned(), kind);
            }
        }
        if candidates.is_empty() {
            break;
        }

        let mut any_rewritten = false;
        let snapshot_names: Vec<JsName> = reachable.clone();
        for name in &snapshot_names {
            let Some(item) = table.get_mut(name) else { continue };
            let mentions_cand = item.refs.iter().any(|r| candidates.contains_key(r.as_str()));
            if !mentions_cand {
                continue;
            }
            let (new_js, changed) = rewrite_calls(&item.js, item.name.as_str(), &candidates);
            if changed {
                any_rewritten = true;
                item.js = new_js;
                let mut new_refs = BTreeSet::new();
                for_each_ident_kind(&item.js, |_, ident, kind| {
                    if kind == IdentKind::Code && ident != item.name.as_str() {
                        new_refs.insert(JsName::new(ident.to_owned()));
                    }
                });
                item.refs = new_refs;
            }
        }

        if !any_rewritten {
            break;
        }

        // Remove any candidate whose remaining live reference count dropped to zero.
        let mut live_refs: HashSet<String> = HashSet::new();
        for name in reachable.iter() {
            if let Some(item) = table.get(name) {
                for r in &item.refs {
                    live_refs.insert(r.as_str().to_owned());
                }
            }
        }
        let dead: HashSet<String> = candidates
            .keys()
            .filter(|name| {
                !live_refs.contains(name.as_str())
                    && table
                        .get(&JsName::new((*name).clone()))
                        .is_some_and(|it| !it.linkage.root && !it.linkage.exported)
            })
            .cloned()
            .collect();
        if dead.is_empty() {
            break;
        }
        eliminated += dead.len();
        reachable.retain(|n| !dead.contains(n.as_str()));
        for d in dead {
            table.remove(&JsName::new(d));
        }
    }
    eliminated
}

fn is_inlinable_item(item: &LinkItem, properties: &HashSet<String>) -> bool {
    item.kind == ItemKind::Fn
        && item.linkage.fixed_name.is_none()
        && !item.linkage.root
        && !item.linkage.exported
        && !properties.contains(item.name.as_str())
}

fn classify_fn(item: &LinkItem, uses: usize) -> Option<InlineKind> {
    let code = item.code().trim();
    let rest = code.strip_prefix("function ")?;
    let rest = rest.strip_prefix(item.name.as_str())?;
    let rest = rest.strip_prefix('(')?;
    let close_paren = rest.find(')')?;
    let params_str = &rest[..close_paren];
    let body_block = rest[close_paren + 1..].trim();
    let body = body_block.strip_prefix('{')?.strip_suffix('}')?.trim();

    let params: Vec<String> = if params_str.is_empty() {
        Vec::new()
    } else {
        params_str.split(',').map(|p| p.trim().to_owned()).collect()
    };
    if params.iter().any(|p| p.is_empty() || p.starts_with("...")) {
        return None;
    }

    if body.is_empty() {
        return Some(InlineKind::EmptyNoop { arity: params.len() });
    }

    if let Some(expr_raw) = body.strip_prefix("return") {
        let first_ch = expr_raw.chars().next()?;
        if !matches!(first_ch, ' ' | '(' | '[' | '{' | '"' | '!' | '-' | '~') {
            return None;
        }
        let expr = expr_raw.trim().trim_end_matches(';').trim();
        if expr.is_empty() || is_unsafe_expr(expr, item.name.as_str()) {
            return None;
        }
        let is_tail_call = is_simple_call_expr(expr);
        let max_len = if uses == 1 {
            MAX_SINGLE_USE_BYTES
        } else if is_tail_call {
            MAX_TAIL_CALL_BYTES
        } else {
            MAX_TINY_RET_BYTES
        };
        if expr.len() > max_len {
            return None;
        }
        let (ok, in_order_strict) = analyze_param_uses(expr, &params);
        if !ok {
            return None;
        }
        return Some(InlineKind::RetExpr { params, expr: expr.to_owned(), in_order_strict });
    }

    // Pure void tail-call wrapper: `function F(a){G(a,24,8)}`
    let expr = body.trim_end_matches(';').trim();
    let max_void_len = if uses == 1 { MAX_SINGLE_USE_BYTES } else { MAX_TAIL_CALL_BYTES };
    if expr.len() <= max_void_len
        && is_simple_call_expr(expr)
        && !is_unsafe_expr(expr, item.name.as_str())
    {
        let (ok, in_order_strict) = analyze_param_uses(expr, &params);
        if ok {
            return Some(InlineKind::VoidCall { params, expr: expr.to_owned(), in_order_strict });
        }
    }
    None
}

fn rewrite_calls(
    text: &str,
    own_name: &str,
    candidates: &HashMap<String, InlineKind>,
) -> (String, bool) {
    let bytes = text.as_bytes();
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut blocked_until = 0usize;

    for_each_ident_kind(text, |at, ident, kind| {
        if kind != IdentKind::Code || at < blocked_until || ident == own_name {
            return;
        }
        let Some(cand) = candidates.get(ident) else { return };
        let open = at + ident.len();
        if bytes.get(open) != Some(&b'(') {
            return;
        }
        // Never rewrite `function F(...)` or `new F(...)`.
        if is_decl_or_new(text, at) {
            return;
        }
        let Some(close) = find_matching_paren(text, open) else { return };
        let args_str = &text[open + 1..close];
        let args = split_args(args_str);

        match cand {
            InlineKind::EmptyNoop { arity } => {
                if args.len() == *arity
                    && is_void_stmt_pos(bytes, at, close + 1)
                    && args.iter().all(|a| is_atomic_pure(a))
                {
                    let end = if bytes.get(close + 1) == Some(&b';') { close + 2 } else { close + 1 };
                    edits.push((at, end, String::new()));
                    blocked_until = end;
                }
            }
            InlineKind::VoidCall { params, expr, in_order_strict } => {
                if args.len() != params.len() || !is_void_stmt_pos(bytes, at, close + 1) {
                    return;
                }
                if !*in_order_strict && !args.iter().all(|a| is_atomic_pure(a)) {
                    return;
                }
                let inlined = substitute_params(expr, params, &args);
                edits.push((at, close + 1, inlined));
                blocked_until = close + 1;
            }
            InlineKind::RetExpr { params, expr, in_order_strict } => {
                if args.len() != params.len() {
                    return;
                }
                if !*in_order_strict && !args.iter().all(|a| is_atomic_pure(a)) {
                    return;
                }
                let mut inlined = substitute_params(expr, params, &args);
                if needs_outer_parens(&inlined, bytes, at, close + 1) {
                    inlined = format!("({inlined})");
                }
                edits.push((at, close + 1, inlined));
                blocked_until = close + 1;
            }
        }
    });

    if edits.is_empty() {
        return (text.to_owned(), false);
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for (start, end, rep) in edits {
        out.push_str(&text[cursor..start]);
        out.push_str(&rep);
        cursor = end;
    }
    out.push_str(&text[cursor..]);
    (out, true)
}
