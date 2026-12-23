//! Swift Tree-sitter CST walker driving [`super::SemanticContext`].

use tree_sitter::Node;

use crate::api::code_refs::ts_engine::SemanticContext;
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
        "function_body" | "statements" | "control_transfer_statement" | "do_statement" => {
            let scoped = node.kind() == "function_body";
            if scoped {
                ctx.bindings.open();
            }
            let mut last = None;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                last = eval(ctx, child, None, &[]);
            }
            if scoped {
                ctx.bindings.close();
            }
            last
        }

        // `let clipboard = ClipboardClient()` / `var x: MyType = ...`
        "property_declaration" => {
            let mut pat_name = None;
            let mut ann_ty = None;
            let mut init_ty = None;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "pattern" => {
                        pat_name = extract_swift_pattern_name(ctx, child);
                    }
                    "type_annotation" => {
                        walk_type(ctx, child);
                        ann_ty = primary_type_in_node(ctx.index, ctx.scope, ctx.src, child);
                    }
                    _ if child.kind() != "value_binding_pattern"
                        && child.kind() != "modifiers"
                        && child.kind() != "visibility_modifier" =>
                    {
                        let ty = eval(ctx, child, ann_ty, &[]);
                        if init_ty.is_none() {
                            init_ty = ty;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(name) = pat_name {
                ctx.bindings.bind(name, ann_ty.or(init_ty));
            }
            None
        }

        // `if let photo = ... { ... }` / `guard let photo = ... else { ... }`
        "if_statement" | "guard_statement" => {
            let is_if = node.kind() == "if_statement";
            if is_if {
                ctx.bindings.open();
            }
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                eval(ctx, child, None, &[]);
            }
            if is_if {
                ctx.bindings.close();
            }
            None
        }
        "value_binding_pattern" => {
            // Handled by parent `property_declaration` / `optional_binding_condition`.
            None
        }
        "optional_binding_condition" => {
            let mut pat_name = None;
            let mut init_ty = None;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "pattern" => pat_name = extract_swift_pattern_name(ctx, child),
                    "type_annotation" => {
                        walk_type(ctx, child);
                        init_ty = primary_type_in_node(ctx.index, ctx.scope, ctx.src, child);
                    }
                    _ => {
                        let ty = eval(ctx, child, init_ty, &[]);
                        if init_ty.is_none() {
                            init_ty = ty;
                        }
                    }
                }
            }
            if let Some(name) = pat_name {
                ctx.bindings.bind(name, init_ty);
            }
            None
        }

        // `for device in devices { ... }`
        "for_statement" => {
            ctx.bindings.open();
            let mut pat_name = None;
            let mut iter_ty = None;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "pattern" => pat_name = extract_swift_pattern_name(ctx, child),
                    "statements" => {
                        if let Some(name) = pat_name.take() {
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

        // Declarations: skip defined name, link types, bind parameters.
        "function_declaration" | "init_declaration" => {
            ctx.bindings.open();
            let def_name = node.child_by_field_name("name");
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if Some(child) == def_name {
                    continue;
                }
                match child.kind() {
                    "parameter" => eval_param(ctx, child),
                    _ => {
                        eval(ctx, child, None, &[]);
                    }
                }
            }
            ctx.bindings.close();
            None
        }
        "class_declaration" | "protocol_declaration" | "typealias_declaration" => {
            let def_name = node.child_by_field_name("name");
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if Some(child) != def_name {
                    eval(ctx, child, None, &[]);
                }
            }
            None
        }
        "parameter" => {
            eval_param(ctx, node);
            None
        }

        // Imports: skip module name.
        "import_declaration" => None,

        // Calls: `ClipboardClient()`, `RichClipboardPayload(plainText: "...")`, `clipboard.writeText("...")`
        "call_expression" => eval_call(ctx, node),

        // Member access: `clipboard.readText`, `ClipboardFormat.html`, `.html`
        "navigation_expression" => eval_navigation(ctx, node, expected_ty, false).ty,

        // Leading-dot enum shorthand: `.html`
        "prefix_expression" => {
            let text = ctx.text(node);
            if text.starts_with('.') {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    if matches!(child.kind(), "simple_identifier" | "navigation_suffix") {
                        let ident = if child.kind() == "navigation_suffix" {
                            child.named_child(0).unwrap_or(child)
                        } else {
                            child
                        };
                        return ctx.resolve_shorthand_variant(expected_ty, ident);
                    }
                }
            }
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                eval(ctx, child, expected_ty, callback_params);
            }
            None
        }

        // Trailing / argument closure: `{ photo in ... }`
        "lambda_literal" => {
            ctx.bindings.open();
            let mut param_idx = 0usize;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "lambda_function_type" | "lambda_function_type_parameters" => {
                        let mut pc = child.walk();
                        for p in child.named_children(&mut pc) {
                            if let Some(name) = extract_swift_pattern_name(ctx, p) {
                                let expected = callback_params.get(param_idx).copied().flatten();
                                ctx.bindings.bind(name, expected);
                                param_idx += 1;
                            }
                        }
                    }
                    "simple_identifier" => {
                        let name = ctx.text(child);
                        let expected = callback_params.get(param_idx).copied().flatten();
                        ctx.bindings.bind(name, expected);
                        param_idx += 1;
                    }
                    _ => {
                        eval(ctx, child, None, &[]);
                    }
                }
            }
            ctx.bindings.close();
            None
        }

        // Wrapper expressions (`try expr`, `await expr`, `(expr)`, `expr!`)
        "try_expression"
        | "await_expression"
        | "parenthesized_expression"
        | "bang"
        | "postfix_expression" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if let Some(ty) = eval(ctx, child, expected_ty, callback_params) {
                    return Some(ty);
                }
            }
            None
        }

        // Types
        "user_type" | "type_identifier" | "optional_type" | "array_type" | "dictionary_type"
        | "inheritance_specifier" | "type_annotation" => {
            walk_type(ctx, node);
            primary_type_in_node(ctx.index, ctx.scope, ctx.src, node)
        }

        // Bare identifier
        "simple_identifier" => ctx.resolve_value_ident(node),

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
        "navigation_expression" => eval_navigation(ctx, callee, None, true),
        "simple_identifier" => ctx.resolve_callee_ident(callee),
        _ => {
            eval(ctx, callee, None, &[]);
            Default::default()
        }
    };

    let is_ctor = res.ty.is_some()
        && matches!(callee.kind(), "simple_identifier")
        && ctx
            .text(callee)
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_uppercase);

    if let Some(suffix) = suffix {
        let mut arg_idx = 0usize;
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
                                is_ctor.then_some(res.ty).flatten(),
                                res.sig.param_types.get(arg_idx).copied().flatten(),
                                &res.sig.callback_params,
                            );
                            arg_idx += 1;
                        }
                    }
                }
                "lambda_literal" => {
                    eval(ctx, child, None, &res.sig.callback_params);
                }
                _ => {
                    eval(ctx, child, None, &[]);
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
    let mut field_ty = expected_param_ty;
    let mut cursor = arg.walk();
    for child in arg.named_children(&mut cursor) {
        if child.kind() == "value_argument_label" {
            if let Some(owner) = ctor_owner
                && let Some(label_ident) = child.named_child(0)
            {
                field_ty = ctx.resolve_record_field(owner, label_ident).or(field_ty);
            }
        } else {
            eval(ctx, child, field_ty, callback_params);
        }
    }
}

