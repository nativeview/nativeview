//! Rust Tree-sitter CST walker driving [`super::SemanticContext`].

use tree_sitter::Node;

use crate::api::code_refs::CodeRefTarget;
use crate::api::code_refs::ts_engine::SemanticContext;
use crate::api::code_refs::ts_engine::signatures::primary_type_in_node;
use crate::api::ApiItemKind;

pub(super) fn walk<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) {
    eval(ctx, node, None, &[]);
}

/// Evaluates a Rust CST node in `ctx`, returning its inferred indexed API type (if any).
/// `expected_ty` propagates expected types into arguments; `callback_params` propagates callback
/// closure parameter types into direct closure arguments (including through `Box::new`/`Arc::new`/`Some`).
fn eval<'a, 's>(
    ctx: &mut SemanticContext<'a, 's>,
    node: Node<'_>,
    expected_ty: Option<usize>,
    callback_params: &[Option<usize>],
) -> Option<usize> {
    match node.kind() {
        // Blocks & scopes
        "block" => {
            ctx.bindings.open();
            let mut last_ty = None;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                last_ty = eval(ctx, child, None, &[]);
            }
            ctx.bindings.close();
            last_ty
        }

        // `use` declarations
        "use_declaration" => {
            if let Some(arg) = node.child_by_field_name("argument") {
                walk_use(ctx, arg, None);
            }
            None
        }

        // `let` bindings
        "let_declaration" => {
            let ann_ty = node.child_by_field_name("type").and_then(|t| {
                walk_type(ctx, t);
                primary_type_in_node(ctx.index, ctx.scope, ctx.src, t)
            });
            let init_ty = node.child_by_field_name("value").and_then(|v| eval(ctx, v, ann_ty, &[]));
            if let Some(pat) = node.child_by_field_name("pattern") {
                bind_pattern(ctx, pat, ann_ty.or(init_ty), false);
            }
            if let Some(alt) = node.child_by_field_name("alternative") {
                eval(ctx, alt, None, &[]);
            }
            None
        }

        // `if let` / `while let`
        "let_condition" => {
            let init_ty = node.child_by_field_name("value").and_then(|v| eval(ctx, v, None, &[]));
            if let Some(pat) = node.child_by_field_name("pattern") {
                bind_pattern(ctx, pat, init_ty, true);
            }
            None
        }

        // `for pat in iter { body }`
        "for_expression" => {
            let iter_ty = node.child_by_field_name("value").and_then(|v| eval(ctx, v, None, &[]));
            if let Some(pat) = node.child_by_field_name("pattern") {
                bind_pattern(ctx, pat, iter_ty, true);
            }
            if let Some(body) = node.child_by_field_name("body") {
                eval(ctx, body, None, &[]);
            }
            None
        }

        // `match scrutinee { pat => body, ... }`
        "match_expression" => {
            let scrutinee_ty = node
                .child_by_field_name("value")
                .and_then(|v| eval(ctx, v, None, &[]));
            if let Some(body) = node.child_by_field_name("body") {
                let mut cursor = body.walk();
                for arm in body.named_children(&mut cursor) {
                    if arm.kind() == "match_arm" {
                        eval_match_arm(ctx, arm, scrutinee_ty);
                    }
                }
            }
            None
        }

        "function_item" | "function_signature_item" => {
            let def_name = node.child_by_field_name("name");
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if Some(child) == def_name {
                    continue;
                }
                if child.kind() == "parameters" {
                    let mut pc = child.walk();
                    for p in child.named_children(&mut pc) {
                        if p.kind() != "self_parameter" {
                            eval(ctx, p, None, &[]);
                        }
                    }
                } else {
                    eval(ctx, child, None, &[]);
                }
            }
            ctx.bindings.end_statement();
            None
        }

        // Type/item definitions: skip defined item name, walk type bounds/fields/body.
        "struct_item" | "enum_item" | "trait_item" | "type_item" | "const_item" | "static_item"
        | "mod_item" | "union_item" => {
            let def_name = node.child_by_field_name("name");
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if Some(child) != def_name {
                    eval(ctx, child, None, &[]);
                }
            }
            None
        }

        // `fn f(x: T)` parameter
        "parameter" => {
            let ty = node.child_by_field_name("type").and_then(|t| {
                walk_type(ctx, t);
                primary_type_in_node(ctx.index, ctx.scope, ctx.src, t)
            });
            if let Some(pat) = node.child_by_field_name("pattern") {
                bind_pattern(ctx, pat, ty, true);
            }
            None
        }

        // Closures: `|a, b: T| body`
        "closure_expression" => {
            let body = node.child_by_field_name("body");
            let is_block = body.is_some_and(|b| b.kind() == "block");
            if !is_block {
                ctx.bindings.open();
            }
            if let Some(params) = node.child_by_field_name("parameters") {
                let mut idx = 0usize;
                let mut cursor = params.walk();
                for p in params.named_children(&mut cursor) {
                    let expected = callback_params.get(idx).copied().flatten();
                    match p.kind() {
                        "parameter" => {
                            let ann = p.child_by_field_name("type").and_then(|t| {
                                walk_type(ctx, t);
                                primary_type_in_node(ctx.index, ctx.scope, ctx.src, t)
                            });
                            if let Some(pat) = p.child_by_field_name("pattern") {
                                bind_pattern(ctx, pat, ann.or(expected), is_block);
                            }
                        }
                        _ => {
                            bind_pattern(ctx, p, expected, is_block);
                        }
                    }
                    idx += 1;
                }
            }
            if let Some(ret) = node.child_by_field_name("return_type") {
                walk_type(ctx, ret);
            }
            if let Some(b) = body {
                eval(ctx, b, None, &[]);
            }
            if !is_block {
                ctx.bindings.close();
            }
            None
        }

        // Calls: `f(args)`, `a.m(args)`, `T::new(args)`, `Box::new(|x| ...)`
        "call_expression" => eval_call(ctx, node, callback_params),

        // Macros: `view! { ... }`, `crate::my_macro!(...)`
        "macro_invocation" => {
            if let Some(mac) = node.child_by_field_name("macro") {
                let segs = collect_rust_path(mac);
                if !segs.is_empty() {
                    ctx.resolve_qualified_path(&segs, false, true);
                }
            }
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() == "token_tree" {
                    walk_token_tree(ctx, child);
                }
            }
            None
        }

        "field_expression" => {
            let recv_ty = node.child_by_field_name("value").and_then(|v| eval(ctx, v, None, &[]));
            node.child_by_field_name("field")
                .filter(|f| f.kind() == "field_identifier")
                .and_then(|f| ctx.resolve_member_access(recv_ty, f, false).ty)
        }

        "struct_expression" => {
            let owner = node.child_by_field_name("name").and_then(|n| eval_path_or_type(ctx, n));
            if let Some(body) = node.child_by_field_name("body") {
                let mut cursor = body.walk();
                for child in body.named_children(&mut cursor) {
                    match child.kind() {
                        "field_initializer" => {
                            let fty = child.child_by_field_name("field").and_then(|f| owner.and_then(|o| ctx.resolve_record_field(o, f)));
                            if let Some(val) = child.child_by_field_name("value") {
                                eval(ctx, val, fty, &[]);
                            }
                        }
                        "shorthand_field_initializer" => {
                            if let Some(o) = owner {
                                ctx.resolve_record_field(o, child);
                            }
                        }
                        _ => {
                            eval(ctx, child, None, &[]);
                        }
                    }
                }
            }
            owner
        }

        "scoped_identifier" | "scoped_type_identifier" => {
            let segs = collect_rust_path(node);
            ctx.resolve_qualified_path(&segs, false, false).ty
        }

        "generic_function" => {
            if let Some(ta) = node.child_by_field_name("type_arguments") {
                walk_type(ctx, ta);
            }
            node.child_by_field_name("function").and_then(|f| eval(ctx, f, expected_ty, callback_params))
        }
        "generic_type" => {
            let ty = node.child_by_field_name("type").and_then(|t| eval_path_or_type(ctx, t));
            if let Some(ta) = node.child_by_field_name("type_arguments") {
                walk_type(ctx, ta);
            }
            ty
        }

        "type_identifier" | "primitive_type" => ctx.resolve_type_ident(node),
        "identifier" => ctx.resolve_value_ident(node),
        "try_expression" | "await_expression" | "parenthesized_expression" | "reference_expression"
        | "unary_expression" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if let Some(ty) = eval(ctx, child, expected_ty, callback_params) {
                    return Some(ty);
                }
            }
            None
        }
        "index_expression" => {
            let mut cursor = node.walk();
            let mut children = node.named_children(&mut cursor);
            let recv_ty = children.next().and_then(|v| eval(ctx, v, None, &[]));
            for rest in children {
                eval(ctx, rest, None, &[]);
            }
            recv_ty
        }

        // Type-ascription / cast: `x as Type`
        "type_cast_expression" => {
            if let Some(v) = node.child_by_field_name("value") {
                eval(ctx, v, None, &[]);
            }
            node.child_by_field_name("type").and_then(|t| {
                walk_type(ctx, t);
                primary_type_in_node(ctx.index, ctx.scope, ctx.src, t)
            })
        }

        // Everything else: walk children in source order.
        _ => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                eval(ctx, child, None, &[]);
            }
            None
        }
    }
}

