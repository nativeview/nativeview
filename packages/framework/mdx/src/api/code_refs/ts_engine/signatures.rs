//! Multi-language declaration signature type extractor powered by Tree-sitter CSTs.
//!
//! Extracts return type, parameter types, callback/closure parameter types, and field types from
//! [`ApiItem::signature`] / [`ApiMember::signature`] across all 6 SDK languages (`Rust`, `Swift`,
//! `Kotlin`, `Dart`, `Cpp`, `TypeScript`).

use tree_sitter::Node;

use crate::api::{ApiIndex, ApiItemKind, ApiLanguage, ApiScope, ResolvedApiLink};

/// Extracted type metadata of a callable (method, function, constructor) signature.
#[derive(Debug, Default, Clone)]
pub(super) struct SignatureInfo {
    /// Primary indexed API type returned by calling this symbol.
    pub ret_ty: Option<usize>,
    /// Primary indexed API type of each positional parameter (for TS object literals & Swift `.case`).
    pub param_types: Vec<Option<usize>>,
    /// Primary indexed API types of the first callback/closure parameter's arguments.
    pub callback_params: Vec<Option<usize>>,
}

/// Extracts return type, parameter types, and callback parameter types from `link.signature`.
pub(super) fn extract_callable_info(
    index: &ApiIndex,
    scope: &ApiScope,
    link: &ResolvedApiLink<'_>,
) -> SignatureInfo {
    let sig = link.signature.trim();
    if sig.is_empty() {
        return SignatureInfo::default();
    }
    let owner = link.member.map(|_| (link.item_idx, link.item.name.as_str()));
    match scope.language {
        ApiLanguage::Rust => extract_rust_callable(index, scope, sig, owner),
        ApiLanguage::Swift => extract_swift_callable(index, scope, sig, owner),
        ApiLanguage::Kotlin => extract_kotlin_callable(index, scope, sig, owner),
        ApiLanguage::Dart => extract_dart_callable(index, scope, sig, owner),
        ApiLanguage::Cpp => extract_cpp_callable(index, scope, sig, owner),
        ApiLanguage::TypeScript => extract_ts_callable(index, scope, sig, owner),
    }
}

/// Extracts the primary indexed API type of a field member's declaration signature.
pub(super) fn extract_field_type(
    index: &ApiIndex,
    scope: &ApiScope,
    link: &ResolvedApiLink<'_>,
) -> Option<usize> {
    let sig = link.signature.trim();
    if sig.is_empty() {
        return None;
    }
    match scope.language {
        ApiLanguage::Rust | ApiLanguage::Swift | ApiLanguage::Kotlin | ApiLanguage::TypeScript => {
            let (_, ty_src) = sig.split_once(':')?;
            primary_type_in_fragment(index, scope, ty_src, None)
        }
        ApiLanguage::Dart | ApiLanguage::Cpp => {
            // Prefix type syntax: `final RichClipboardPayload? rich`, `std::optional<Foo> bar`.
            // Strip the trailing field name identifier (and optional `= ...` / `;`).
            let before_eq = sig.split('=').next().unwrap_or(sig).trim().trim_end_matches(';').trim();
            let ty_part = strip_trailing_ident(before_eq);
            primary_type_in_fragment(index, scope, ty_part, None)
        }
    }
}

fn strip_trailing_ident(s: &str) -> &str {
    let trimmed = s.trim_end();
    let end = trimmed
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .map_or(0, |i| i + 1);
    trimmed[..end].trim_end()
}

/// Extracts the primary indexed API type from a type expression fragment in `scope.language`.
/// Unwraps `Result<Ok, Err>` / `expected<Ok, Err>` to inspect only the `Ok` argument.
pub(super) fn primary_type_in_fragment(
    index: &ApiIndex,
    scope: &ApiScope,
    ty_src: &str,
    owner: Option<(usize, &str)>,
) -> Option<usize> {
    let trimmed = ty_src.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let name = &trimmed[start..i];
            // Unwrap `Result<OkTy, ErrTy>` and C++ `expected<OkTy, ErrTy>` to only inspect `OkTy`.
            if matches!(name, "Result" | "expected") {
                let rest = trimmed[i..].trim_start();
                if let Some(after_lt) = rest.strip_prefix('<') {
                    let first_arg = first_generic_arg(after_lt);
                    return primary_type_in_fragment(index, scope, first_arg, owner);
                }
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
        } else {
            i += 1;
        }
    }
    None
}