fn eval_navigation<'a, 's>(
    ctx: &mut SemanticContext<'a, 's>,
    node: Node<'_>,
    expected_ty: Option<usize>,
    is_call: bool,
) -> crate::api::code_refs::ts_engine::CallResolution {
    let target = node.child_by_field_name("target");
    let suffix = node.child_by_field_name("suffix");
    let member_ident = suffix.and_then(|s| s.child_by_field_name("suffix").or_else(|| s.named_child(0)));

    match (target, member_ident) {
        (None, Some(ident)) => {
            // Leading-dot shorthand `.html` parsed as navigation_expression with no target.
            let ty = ctx.resolve_shorthand_variant(expected_ty, ident);
            crate::api::code_refs::ts_engine::CallResolution {
                ty,
                sig: Default::default(),
            }
        }
        (Some(t), Some(ident)) => {
            let recv_ty = eval(ctx, t, None, &[]);
            ctx.resolve_member_access(recv_ty, ident, is_call)
        }
        _ => Default::default(),
    }
}

fn eval_param<'a, 's>(ctx: &mut SemanticContext<'a, 's>, param: Node<'_>) {
    let mut name = None;
    let mut ty = None;
    let mut cursor = param.walk();
    for child in param.named_children(&mut cursor) {
        match child.kind() {
            "simple_identifier" => {
                // In Swift `for label name: Type`, the last identifier before the type is the local name.
                name = Some(ctx.text(child));
            }
            "user_type" | "optional_type" | "array_type" | "dictionary_type" | "function_type" => {
                walk_type(ctx, child);
                ty = primary_type_in_node(ctx.index, ctx.scope, ctx.src, child);
            }
            _ => {
                walk_type(ctx, child);
            }
        }
    }
    if let Some(n) = name {
        ctx.bindings.bind(n, ty);
    }
}

fn walk_type<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) {
    match node.kind() {
        "type_identifier" => {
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

fn extract_swift_pattern_name<'s>(ctx: &SemanticContext<'_, 's>, node: Node<'_>) -> Option<&'s str> {
    if node.kind() == "simple_identifier" {
        return Some(ctx.text(node));
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if let Some(n) = extract_swift_pattern_name(ctx, child) {
            return Some(n);
        }
    }
    None
}
