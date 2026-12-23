//! Kotlin Tree-sitter CST walker driving [`super::SemanticContext`].

use tree_sitter::Node;

use crate::api::code_refs::ts_engine::{CallResolution, SemanticContext};
use crate::api::code_refs::ts_engine::signatures::primary_type_in_node;

pub(super) fn walk<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) {
    eval(ctx, node, None, &[]);
}

fn eval<'a, 's>(
    ctx: &mut SemanticContext<'a, 's>,
    node: Node<'_>,
    expected_ty: Option<usize>,
    callback_params: &[Option<usize>],
) -> Option<usize> {
    match node.kind() {
        // Scoped blocks
        "block" | "function_body" => {
            ctx.bindings.open();
            let mut last = None;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                last = eval(ctx, child, None, &[]);
            }
            ctx.bindings.close();
            last
        }

        // `import io.github.nativeview.hybrid.ClipboardClient`
        "import" => {
            let mut segs = Vec::new();
            collect_kotlin_import_segs(node, &mut segs);
            if let Some(&last) = segs.last() {
                ctx.resolve_type_ident(last);
            }
            None
        }
        "package_header" => None,

        // `val clipboard = ClipboardClient()` / `var x: MyType = ...`
        "property_declaration" => {
            let mut var_name = None;
            let mut ann_ty = None;
            let mut init_ty = None;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "variable_declaration" => {
                        let mut vc = child.walk();
                        for part in child.named_children(&mut vc) {
                            match part.kind() {
                                "identifier" if var_name.is_none() => {
                                    var_name = Some(ctx.text(part));
                                }
                                "user_type" | "nullable_type" | "function_type" => {
                                    walk_type(ctx, part);
                                    ann_ty = primary_type_in_node(ctx.index, ctx.scope, ctx.src, part);
                                }
                                _ => {}
                            }
                        }
                    }
                    "modifiers" | "binding_pattern_kind" => {}
                    _ => {
                        let ty = eval(ctx, child, ann_ty, &[]);
                        if init_ty.is_none() {
                            init_ty = ty;
                        }
                    }
                }
            }
            if let Some(name) = var_name {
                ctx.bindings.bind(name, ann_ty.or(init_ty));
            }
            None
        }

        // `for (device in devices) { ... }`
        "for_statement" => {
            ctx.bindings.open();
            let mut var_name = None;
            let mut iter_ty = None;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "variable_declaration" => {
                        if let Some(id) = child.named_child(0) {
                            var_name = Some(ctx.text(id));
                        }
                    }
                    "control_structure_body" => {
                        if let Some(name) = var_name.take() {
                            ctx.bindings.bind(name, iter_ty);
                        }
                        eval(ctx, child, None, &[]);
                    }
                    _ => {
                        let ty = eval(ctx, child, None, &[]);
                        if iter_ty.is_none() {
                            iter_ty = ty;
                        }
                    }
                }
            }
            ctx.bindings.close();
            None
        }

        // Functions & classes: skip defined name, link types, bind parameters.
        "function_declaration" => {
            ctx.bindings.open();
            let mut saw_name = false;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "identifier" if !saw_name => {
                        saw_name = true;
                    }
                    "function_value_parameters" => {
                        let mut pc = child.walk();
                        for p in child.named_children(&mut pc) {
                            eval_param(ctx, p);
                        }
                    }
                    "user_type" | "nullable_type" => {
                        walk_type(ctx, child);
                    }
                    _ => {
                        eval(ctx, child, None, &[]);
                    }
                }
            }
            ctx.bindings.close();
            None
        }
        "class_declaration" | "object_declaration" | "type_alias" => {
            let mut saw_name = false;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() == "identifier" && !saw_name {
                    saw_name = true;
                    continue;
                }
                eval(ctx, child, None, &[]);
            }
            None
        }
        "parameter" => {
            eval_param(ctx, node);
            None
        }

        // Calls: `ClipboardClient()`, `RichClipboardPayload(plainText = "...")`, `clipboard.writeText(...)`
        "call_expression" => eval_call(ctx, node),

        // Member access: `clipboard.readText`, `ClipboardFormat.Html`, `rich?.html`
        "navigation_expression" => eval_navigation(ctx, node, false).ty,

        // Lambdas: `{ photo -> ... }` / `{ it.foo }`
        "lambda_literal" => {
            ctx.bindings.open();
            let mut has_explicit_params = false;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "lambda_parameters" => {
                        has_explicit_params = true;
                        let mut idx = 0usize;
                        let mut pc = child.walk();
                        for p in child.named_children(&mut pc) {
                            let expected = callback_params.get(idx).copied().flatten();
                            let name = if p.kind() == "variable_declaration" {
                                p.named_child(0).map(|n| ctx.text(n))
                            } else if p.kind() == "identifier" {
                                Some(ctx.text(p))
                            } else {
                                None
                            };
                            if let Some(n) = name {
                                ctx.bindings.bind(n, expected);
                            }
                            idx += 1;
                        }
                    }
                    _ => {
                        if !has_explicit_params
                            && let Some(Some(first_ty)) = callback_params.first()
                        {
                            ctx.bindings.bind("it", Some(*first_ty));
                            has_explicit_params = true;
                        }
                        eval(ctx, child, None, &[]);
                    }
                }
            }
            ctx.bindings.close();
            None
        }

        // Types
        "user_type" | "nullable_type" | "delegation_specifier" | "constructor_invocation" => {
            walk_type(ctx, node);
            primary_type_in_node(ctx.index, ctx.scope, ctx.src, node)
        }

        // Wrapper expressions
        "parenthesized_expression" | "postfix_expression" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if let Some(ty) = eval(ctx, child, expected_ty, callback_params) {
                    return Some(ty);
                }
            }
            None
        }

        // Bare identifier
        "identifier" => ctx.resolve_value_ident(node),

        _ => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                eval(ctx, child, None, &[]);
            }
            None
        }
    }
}

