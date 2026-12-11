//! Type inference helpers for [`super::Resolver`]: return types, field types, callback closure
//! parameter types, passthrough standard-library methods, and type annotations.

use crate::api::code_refs::lex::{Tok, Token, lex};
use crate::api::{ApiIndex, ApiItemKind, ApiScope, ResolvedApiLink};

/// Standard-library methods whose return value preserves the receiver's inner API type
/// (`client.capabilities().ok()?`, `devices.first()`, `photo.clone()`, …).
pub(super) const PASSTHROUGH_STD_METHODS: &[&str] = &[
    "ok",
    "unwrap",
    "expect",
    "unwrap_or_default",
    "as_ref",
    "as_mut",
    "as_deref",
    "as_deref_mut",
    "clone",
    "cloned",
    "copied",
    "deref",
    "first",
    "last",
    "get",
    "get_mut",
    "next",
    "iter",
    "iter_mut",
    "into_iter",
];

/// Primary indexed API type named by a Rust type expression slice `toks` of `src`:
/// unwraps `Result<T, E>` (ignoring `E`), `Option<T>`, `Vec<T>`, `&[T]`, `Box<T>`, `Arc<T>`,
/// and resolves `Self` / `owner_name` to `owner_idx`.
pub(super) fn primary_type_in_tokens(
    index: &ApiIndex,
    scope: &ApiScope,
    src: &str,
    toks: &[Token],
    owner: Option<(usize, &str)>,
) -> Option<usize> {
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        if t.tok != Tok::Ident {
            i += 1;
            continue;
        }
        let name = &src[t.start..t.end];
        // For `Result<OkTy, ErrTy>`, only inspect the `OkTy` type argument so `Result<(), Err>`
        // never infers the error type as the unwrapped value.
        if name == "Result" && toks.get(i + 1).is_some_and(|n| n.tok == Tok::Punct(b'<')) {
            let end = find_first_generic_arg_end(toks, i + 2);
            return primary_type_in_tokens(index, scope, src, &toks[i + 2..end], owner);
        }
        if let Some((owner_idx, owner_name)) = owner
            && (name == "Self" || name == owner_name)
        {
            return Some(owner_idx);
        }
        if let Some(link) = index
            .resolve_type_reference(name, scope)
            .filter(|l| l.item.kind != ApiItemKind::Constant)
        {
            return Some(link.item_idx);
        }
        i += 1;
    }
    None
}

/// Index of the `,` or `>` ending the first generic argument starting at `start` (right after `<`).
fn find_first_generic_arg_end(toks: &[Token], start: usize) -> usize {
    let mut angles = 0usize;
    let mut parens = 0usize;
    for (idx, t) in toks.iter().enumerate().skip(start) {
        match t.tok {
            Tok::Punct(b'<') => angles += 1,
            Tok::Punct(b'>') => {
                if angles == 0 && parens == 0 {
                    return idx;
                }
                angles = angles.saturating_sub(1);
            }
            Tok::Punct(b'(' | b'[') => parens += 1,
            Tok::Punct(b')' | b']') => parens = parens.saturating_sub(1),
            Tok::Punct(b',') if angles == 0 && parens == 0 => return idx,
            _ => {}
        }
    }
    toks.len()
}

/// Return type of calling `link` (from the top-level `-> Ret` outside parameter parens).
pub(super) fn returned_type(
    index: &ApiIndex,
    scope: &ApiScope,
    link: &ResolvedApiLink<'_>,
) -> Option<usize> {
    let sig = link.signature;
    let toks = lex(sig);
    let mut parens = 0usize;
    let mut angles = 0usize;
    let mut ret_start = None;
    for i in 0..toks.len() {
        match toks[i].tok {
            Tok::Punct(b'(' | b'[') => parens += 1,
            Tok::Punct(b')' | b']') => parens = parens.saturating_sub(1),
            Tok::Punct(b'<') => angles += 1,
            Tok::Punct(b'>') => angles = angles.saturating_sub(1),
            Tok::Punct(b'-')
                if parens == 0
                    && angles == 0
                    && toks
                        .get(i + 1)
                        .is_some_and(|n| n.tok == Tok::Punct(b'>') && toks[i].end == n.start) =>
            {
                ret_start = Some(i + 2);
                break;
            }
            _ => {}
        }
    }
    let start = ret_start?;
    let owner = link.member.map(|_| (link.item_idx, link.item.name.as_str()));
    primary_type_in_tokens(index, scope, sig, &toks[start..], owner)
}

/// Type of a struct field member (`pub field_name: Type` -> primary indexed API type).
pub(super) fn field_type(
    index: &ApiIndex,
    scope: &ApiScope,
    link: &ResolvedApiLink<'_>,
) -> Option<usize> {
    let (_, ty_src) = link.signature.split_once(':')?;
    let toks = lex(ty_src);
    primary_type_in_tokens(index, scope, ty_src, &toks, None)
}