fn first_generic_arg(after_lt: &str) -> &str {
    let mut angles = 0usize;
    let mut parens = 0usize;
    for (idx, b) in after_lt.bytes().enumerate() {
        match b {
            b'<' => angles += 1,
            b'>' => {
                if angles == 0 && parens == 0 {
                    return &after_lt[..idx];
                }
                angles = angles.saturating_sub(1);
            }
            b'(' | b'[' => parens += 1,
            b')' | b']' => parens = parens.saturating_sub(1),
            b',' if angles == 0 && parens == 0 => return &after_lt[..idx],
            _ => {}
        }
    }
    after_lt
}

/// Splits a top-level parameter list `(...)` into `(before_lparen, inner_params, after_rparen)`.
fn split_param_list(sig: &str) -> Option<(&str, &str, &str)> {
    let bytes = sig.as_bytes();
    let mut angles = 0usize;
    let mut lparen = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'<' => angles += 1,
            b'>' => angles = angles.saturating_sub(1),
            b'(' if angles == 0 => {
                lparen = Some(i);
                break;
            }
            _ => {}
        }
    }
    let open = lparen?;
    let mut depth = 0usize;
    for (i, &b) in bytes.iter().enumerate().skip(open) {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&sig[..open], &sig[open + 1..i], &sig[i + 1..]));
                }
            }
            _ => {}
        }
    }
    None
}

