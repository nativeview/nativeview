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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::item::{ItemKind, JsName, LinkItem};
use crate::minify::{IdentKind, for_each_ident_kind};

const MAX_ROUNDS: usize = 3;
const MAX_TINY_RET_BYTES: usize = 64;
const MAX_TAIL_CALL_BYTES: usize = 96;
const MAX_SINGLE_USE_BYTES: usize = 120;

enum InlineKind {
    /// `function F(p...){return <expr>}`
    RetExpr { params: Vec<String>, expr: String, in_order_strict: bool },
    /// `function F(p...){<call>}` (no `return`; only inlined in void statement position)
    VoidCall { params: Vec<String>, expr: String, in_order_strict: bool },
    /// `function F(){}` (zero-param empty no-op; only dropped in void statement position)
    EmptyNoop,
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
            // Allow dropping void calls to fixed-name empty no-ops (e.g. `___rust_no_alloc_shim_is_unstable_v2`).
            if is_inlinable_item(item, &properties) || matches!(kind, InlineKind::EmptyNoop) {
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
        return params.is_empty().then_some(InlineKind::EmptyNoop);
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
    if expr.len() <= MAX_TAIL_CALL_BYTES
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

fn skip_string(bytes: &[u8], mut i: usize) -> usize {
    i += 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == b'"' {
            return i + 1;
        } else {
            i += 1;
        }
    }
    i
}

fn is_unsafe_expr(expr: &str, own_name: &str) -> bool {
    let bytes = expr.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = skip_string(bytes, i),
            b';' | b'{' | b'}' => return true,
            b'=' if bytes.get(i + 1) == Some(&b'>') => return true,
            b'=' if bytes.get(i + 1) != Some(&b'=')
                && (i == 0 || !matches!(bytes[i - 1], b'=' | b'!' | b'<' | b'>')) =>
            {
                return true;
            }
            _ => i += 1,
        }
    }
    let mut out = Vec::new();
    for_each_ident_kind(expr, |_, ident, kind| {
        if kind == IdentKind::Code
            && (ident == own_name
                || matches!(
                    ident,
                    "let" | "const" | "var" | "function" | "return" | "throw"
                        | "delete" | "yield" | "await" | "this" | "arguments" | "eval"
                ))
        {
            out.push(());
        }
    });
    !out.is_empty()
}

fn is_simple_call_expr(expr: &str) -> bool {
    let bytes = expr.as_bytes();
    if bytes.is_empty() || *bytes.last().unwrap_or(&0) != b')' {
        return false;
    }
    let mut i = 0usize;
    let is_start = |c: u8| c.is_ascii_alphabetic() || c == b'_' || c == b'$';
    let is_part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    if !is_start(bytes[0]) {
        return false;
    }
    while i < bytes.len() && is_part(bytes[i]) {
        i += 1;
    }
    // Allow optional `.prop` (e.g. `__rt.vec_dealloc(...)`).
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        if !bytes.get(i).copied().is_some_and(is_start) {
            return false;
        }
        while i < bytes.len() && is_part(bytes[i]) {
            i += 1;
        }
    }
    if bytes.get(i) != Some(&b'(') {
        return false;
    }
    find_matching_paren(expr, i) == Some(bytes.len() - 1)
}

/// Checks each param occurs at most once in `expr`, and whether all params appear in strict
/// unconditional left-to-right order `0, 1, ..., n-1`.
fn analyze_param_uses(expr: &str, params: &[String]) -> (bool, bool) {
    let mut counts = vec![0usize; params.len()];
    let mut order: Vec<usize> = Vec::with_capacity(params.len());
    for_each_ident_kind(expr, |_, ident, kind| {
        if kind != IdentKind::Code {
            return;
        }
        if let Some(pos) = params.iter().position(|p| p == ident) {
            counts[pos] += 1;
            order.push(pos);
        }
    });
    if counts.iter().any(|&c| c > 1) {
        return (false, false);
    }
    let has_branching = expr_has_short_circuit(expr);
    let in_order_strict = !has_branching
        && order.len() == params.len()
        && order.iter().enumerate().all(|(i, &p)| i == p);
    (true, in_order_strict)
}