fn eval_call<'a, 's>(
    ctx: &mut SemanticContext<'a, 's>,
    node: Node<'_>,
    outer_callback_params: &[Option<usize>],
) -> Option<usize> {
    let func = node.child_by_field_name("function")?;
    let args = node.child_by_field_name("arguments");

    // Transparent closure wrappers (`Box::new`, `Arc::new`, `Rc::new`, `Some`) forward outer
    // callback parameter types directly to their inner closure argument.
    let func_text = ctx.text(func).trim();
    let is_wrapper = matches!(func_text, "Box::new" | "Arc::new" | "Rc::new" | "Some");
    if is_wrapper {
        if let Some(args_node) = args {
            let mut cursor = args_node.walk();
            for arg in args_node.named_children(&mut cursor) {
                eval(ctx, arg, None, outer_callback_params);
            }
        }
        return None;
    }

    let res = match func.kind() {
        "field_expression" => {
            let recv_ty = func
                .child_by_field_name("value")
                .and_then(|v| eval(ctx, v, None, &[]));
            match func.child_by_field_name("field") {
                Some(f) if f.kind() == "field_identifier" => {
                    ctx.resolve_member_access(recv_ty, f, true)
                }
                _ => Default::default(),
            }
        }
        "generic_function" => {
            if let Some(ta) = func.child_by_field_name("type_arguments") {
                walk_type(ctx, ta);
            }
            match func.child_by_field_name("function") {
                Some(inner) if inner.kind() == "field_expression" => {
                    let recv_ty = inner
                        .child_by_field_name("value")
                        .and_then(|v| eval(ctx, v, None, &[]));
                    match inner.child_by_field_name("field") {
                        Some(f) => ctx.resolve_member_access(recv_ty, f, true),
                        None => Default::default(),
                    }
                }
                Some(inner) => {
                    let segs = collect_rust_path(inner);
                    ctx.resolve_qualified_path(&segs, true, false)
                }
                None => Default::default(),
            }
        }
        "scoped_identifier" | "identifier" => {
            let segs = collect_rust_path(func);
            ctx.resolve_qualified_path(&segs, true, false)
        }
        _ => {
            eval(ctx, func, None, &[]);
            Default::default()
        }
    };

    if let Some(args_node) = args {
        let mut idx = 0usize;
        let mut cursor = args_node.walk();
        for arg in args_node.named_children(&mut cursor) {
            let expected = res.sig.param_types.get(idx).copied().flatten();
            eval(ctx, arg, expected, &res.sig.callback_params);
            idx += 1;
        }
    }
    res.ty
}