/// Splits a comma-separated list respecting `()`, `<>`, `[]`, `{}`.
fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let (mut parens, mut angles, mut brackets, mut braces) = (0usize, 0usize, 0usize, 0usize);
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'(' => parens += 1,
            b')' => parens = parens.saturating_sub(1),
            b'<' => angles += 1,
            b'>' => angles = angles.saturating_sub(1),
            b'[' => brackets += 1,
            b']' => brackets = brackets.saturating_sub(1),
            b'{' => braces += 1,
            b'}' => braces = braces.saturating_sub(1),
            b',' if parens == 0 && angles == 0 && brackets == 0 && braces == 0 => {
                let part = s[start..i].trim();
                if !part.is_empty() {
                    out.push(part);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

/// Extracts parameter types for `name: Type` style languages (Rust, Swift, Kotlin, TypeScript).
fn extract_colon_param_types(
    index: &ApiIndex,
    scope: &ApiScope,
    params: &str,
    skip_self: bool,
) -> Vec<Option<usize>> {
    let mut out = Vec::new();
    for p in split_top_level_commas(params) {
        let trimmed = p.trim();
        if skip_self && (trimmed == "self" || trimmed == "&self" || trimmed == "&mut self") {
            continue;
        }
        let ty_part = trimmed.split_once(':').map_or(trimmed, |(_, t)| t);
        out.push(primary_type_in_fragment(index, scope, ty_part, None));
    }
    out
}

/// Extracts parameter types for `Type name` style languages (C++, Dart).
fn extract_prefix_param_types(
    index: &ApiIndex,
    scope: &ApiScope,
    params: &str,
) -> Vec<Option<usize>> {
    split_top_level_commas(params)
        .into_iter()
        .map(|p| {
            let clean = p.split('=').next().unwrap_or(p).trim();
            let ty_part = strip_trailing_ident(clean);
            primary_type_in_fragment(index, scope, if ty_part.is_empty() { clean } else { ty_part }, None)
        })
        .collect()
}

fn extract_rust_callable(
    index: &ApiIndex,
    scope: &ApiScope,
    sig: &str,
    owner: Option<(usize, &str)>,
) -> SignatureInfo {
    let Some((_, params, after)) = split_param_list(sig) else {
        return SignatureInfo::default();
    };
    let ret_ty = after
        .split_once("->")
        .and_then(|(_, r)| primary_type_in_fragment(index, scope, r, owner));
    let param_types = extract_colon_param_types(index, scope, params, true);
    let callback_params = extract_rust_fn_trait_params(index, scope, params);
    SignatureInfo {
        ret_ty,
        param_types,
        callback_params,
    }
}

fn extract_rust_fn_trait_params(
    index: &ApiIndex,
    scope: &ApiScope,
    params: &str,
) -> Vec<Option<usize>> {
    for kw in ["FnOnce(", "FnMut(", "Fn("] {
        if let Some(pos) = params.find(kw) {
            let after = &params[pos + kw.len() - 1..];
            if let Some((_, inner, _)) = split_param_list(after) {
                return split_top_level_commas(inner)
                    .into_iter()
                    .map(|arg| primary_type_in_fragment(index, scope, arg, None))
                    .collect();
            }
        }
    }
    Vec::new()
}

fn extract_swift_callable(
    index: &ApiIndex,
    scope: &ApiScope,
    sig: &str,
    owner: Option<(usize, &str)>,
) -> SignatureInfo {
    let Some((_, params, after)) = split_param_list(sig) else {
        return SignatureInfo::default();
    };
    let ret_ty = after
        .split_once("->")
        .and_then(|(_, r)| primary_type_in_fragment(index, scope, r, owner));
    let param_types = extract_colon_param_types(index, scope, params, false);
    let callback_params = extract_arrow_callback_params(index, scope, params, "->");
    SignatureInfo {
        ret_ty,
        param_types,
        callback_params,
    }
}

fn extract_kotlin_callable(
    index: &ApiIndex,
    scope: &ApiScope,
    sig: &str,
    owner: Option<(usize, &str)>,
) -> SignatureInfo {
    let Some((_, params, after)) = split_param_list(sig) else {
        return SignatureInfo::default();
    };
    let ret_ty = after
        .split_once(':')
        .and_then(|(_, r)| primary_type_in_fragment(index, scope, r, owner));
    let param_types = extract_colon_param_types(index, scope, params, false);
    let callback_params = extract_arrow_callback_params(index, scope, params, "->");
    SignatureInfo {
        ret_ty,
        param_types,
        callback_params,
    }
}

fn extract_ts_callable(
    index: &ApiIndex,
    scope: &ApiScope,
    sig: &str,
    owner: Option<(usize, &str)>,
) -> SignatureInfo {
    let Some((_, params, after)) = split_param_list(sig) else {
        return SignatureInfo::default();
    };
    let ret_ty = after
        .split_once(':')
        .and_then(|(_, r)| primary_type_in_fragment(index, scope, r, owner));
    let param_types = extract_colon_param_types(index, scope, params, false);
    let callback_params = extract_arrow_callback_params(index, scope, params, "=>");
    SignatureInfo {
        ret_ty,
        param_types,
        callback_params,
    }
}

fn extract_dart_callable(
    index: &ApiIndex,
    scope: &ApiScope,
    sig: &str,
    owner: Option<(usize, &str)>,
) -> SignatureInfo {
    let Some((before, params, _)) = split_param_list(sig) else {
        return SignatureInfo::default();
    };
    let ret_src = strip_trailing_ident(before);
    let ret_ty = primary_type_in_fragment(index, scope, ret_src, owner);
    let param_types = extract_prefix_param_types(index, scope, params);
    let callback_params = params
        .find("Function(")
        .and_then(|pos| split_param_list(&params[pos + "Function".len()..]))
        .map(|(_, inner, _)| extract_prefix_param_types(index, scope, inner))
        .unwrap_or_default();
    SignatureInfo {
        ret_ty,
        param_types,
        callback_params,
    }
}

fn extract_cpp_callable(
    index: &ApiIndex,
    scope: &ApiScope,
    sig: &str,
    owner: Option<(usize, &str)>,
) -> SignatureInfo {
    let Some((before, params, after)) = split_param_list(sig) else {
        return SignatureInfo::default();
    };
    let ret_ty = after
        .split_once("->")
        .and_then(|(_, r)| primary_type_in_fragment(index, scope, r, owner))
        .or_else(|| {
            let ret_src = strip_trailing_ident(before);
            primary_type_in_fragment(index, scope, ret_src, owner)
        });
    let param_types = extract_prefix_param_types(index, scope, params);
    let callback_params = params
        .find("function<")
        .and_then(|pos| split_param_list(&params[pos..]))
        .map(|(_, inner, _)| extract_prefix_param_types(index, scope, inner))
        .unwrap_or_default();
    SignatureInfo {
        ret_ty,
        param_types,
        callback_params,
    }
}

/// Finds a function-typed parameter like `onDone: (Int, CapturedPhoto) -> Unit` or
/// `onDone: (photo: CapturedPhoto) => void` and extracts its callback parameter types.
fn extract_arrow_callback_params(
    index: &ApiIndex,
    scope: &ApiScope,
    params: &str,
    arrow: &str,
) -> Vec<Option<usize>> {
    for p in split_top_level_commas(params) {
        let ty_part = p.split_once(':').map_or(p, |(_, t)| t);
        if ty_part.contains(arrow)
            && let Some((_, inner, _)) = split_param_list(ty_part)
        {
            return extract_colon_param_types(index, scope, inner, false);
        }
    }
    Vec::new()
}

/// Extracts the primary API type from a Tree-sitter CST type node.
pub(super) fn primary_type_in_node(
    index: &ApiIndex,
    scope: &ApiScope,
    src: &str,
    node: Node<'_>,
) -> Option<usize> {
    primary_type_in_fragment(index, scope, &src[node.byte_range()], None)
}