fn eval_call<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) -> Option<usize> {
    let mut cursor = node.walk();
    let mut children = node.named_children(&mut cursor);
    let callee = children.next()?;
    let suffix = children.next();

    let res = match callee.kind() {
        "navigation_expression" => eval_navigation(ctx, callee, true),
        "identifier" => ctx.resolve_callee_ident(callee),
        _ => {
            eval(ctx, callee, None, &[]);
            CallResolution::default()
        }
    };

    let is_ctor = res.ty.is_some()
        && callee.kind() == "identifier"
        && ctx
            .text(callee)
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_uppercase);

    let ctor_owner = is_ctor.then_some(res.ty).flatten();
    if let Some(suffix) = suffix {
        let mut arg_idx = 0usize;
        if suffix.kind() == "value_arguments" {
            let mut ac = suffix.walk();
            for arg in suffix.named_children(&mut ac) {
                if arg.kind() == "value_argument" {
                    eval_value_argument(
                        ctx,
                        arg,
                        ctor_owner,
                        res.sig.param_types.get(arg_idx).copied().flatten(),
                        &res.sig.callback_params,
                    );
                    arg_idx += 1;
                }
            }
        } else {
            let mut sc = suffix.walk();
            for child in suffix.named_children(&mut sc) {
                match child.kind() {
                    "value_arguments" => {
                        let mut ac = child.walk();
                        for arg in child.named_children(&mut ac) {
                            if arg.kind() == "value_argument" {
                                eval_value_argument(
                                    ctx,
                                    arg,
                                    ctor_owner,
                                    res.sig.param_types.get(arg_idx).copied().flatten(),
                                    &res.sig.callback_params,
                                );
                                arg_idx += 1;
                            }
                        }
                    }
                    "annotated_lambda" | "lambda_literal" => {
                        eval(ctx, child, None, &res.sig.callback_params);
                    }
                    _ => {
                        eval(ctx, child, None, &[]);
                    }
                }
            }
        }
    }
    res.ty
}

fn eval_value_argument<'a, 's>(
    ctx: &mut SemanticContext<'a, 's>,
    arg: Node<'_>,
    ctor_owner: Option<usize>,
    expected_param_ty: Option<usize>,
    callback_params: &[Option<usize>],
) {
    // Kotlin named argument: `plainText = "Native View"` -> children: `[identifier, expr]`
    let mut cursor = arg.walk();
    let children: Vec<Node<'_>> = arg.named_children(&mut cursor).collect();
    if children.len() == 2 && children[0].kind() == "identifier" {
        let field_ty = ctor_owner
            .and_then(|o| ctx.resolve_record_field(o, children[0]))
            .or(expected_param_ty);
        eval(ctx, children[1], field_ty, callback_params);
    } else {
        for child in children {
            eval(ctx, child, expected_param_ty, callback_params);
        }
    }
}

fn eval_navigation<'a, 's>(
    ctx: &mut SemanticContext<'a, 's>,
    node: Node<'_>,
    is_call: bool,
) -> CallResolution {
    let mut cursor = node.walk();
    let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
    if children.len() < 2 {
        return CallResolution::default();
    }
    let recv_ty = eval(ctx, children[0], None, &[]);
    let last = children[children.len() - 1];
    let member_node = if last.kind() == "identifier" {
        last
    } else {
        last.named_child(0).unwrap_or(last)
    };
    ctx.resolve_member_access(recv_ty, member_node, is_call)
}

fn eval_param<'a, 's>(ctx: &mut SemanticContext<'a, 's>, param: Node<'_>) {
    let mut name = None;
    let mut ty = None;
    let mut cursor = param.walk();
    for child in param.named_children(&mut cursor) {
        match child.kind() {
            "identifier" if name.is_none() => name = Some(ctx.text(child)),
            "user_type" | "nullable_type" | "function_type" => {
                walk_type(ctx, child);
                ty = primary_type_in_node(ctx.index, ctx.scope, ctx.src, child);
            }
            _ => {}
        }
    }
    if let Some(n) = name {
        ctx.bindings.bind(n, ty);
    }
}

fn walk_type<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) {
    match node.kind() {
        "identifier" => {
            ctx.resolve_type_ident(node);
        }
        _ => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                walk_type(ctx, child);
            }
        }
    }
}

fn collect_kotlin_import_segs<'t>(node: Node<'t>, out: &mut Vec<Node<'t>>) {
    if node.kind() == "identifier" {
        out.push(node);
        return;
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_kotlin_import_segs(child, out);
    }
}