fn eval_match_arm<'a, 's>(
    ctx: &mut SemanticContext<'a, 's>,
    arm: Node<'_>,
    scrutinee_ty: Option<usize>,
) {
    let body = arm.child_by_field_name("value");
    let is_block = body.is_some_and(|b| b.kind() == "block");
    if !is_block {
        ctx.bindings.open();
    }
    if let Some(pat) = arm.child_by_field_name("pattern") {
        bind_pattern(ctx, pat, scrutinee_ty, is_block);
    }
    if let Some(b) = body {
        eval(ctx, b, None, &[]);
    }
    if !is_block {
        ctx.bindings.close();
    }
}

fn walk_type<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) {
    match node.kind() {
        "type_identifier" | "primitive_type" => {
            ctx.resolve_type_ident(node);
        }
        "scoped_type_identifier" | "scoped_identifier" => {
            let segs = collect_rust_path(node);
            ctx.resolve_qualified_path(&segs, false, false);
        }
        _ => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                walk_type(ctx, child);
            }
        }
    }
}

fn eval_path_or_type<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) -> Option<usize> {
    match node.kind() {
        "type_identifier" | "identifier" => ctx.resolve_type_ident(node),
        "scoped_type_identifier" | "scoped_identifier" => {
            let segs = collect_rust_path(node);
            ctx.resolve_qualified_path(&segs, false, false).ty
        }
        "generic_type" => {
            let ty = node
                .child_by_field_name("type")
                .and_then(|t| eval_path_or_type(ctx, t));
            if let Some(ta) = node.child_by_field_name("type_arguments") {
                walk_type(ctx, ta);
            }
            ty
        }
        _ => None,
    }
}