/// Callback closure parameter types declared in a callable's signature, e.g.
/// `on_done: Box<dyn FnOnce(Result<CapturedPhoto, NvModStatus>) + Send>` -> `[Some(CapturedPhoto)]`.
pub(super) fn closure_param_types(
    index: &ApiIndex,
    scope: &ApiScope,
    sig: &str,
) -> Vec<Option<usize>> {
    let toks = lex(sig);
    let mut i = 0;
    while i < toks.len() {
        if toks[i].tok == Tok::Ident
            && matches!(&sig[toks[i].start..toks[i].end], "FnOnce" | "FnMut" | "Fn")
            && toks.get(i + 1).is_some_and(|t| t.tok == Tok::Punct(b'('))
        {
            let mut out = Vec::new();
            let mut arg_start = i + 2;
            let mut depth = 0usize;
            let mut j = i + 2;
            while j < toks.len() {
                match toks[j].tok {
                    Tok::Punct(b'(' | b'[' | b'<') => depth += 1,
                    Tok::Punct(b']' | b'>') => depth = depth.saturating_sub(1),
                    Tok::Punct(b')') => {
                        if depth == 0 {
                            if arg_start < j {
                                out.push(primary_type_in_tokens(
                                    index,
                                    scope,
                                    sig,
                                    &toks[arg_start..j],
                                    None,
                                ));
                            }
                            return out;
                        }
                        depth = depth.saturating_sub(1);
                    }
                    Tok::Punct(b',') if depth == 0 => {
                        out.push(primary_type_in_tokens(
                            index,
                            scope,
                            sig,
                            &toks[arg_start..j],
                            None,
                        ));
                        arg_start = j + 1;
                    }
                    _ => {}
                }
                j += 1;
            }
            return out;
        }
        i += 1;
    }
    Vec::new()
}

/// Maximum tokens inspected in a candidate closure header `|...|` before bailing out so
/// malformed input like repeated `|<` or `|(` stays strictly O(n).
const MAX_CLOSURE_HEADER_TOKENS: usize = 64;
/// Maximum tokens inspected in a closure's `-> Ret {` return type before bailing out.
const MAX_CLOSURE_RET_TOKENS: usize = 32;

/// Inspects a potential closure parameter list starting at `|` token `open`.
/// Returns `Some((close_pipe_idx, is_block_body))` when `open..=close_pipe_idx` is a syntactically
/// valid Rust closure header (`|a|`, `|mut x, y: &T|`, `|x| -> R { … }`), or `None` for `||`
/// or bitwise/pattern `|`.
pub(super) fn scan_closure_header(src: &str, toks: &[Token], open: usize) -> Option<(usize, bool)> {
    // Reject `||` (empty closure or logical OR) — no parameters to bind.
    if toks
        .get(open + 1)
        .is_some_and(|t| t.tok == Tok::Punct(b'|'))
    {
        return None;
    }
    // Check what precedes `|` so `a | b` or `A::X | A::Y` is never mistaken for a closure.
    if open > 0 {
        let prev = toks[open - 1];
        let allowed = match prev.tok {
            Tok::Punct(b'(' | b'[' | b'{' | b',' | b';' | b'=' | b':' | b'>' | b'&' | b'!') => {
                true
            }
            Tok::Ident => matches!(&src[prev.start..prev.end], "move" | "return" | "async"),
            _ => false,
        };
        if !allowed {
            return None;
        }
    }
    // Scan parameters until the matching `|` at nesting depth 0 (strictly bounded).
    let limit = (open + 1 + MAX_CLOSURE_HEADER_TOKENS).min(toks.len());
    let mut j = open + 1;
    let mut angles = 0usize;
    let mut parens = 0usize;
    let mut saw_param_ident = false;
    while j < limit {
        match toks[j].tok {
            Tok::Punct(b'|') if angles == 0 && parens == 0 => {
                if !saw_param_ident {
                    return None;
                }
                let is_block = closure_body_is_block(toks, j + 1);
                return Some((j, is_block));
            }
            Tok::Punct(b';' | b'{' | b'}') => return None,
            Tok::Punct(b'<') => angles += 1,
            Tok::Punct(b'>') => {
                if angles == 0 {
                    return None;
                }
                angles -= 1;
            }
            Tok::Punct(b'(' | b'[') => parens += 1,
            Tok::Punct(b')' | b']') => {
                if parens == 0 {
                    return None;
                }
                parens -= 1;
            }
            Tok::Ident if angles == 0 && parens == 0 => {
                saw_param_ident = true;
            }
            _ => {}
        }
        j += 1;
    }
    None
}

/// Returns `true` if the tokens after a closure's closing `|` start a `{ … }` body (either
/// immediately `{` or after an explicit return type `-> Ret {`).
fn closure_body_is_block(toks: &[Token], mut i: usize) -> bool {
    if toks.get(i).is_some_and(|t| t.tok == Tok::Punct(b'{')) {
        return true;
    }
    if toks.get(i).is_some_and(|t| t.tok == Tok::Punct(b'-'))
        && toks
            .get(i + 1)
            .is_some_and(|t| t.tok == Tok::Punct(b'>') && toks[i].end == t.start)
    {
        i += 2;
        let limit = (i + MAX_CLOSURE_RET_TOKENS).min(toks.len());
        let mut angles = 0usize;
        let mut parens = 0usize;
        while i < limit {
            match toks[i].tok {
                Tok::Punct(b'{') if angles == 0 && parens == 0 => return true,
                Tok::Punct(b';' | b',' | b'}') if angles == 0 && parens == 0 => return false,
                Tok::Punct(b'<') => angles += 1,
                Tok::Punct(b'>') => angles = angles.saturating_sub(1),
                Tok::Punct(b'(' | b'[') => parens += 1,
                Tok::Punct(b')' | b']') => parens = parens.saturating_sub(1),
                _ => {}
            }
            i += 1;
        }
    }
    false
}
