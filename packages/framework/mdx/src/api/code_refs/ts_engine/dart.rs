//! Dart Tree-sitter (`tree-sitter-dart 0.3`) CST walker driving [`super::SemanticContext`].

use tree_sitter::Node;

use crate::api::code_refs::ts_engine::signatures::primary_type_in_node;
use crate::api::code_refs::ts_engine::{CallResolution, SemanticContext};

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
        "block" => {
            ctx.bindings.open();
            let mut last = None;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                last = eval(ctx, child, None, &[]);
            }
            ctx.bindings.close();
            last
        }

        // Imports
        "import_or_export" => None,

        // Variable declarations:
        // `final clipboard = ClipboardClient();`, `const rich = RichClipboardPayload(...);`,
        // `ClipboardClient clipboard = ...;`
        "local_variable_declaration" | "top_level_variable_declaration" => {
            let mut ann_ty = None;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "type_identifier" | "type_arguments" => {
                        walk_type(ctx, child);
                        if ann_ty.is_none() {
                            ann_ty = primary_type_in_node(ctx.index, ctx.scope, ctx.src, child);
                        }
                    }
                    _ => {
                        eval(ctx, child, ann_ty, &[]);
                    }
                }
            }
            None
        }
        "initialized_identifier" | "initialized_variable_declaration" => {
            let init_ty = node
                .child_by_field_name("value")
                .and_then(|v| eval(ctx, v, expected_ty, &[]));
            if let Some(name) = node.child_by_field_name("name") {
                ctx.bindings.bind(ctx.text(name), expected_ty.or(init_ty));
            }
            None
        }

        // `for (final device in devices) { ... }`
        "for_statement" => {
            ctx.bindings.open();
            let mut var_name = None;
            let mut iter_ty = None;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "for_loop_parts" => {
                        let mut fc = child.walk();
                        for part in child.named_children(&mut fc) {
                            match part.kind() {
                                "identifier" if var_name.is_none() => {
                                    var_name = Some(ctx.text(part));
                                }
                                _ => {
                                    let ty = eval(ctx, part, None, &[]);
                                    if iter_ty.is_none() {
                                        iter_ty = ty;
                                    }
                                }
                            }
                        }
                    }
                    _ => {
                        if let Some(name) = var_name.take() {
                            ctx.bindings.bind(name, iter_ty);
                        }
                        eval(ctx, child, None, &[]);
                    }
                }
            }
            ctx.bindings.close();
            None
        }

        // Declarations: skip defined name, link types, bind parameters.
        "function_signature" => {
            let def_name = node.child_by_field_name("name");
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if Some(child) != def_name {
                    eval(ctx, child, None, &[]);
                }
            }
            None
        }
        "class_definition" | "enum_declaration" | "mixin_declaration" => {
            let def_name = node.child_by_field_name("name");
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if Some(child) != def_name {
                    eval(ctx, child, None, &[]);
                }
            }
            None
        }
        "formal_parameter" | "normal_formal_parameter" | "simple_formal_parameter" => {
            let mut ty = None;
            let mut name = None;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "type_identifier" => {
                        walk_type(ctx, child);
                        ty = primary_type_in_node(ctx.index, ctx.scope, ctx.src, child);
                    }
                    "identifier" => name = Some(ctx.text(child)),
                    _ => {
                        eval(ctx, child, None, &[]);
                    }
                }
            }
            if let Some(n) = name {
                ctx.bindings.bind_param(n, ty);
            }
            None
        }

        // Closures: `(photo) => ...`, `(CapturedPhoto photo) { ... }`
        "function_expression" => {
            ctx.bindings.open();
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() == "formal_parameter_list" {
                    let mut idx = 0usize;
                    let mut pc = child.walk();
                    for p in child.named_children(&mut pc) {
                        let expected = callback_params.get(idx).copied().flatten();
                        bind_dart_closure_param(ctx, p, expected);
                        idx += 1;
                    }
                } else {
                    eval(ctx, child, None, &[]);
                }
            }
            ctx.bindings.close();
            None
        }

        // Calls: `ClipboardClient()`, `clipboard.writeText('hi')`
        "call_expression" => {
            let func = node.child_by_field_name("function");
            let args = node.child_by_field_name("arguments");
            let (res, is_ctor) = match func {
                Some(f) if matches!(f.kind(), "member_expression" | "null_aware_member_expression") => {
                    (eval_member(ctx, f, true), false)
                }
                Some(f) if matches!(f.kind(), "identifier" | "type_identifier") => {
                    let r = ctx.resolve_callee_ident(f);
                    let ctor = r.ty.is_some()
                        && ctx
                            .text(f)
                            .as_bytes()
                            .first()
                            .is_some_and(u8::is_ascii_uppercase);
                    (r, ctor)
                }
                Some(f) => {
                    eval(ctx, f, None, &[]);
                    (CallResolution::default(), false)
                }
                None => (CallResolution::default(), false),
            };
            if let Some(args_node) = args {
                eval_dart_arguments(ctx, args_node, is_ctor.then_some(res.ty).flatten(), &res);
            }
            res.ty
        }

        // `const RichClipboardPayload(plainText: '...')` / `new ClipboardClient()`
        "const_object_expression" | "constructor_invocation" => {
            let ty_node = node.child_by_field_name("type");
            let owner = ty_node.and_then(|t| eval_dart_type(ctx, t));
            if let Some(ctor) = node.child_by_field_name("constructor")
                && let Some(o) = owner
            {
                ctx.resolve_member_access(Some(o), ctor, true);
            }
            if let Some(args) = node.child_by_field_name("arguments") {
                eval_dart_arguments(ctx, args, owner, &CallResolution::default());
            }
            owner
        }

        // Member access: `ClipboardFormat.html`, `readRich?.html`, `rich.plainText`
        "member_expression" | "null_aware_member_expression" => eval_member(ctx, node, false).ty,

        // Wrapper expressions
        "unary_expression"
        | "await_expression"
        | "parenthesized_expression"
        | "postfix_expression"
        | "null_assertion_expression" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if let Some(ty) = eval(ctx, child, expected_ty, callback_params) {
                    return Some(ty);
                }
            }
            None
        }

        // Types
        "type_identifier" => ctx.resolve_type_ident(node),
        "type_arguments" | "superclass" | "interfaces" => {
            walk_type(ctx, node);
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

fn eval_member<'a, 's>(
    ctx: &mut SemanticContext<'a, 's>,
    node: Node<'_>,
    is_call: bool,
) -> CallResolution {
    let recv_ty = node
        .child_by_field_name("object")
        .and_then(|o| eval(ctx, o, None, &[]));
    match node.child_by_field_name("property") {
        Some(prop) => ctx.resolve_member_access(recv_ty, prop, is_call),
        None => CallResolution::default(),
    }
}

fn eval_dart_type<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) -> Option<usize> {
    if node.kind() == "type_identifier" {
        return ctx.resolve_type_ident(node);
    }
    let mut found = None;
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let ty = eval_dart_type(ctx, child);
        if found.is_none() {
            found = ty;
        }
    }
    found
}