fn bind_pattern<'a, 's>(
    ctx: &mut SemanticContext<'a, 's>,
    pat: Node<'_>,
    ty: Option<usize>,
    as_param: bool,
) {
    match pat.kind() {
        "identifier" => {
            let name = ctx.text(pat);
            if name != "_" && !name.as_bytes()[0].is_ascii_uppercase() {
                if as_param {
                    ctx.bindings.bind_param(name, ty);
                } else {
                    ctx.bindings.bind(name, ty);
                }
            } else if name.as_bytes()[0].is_ascii_uppercase() {
                ctx.resolve_type_ident(pat);
            }
        }
        "mut_pattern" | "ref_pattern" | "match_pattern" => {
            let mut cursor = pat.walk();
            for child in pat.named_children(&mut cursor) {
                if child.kind() == "if" {
                    continue;
                }
                bind_pattern(ctx, child, ty, as_param);
            }
        }
        // `Ok(photo)`, `Some(dev)`, `Enum::Variant(inner)`
        "tuple_struct_pattern" => {
            let mut inner_ty = None;
            if let Some(t) = pat.child_by_field_name("type") {
                let t_text = ctx.text(t);
                if matches!(t_text, "Ok" | "Some") {
                    inner_ty = ty;
                } else {
                    eval_path_or_type(ctx, t);
                }
            }
            let mut cursor = pat.walk();
            for child in pat.named_children(&mut cursor) {
                if pat.child_by_field_name("type") != Some(child) {
                    bind_pattern(ctx, child, inner_ty, as_param);
                }
            }
        }
        "scoped_identifier" => {
            let segs = collect_rust_path(pat);
            ctx.resolve_qualified_path(&segs, false, false);
        }
        "struct_pattern" => {
            let owner = pat.child_by_field_name("type").and_then(|t| eval_path_or_type(ctx, t));
            let mut cursor = pat.walk();
            for child in pat.named_children(&mut cursor) {
                if child.kind() == "field_pattern" {
                    let fty = child.child_by_field_name("name").and_then(|f| owner.and_then(|o| ctx.resolve_record_field(o, f)));
                    if let Some(p) = child.child_by_field_name("pattern") {
                        bind_pattern(ctx, p, fty, as_param);
                    }
                }
            }
        }
        _ => {
            let mut cursor = pat.walk();
            for child in pat.named_children(&mut cursor) {
                if child.kind() == "match_pattern" || child.kind() == "identifier" {
                    bind_pattern(ctx, child, ty, as_param);
                } else {
                    eval(ctx, child, None, &[]);
                }
            }
        }
    }
}

