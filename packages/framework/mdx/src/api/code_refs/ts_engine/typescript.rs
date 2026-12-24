//! TypeScript Tree-sitter CST walker driving [`super::SemanticContext`].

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
        "statement_block" => {
            ctx.bindings.open();
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                eval(ctx, child, None, &[]);
            }
            ctx.bindings.close();
            None
        }

        // `import { ClipboardClient, ClipboardFormat } from '...'`
        "import_specifier" => {
            if let Some(name) = node.child_by_field_name("name") {
                ctx.resolve_value_ident(name);
            }
            None
        }

        // `const clipboard = new ClipboardClient();`, `let x: MyType = ...;`
        "variable_declarator" => {
            let ann_ty = node.child_by_field_name("type").and_then(|t| {
                walk_type(ctx, t);
                primary_type_in_node(ctx.index, ctx.scope, ctx.src, t)
            });
            let init_ty = node
                .child_by_field_name("value")
                .and_then(|v| eval(ctx, v, ann_ty, &[]));
            if let Some(name) = node.child_by_field_name("name")
                && name.kind() == "identifier"
            {
                ctx.bindings.bind(ctx.text(name), ann_ty.or(init_ty));
            }
            None
        }

        // `for (const device of devices) { ... }`
        "for_in_statement" => {
            ctx.bindings.open();
            let right_ty = node
                .child_by_field_name("right")
                .and_then(|r| eval(ctx, r, None, &[]));
            if let Some(left) = node.child_by_field_name("left")
                && let Some(name) = extract_ts_binding_name(ctx, left)
            {
                ctx.bindings.bind(name, right_ty);
            }
            if let Some(body) = node.child_by_field_name("body") {
                eval(ctx, body, None, &[]);
            }
            ctx.bindings.close();
            None
        }

        // Function / method declarations
        "function_declaration" | "method_definition" | "method_signature" | "function_signature" => {
            ctx.bindings.open();
            let def_name = node.child_by_field_name("name");
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if Some(child) == def_name {
                    continue;
                }
                eval(ctx, child, None, &[]);
            }
            ctx.bindings.close();
            None
        }

        // Class / interface / type / enum declarations: skip defined name.
        "class_declaration"
        | "interface_declaration"
        | "type_alias_declaration"
        | "enum_declaration" => {
            let def_name = node.child_by_field_name("name");
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if Some(child) != def_name {
                    eval(ctx, child, None, &[]);
                }
            }
            None
        }

        // Parameters: `payload: RichClipboardPayload`, `opt?: Foo`
        "required_parameter" | "optional_parameter" => {
            let ty = node.child_by_field_name("type").and_then(|t| {
                walk_type(ctx, t);
                primary_type_in_node(ctx.index, ctx.scope, ctx.src, t)
            });
            if let Some(pat) = node.child_by_field_name("pattern")
                && pat.kind() == "identifier"
            {
                ctx.bindings.bind(ctx.text(pat), ty);
            }
            None
        }

        // Arrow functions: `(photo) => ...`, `photo => ...`, `(photo: CapturedPhoto) => { ... }`
        "arrow_function" => {
            ctx.bindings.open();
            if let Some(p) = node.child_by_field_name("parameter")
                && p.kind() == "identifier"
            {
                let expected = callback_params.first().copied().flatten();
                ctx.bindings.bind(ctx.text(p), expected);
            }
            if let Some(params) = node.child_by_field_name("parameters") {
                let mut idx = 0usize;
                let mut pc = params.walk();
                for param in params.named_children(&mut pc) {
                    let expected = callback_params.get(idx).copied().flatten();
                    match param.kind() {
                        "required_parameter" | "optional_parameter" => {
                            let ann = param.child_by_field_name("type").and_then(|t| {
                                walk_type(ctx, t);
                                primary_type_in_node(ctx.index, ctx.scope, ctx.src, t)
                            });
                            if let Some(pat) = param.child_by_field_name("pattern")
                                && pat.kind() == "identifier"
                            {
                                ctx.bindings.bind(ctx.text(pat), ann.or(expected));
                            }
                            idx += 1;
                        }
                        "identifier" => {
                            ctx.bindings.bind(ctx.text(param), expected);
                            idx += 1;
                        }
                        _ => {}
                    }
                }
            }
            if let Some(ret) = node.child_by_field_name("return_type") {
                walk_type(ctx, ret);
            }
            if let Some(body) = node.child_by_field_name("body") {
                eval(ctx, body, None, &[]);
            }
            ctx.bindings.close();
            None
        }

        // `new ClipboardClient(...)`
        "new_expression" => {
            let res = node
                .child_by_field_name("constructor")
                .map(|c| eval_ts_callee(ctx, c))
                .unwrap_or_default();
            if let Some(args) = node.child_by_field_name("arguments") {
                eval_ts_args(ctx, args, &res);
            }
            res.ty
        }

        // `clipboard.writeRich({ plainText: '...', html: '...' })`
        "call_expression" => {
            let res = node
                .child_by_field_name("function")
                .map(|f| eval_ts_callee(ctx, f))
                .unwrap_or_default();
            if let Some(args) = node.child_by_field_name("arguments") {
                eval_ts_args(ctx, args, &res);
            }
            res.ty
        }

        // `ClipboardFormat.Html`, `rich.plainText`, `rich?.html`
        "member_expression" => {
            let recv_ty = node
                .child_by_field_name("object")
                .and_then(|o| eval(ctx, o, None, &[]));
            if let Some(prop) = node.child_by_field_name("property") {
                return ctx.resolve_member_access(recv_ty, prop, false).ty;
            }
            None
        }

        // Object literal with bidirectional expected type:
        // `clipboard.writeRich({ plainText: 'Native View', html: '...' })`
        "object" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "pair" => {
                        let fty = child.child_by_field_name("key").and_then(|k| {
                            expected_ty.and_then(|o| ctx.resolve_record_field(o, k))
                        });
                        if let Some(val) = child.child_by_field_name("value") {
                            eval(ctx, val, fty, &[]);
                        }
                    }
                    "shorthand_property_identifier" => {
                        if let Some(o) = expected_ty {
                            ctx.resolve_record_field(o, child);
                        }
                    }
                    _ => {
                        eval(ctx, child, None, &[]);
                    }
                }
            }
            expected_ty
        }

        // Types
        "type_annotation" | "generic_type" | "union_type" | "intersection_type" | "array_type"
        | "type_arguments" | "extends_clause" | "implements_clause" => {
            walk_type(ctx, node);
            primary_type_in_node(ctx.index, ctx.scope, ctx.src, node)
        }
        "type_identifier" => ctx.resolve_type_ident(node),

        // Wrapper expressions (`await expr`, `(expr)`, `expr!`, `expr as Type`)
        "await_expression" | "parenthesized_expression" | "non_null_expression" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if let Some(ty) = eval(ctx, child, expected_ty, callback_params) {
                    return Some(ty);
                }
            }
            None
        }
        "as_expression" => {
            if let Some(v) = node.named_child(0) {
                eval(ctx, v, None, &[]);
            }
            node.named_child(1).and_then(|t| {
                walk_type(ctx, t);
                primary_type_in_node(ctx.index, ctx.scope, ctx.src, t)
            })
        }
        "subscript_expression" => {
            let recv = node
                .child_by_field_name("object")
                .and_then(|o| eval(ctx, o, None, &[]));
            if let Some(idx) = node.child_by_field_name("index") {
                eval(ctx, idx, None, &[]);
            }
            recv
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

fn eval_ts_callee<'a, 's>(ctx: &mut SemanticContext<'a, 's>, callee: Node<'_>) -> CallResolution {
    match callee.kind() {
        "member_expression" => {
            let recv_ty = callee
                .child_by_field_name("object")
                .and_then(|o| eval(ctx, o, None, &[]));
            match callee.child_by_field_name("property") {
                Some(prop) => ctx.resolve_member_access(recv_ty, prop, true),
                None => CallResolution::default(),
            }
        }
        "identifier" => ctx.resolve_callee_ident(callee),
        _ => {
            eval(ctx, callee, None, &[]);
            CallResolution::default()
        }
    }
}

fn eval_ts_args<'a, 's>(
    ctx: &mut SemanticContext<'a, 's>,
    args: Node<'_>,
    res: &CallResolution,
) {
    let mut idx = 0usize;
    let mut cursor = args.walk();
    for arg in args.named_children(&mut cursor) {
        let expected = res.sig.param_types.get(idx).copied().flatten();
        eval(ctx, arg, expected, &res.sig.callback_params);
        idx += 1;
    }
}

fn walk_type<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) {
    match node.kind() {
        "type_identifier" => {
            ctx.resolve_type_ident(node);
        }
        "identifier" if node.parent().is_some_and(|p| p.kind() == "extends_clause") => {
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

fn extract_ts_binding_name<'s>(ctx: &SemanticContext<'_, 's>, node: Node<'_>) -> Option<&'s str> {
    if node.kind() == "identifier" {
        return Some(ctx.text(node));
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if let Some(n) = extract_ts_binding_name(ctx, child) {
            return Some(n);
        }
    }
    None
}