fn eval_dart_arguments<'a, 's>(
    ctx: &mut SemanticContext<'a, 's>,
    args_container: Node<'_>,
    ctor_owner: Option<usize>,
    res: &CallResolution,
) {
    let mut arg_idx = 0usize;
    let mut cursor = args_container.walk();
    for child in args_container.named_children(&mut cursor) {
        if child.kind() == "named_argument" {
            let mut field_ty = res.sig.param_types.get(arg_idx).copied().flatten();
            let mut nc = child.walk();
            for part in child.named_children(&mut nc) {
                if part.kind() == "label" {
                    if let Some(owner) = ctor_owner
                        && let Some(id) = part.named_child(0)
                    {
                        field_ty = ctx.resolve_record_field(owner, id).or(field_ty);
                    }
                } else {
                    eval(ctx, part, field_ty, &res.sig.callback_params);
                }
            }
        } else {
            let expected = res.sig.param_types.get(arg_idx).copied().flatten();
            eval(ctx, child, expected, &res.sig.callback_params);
        }
        arg_idx += 1;
    }
}

fn bind_dart_closure_param<'a, 's>(
    ctx: &mut SemanticContext<'a, 's>,
    node: Node<'_>,
    expected: Option<usize>,
) {
    let mut ty = None;
    let mut name = None;
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "type_identifier" => {
                walk_type(ctx, child);
                ty = primary_type_in_node(ctx.index, ctx.scope, ctx.src, child);
            }
            "identifier" => name = Some(ctx.text(child)),
            _ => bind_dart_closure_param(ctx, child, expected),
        }
    }
    if let Some(n) = name {
        ctx.bindings.bind(n, ty.or(expected));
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