fn walk_use<'a, 's>(
    ctx: &mut SemanticContext<'a, 's>,
    node: Node<'_>,
    current_crate: Option<Option<usize>>,
) {
    match node.kind() {
        "scoped_identifier" => {
            let segs = collect_rust_path(node);
            if segs.is_empty() {
                return;
            }
            let (cidx, rest) = resolve_use_head(ctx, &segs, current_crate);
            if let Some(c) = cidx {
                for &seg in rest {
                    ctx.resolve_import_ident(c, seg);
                }
            }
        }
        "scoped_use_list" => {
            let mut next_crate = current_crate;
            if let Some(path) = node.child_by_field_name("path") {
                let segs = collect_rust_path(path);
                let (cidx, rest) = resolve_use_head(ctx, &segs, current_crate);
                if let Some(c) = cidx {
                    for &seg in rest {
                        ctx.resolve_import_ident(c, seg);
                    }
                }
                next_crate = Some(cidx);
            }
            if let Some(list) = node.child_by_field_name("list") {
                walk_use(ctx, list, next_crate);
            }
        }
        "use_list" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                walk_use(ctx, child, current_crate);
            }
        }
        "use_as_clause" => {
            if let Some(path) = node.child_by_field_name("path") {
                walk_use(ctx, path, current_crate);
            }
        }
        "identifier" => {
            if let Some(Some(c)) = current_crate {
                ctx.resolve_import_ident(c, node);
            }
        }
        _ => {}
    }
}

fn resolve_use_head<'a, 's, 't>(
    ctx: &mut SemanticContext<'a, 's>,
    segs: &'t [Node<'t>],
    current_crate: Option<Option<usize>>,
) -> (Option<usize>, &'t [Node<'t>]) {
    if let Some(c) = current_crate {
        return (c, segs);
    }
    let Some(&first) = segs.first() else {
        return (None, &[]);
    };
    let name = ctx.text(first);
    if let Some((cidx, c)) = ctx.index.crate_by_name(name) {
        ctx.push(first, CodeRefTarget::Crate(c));
        (Some(cidx), &segs[1..])
    } else if matches!(name, "crate" | "self" | "super") {
        (ctx.preferred_crate(), &segs[1..])
    } else {
        (None, &[])
    }
}

fn collect_rust_path<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let mut segs = Vec::new();
    collect_rust_path_into(node, &mut segs);
    segs
}

fn collect_rust_path_into<'t>(node: Node<'t>, out: &mut Vec<Node<'t>>) {
    match node.kind() {
        "scoped_identifier" | "scoped_type_identifier" => {
            if let Some(path) = node.child_by_field_name("path") {
                collect_rust_path_into(path, out);
            }
            if let Some(name) = node.child_by_field_name("name") {
                out.push(name);
            }
        }
        "identifier" | "type_identifier" | "crate" | "self" | "super" | "metavariable" => {
            out.push(node);
        }
        _ => {}
    }
}

fn walk_token_tree<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) {
    let mut cursor = node.walk();
    let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
    let mut i = 0;
    let mut last_ty: Option<usize> = None;
    while i < children.len() {
        let child = children[i];
        match child.kind() {
            "token_tree" => {
                walk_token_tree(ctx, child);
                last_ty = None;
            }
            "identifier" => {
                let prev_is_dot = i > 0 && children[i - 1].kind() == ".";
                if prev_is_dot {
                    let next_is_call = children.get(i + 1).is_some_and(|n| {
                        n.kind() == "token_tree" && ctx.text(*n).starts_with('(')
                    });
                    last_ty = ctx.resolve_member_access(last_ty, child, next_is_call).ty;
                } else {
                    let name = ctx.text(child);
                    if let Some(ty) = ctx.bindings.get(name) {
                        last_ty = Some(ty);
                    } else if name.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
                        && let Some(link) = ctx.index.resolve_type_reference(name, ctx.scope)
                        && link.item.kind != ApiItemKind::Constant
                    {
                        last_ty = ctx.link(child, Some(link));
                    } else {
                        last_ty = None;
                    }
                }
            }
            "." => {}
            _ => last_ty = None,
        }
        i += 1;
    }
}