fn expr_has_short_circuit(expr: &str) -> bool {
    let bytes = expr.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = skip_string(bytes, i),
            b'?' => return true,
            b'&' if bytes.get(i + 1) == Some(&b'&') => return true,
            b'|' if bytes.get(i + 1) == Some(&b'|') => return true,
            _ => i += 1,
        }
    }
    false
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
            InlineKind::EmptyNoop => {
                if args.is_empty() && is_void_stmt_pos(bytes, at, close + 1) {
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

fn is_decl_or_new(text: &str, at: usize) -> bool {
    let prefix = text[..at].trim_end();
    prefix.ends_with("function")
        || prefix.ends_with("new")
            && !prefix.as_bytes()[..prefix.len() - 3]
                .last()
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'$')
}

fn is_void_stmt_pos(bytes: &[u8], start: usize, end: usize) -> bool {
    let prev = prev_non_ws(bytes, start);
    let next = next_non_ws(bytes, end);
    matches!(prev, Some(b'{' | b';' | b'}')) && matches!(next, Some(b';' | b'}'))
}

fn prev_non_ws(bytes: &[u8], mut pos: usize) -> Option<u8> {
    while pos > 0 {
        pos -= 1;
        if !matches!(bytes[pos], b' ' | b'\t' | b'\n' | b'\r') {
            return Some(bytes[pos]);
        }
    }
    None
}

pub(super) fn next_non_ws(bytes: &[u8], mut pos: usize) -> Option<u8> {
    while pos < bytes.len() {
        if !matches!(bytes[pos], b' ' | b'\t' | b'\n' | b'\r') {
            return Some(bytes[pos]);
        }
        pos += 1;
    }
    None
}

fn find_matching_paren(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = skip_string(bytes, i),
            b'(' => { depth += 1; i += 1; }
            b')' => {
                depth -= 1;
                if depth == 0 { return Some(i); }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

fn split_args(args_str: &str) -> Vec<&str> {
    if args_str.trim().is_empty() {
        return Vec::new();
    }
    let bytes = args_str.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let (mut paren, mut brack, mut brace, mut i) = (0usize, 0usize, 0usize, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = skip_string(bytes, i),
            b'(' => { paren += 1; i += 1; }
            b')' => { paren = paren.saturating_sub(1); i += 1; }
            b'[' => { brack += 1; i += 1; }
            b']' => { brack = brack.saturating_sub(1); i += 1; }
            b'{' => { brace += 1; i += 1; }
            b'}' => { brace = brace.saturating_sub(1); i += 1; }
            b',' if paren == 0 && brack == 0 && brace == 0 => {
                out.push(args_str[start..i].trim());
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    out.push(args_str[start..].trim());
    out
}

fn is_atomic_pure(expr: &str) -> bool {
    let s = expr.trim();
    if s.is_empty() {
        return false;
    }
    if matches!(s, "void 0" | "null" | "true" | "false" | "!0" | "!1") {
        return true;
    }
    let b = s.as_bytes();
    if b[0] == b'"' && b.len() >= 2 && b[b.len() - 1] == b'"' {
        // Check it is a single string literal.
        let mut i = 1;
        while i + 1 < b.len() {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                return false;
            } else {
                i += 1;
            }
        }
        return i == b.len() - 1;
    }
    if (b[0].is_ascii_digit() || (b[0] == b'-' && b.len() > 1 && b[1].is_ascii_digit()))
        && b[1..].iter().all(|c| c.is_ascii_alphanumeric() || *c == b'.' || *c == b'n')
    {
        return true;
    }
    let is_start = |c: u8| c.is_ascii_alphabetic() || c == b'_' || c == b'$';
    let is_part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    is_start(b[0]) && b[1..].iter().all(|&c| is_part(c))
}

fn substitute_params(expr: &str, params: &[String], args: &[&str]) -> String {
    if params.is_empty() {
        return expr.to_owned();
    }
    let bytes = expr.as_bytes();
    let mut out = String::with_capacity(expr.len() + 16);
    let mut cursor = 0usize;
    for_each_ident_kind(expr, |at, ident, kind| {
        if kind != IdentKind::Code {
            return;
        }
        if let Some(pos) = params.iter().position(|p| p == ident) {
            let arg = args[pos];
            out.push_str(&expr[cursor..at]);
            let prev = prev_non_ws(bytes, at);
            let next = next_non_ws(bytes, at + ident.len());
            let in_delim = matches!(prev, None | Some(b'(' | b',' | b'[' | b':'))
                && matches!(next, None | Some(b')' | b',' | b']' | b'}'));
            let adj_hazard = (prev == Some(b'-') && arg.starts_with('-'))
                || (prev == Some(b'+') && arg.starts_with('+'))
                || (next == Some(b'.') && arg.as_bytes().first().is_some_and(u8::is_ascii_digit));
            if !adj_hazard && (is_atomic_pure(arg) || (in_delim && !has_top_level_comma(arg))) {
                out.push_str(arg);
            } else {
                out.push('(');
                out.push_str(arg);
                out.push(')');
            }
            cursor = at + ident.len();
        }
    });
    out.push_str(&expr[cursor..]);
    out
}

fn has_top_level_comma(s: &str) -> bool {
    split_args(s).len() > 1
}

fn needs_outer_parens(inlined: &str, bytes: &[u8], start: usize, end: usize) -> bool {
    let prev = prev_non_ws(bytes, start);
    let next = next_non_ws(bytes, end);
    if (prev == Some(b'-') && inlined.starts_with('-'))
        || (prev == Some(b'+') && inlined.starts_with('+'))
        || (next == Some(b'.') && inlined.as_bytes().first().is_some_and(u8::is_ascii_digit))
    {
        return true;
    }
    if is_atomic_pure(inlined) || is_simple_call_expr(inlined) {
        return false;
    }
    // Safe without outer parens in `x = <inlined>;`, `return <inlined>;`, `f(<inlined>)`, `a[<inlined>]`.
    let safe_prev = matches!(prev, Some(b'=' | b'(' | b',' | b'[' | b':' | b';' | b'{'));
    let safe_next = matches!(next, Some(b';' | b')' | b',' | b']' | b'}'));
    let starts_object = inlined.starts_with('{');
    if starts_object && matches!(prev, Some(b';' | b'{' | b'}')) {
        return true;
    }
    !(safe_prev && safe_next && !has_top_level_comma(inlined))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::{ItemMap, Linkage};

    fn make_fn(name: &str, body: &str, refs: &[&str], linkage: Linkage) -> LinkItem {
        LinkItem {
            name: JsName::new(name.to_owned()),
            kind: ItemKind::Fn,
            js: format!("function {name}{body}\n"),
            refs: refs.iter().map(|r| JsName::new((*r).to_owned())).collect(),
            zombies: Vec::new(),
            seeds: Vec::new(),
            ir: None,
            linkage,
            debug_path: name.to_owned(),
            map: ItemMap::default(),
            dts: None,
        }
    }

    #[test]
    fn inlines_tail_call_wrappers_identity_and_empty_noops_and_preserves_fn_ptrs() {
        let mut table = BTreeMap::new();
        for item in [
            make_fn("noop$h0", "(){}", &[], Linkage::internal()),
            make_fn("id$h1", "(a){return a}", &[], Linkage::internal()),
            make_fn("wrap$h2", "(a){return target$h3(a,24,8)}", &["target$h3"], Linkage::internal()),
            make_fn("voidw$h4", "(a){target$h3(a,16,4)}", &["target$h3"], Linkage::internal()),
            make_fn("target$h3", "(a,b,c){let d=a+b+c;return d*2}", &[], Linkage::internal()),
            make_fn("kept_ptr$h5", "(a){return a+1}", &[], Linkage::internal()),
            make_fn(
                "entry",
                "(a){noop$h0();voidw$h4(a);let b=kept_ptr$h5;return id$h1(wrap$h2(a))+b(1)}",
                &["noop$h0", "voidw$h4", "kept_ptr$h5", "id$h1", "wrap$h2"],
                Linkage::exported("entry".into()),
            ),
        ] {
            table.insert(item.name.clone(), item);
        }
        let mut reachable: Vec<JsName> = table.keys().cloned().collect();
        let removed = inline_tiny_functions(&mut table, &mut reachable);
        assert_eq!(removed, 4);
        assert!(!table.contains_key(&JsName::new("noop$h0".into())));
        assert!(!table.contains_key(&JsName::new("id$h1".into())));
        assert!(!table.contains_key(&JsName::new("wrap$h2".into())));
        assert!(!table.contains_key(&JsName::new("voidw$h4".into())));
        assert!(table.contains_key(&JsName::new("kept_ptr$h5".into())));
        assert_eq!(
            table[&JsName::new("entry".into())].js,
            "function entry(a){target$h3(a,16,4);let b=kept_ptr$h5;return target$h3(a,24,8)+b(1)}\n"
        );
    }

    #[test]
    fn refuses_reordered_or_conditional_inline_on_effectful_args() {
        let mut table = BTreeMap::new();
        for item in [
            make_fn("swap$h0", "(a,b){return b-a}", &[], Linkage::internal()),
            make_fn("side$h1", "(){return -1}", &[], Linkage::internal()),
            make_fn(
                "entry",
                "(x){return x-side$h1()+swap$h0(side$h1(),x)+swap$h0(1,2)}",
                &["swap$h0", "side$h1"],
                Linkage::exported("entry".into()),
            ),
        ] {
            table.insert(item.name.clone(), item);
        }
        let mut reachable: Vec<JsName> = table.keys().cloned().collect();
        let _ = inline_tiny_functions(&mut table, &mut reachable);
        // `side$h1()` -> `-1` keeps parens after `-` (`x-(-1)`) and after `b-` (`x-(-1)`).
        assert_eq!(
            table[&JsName::new("entry".into())].js,
            "function entry(x){return x-(-1)+(x-(-1))+(2-1)}\n"
        );
    }
}
