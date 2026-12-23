//! C++ Tree-sitter CST walker driving [`super::SemanticContext`].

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
        // Skip preprocessor directives (`#include <nv/clipboard/...>`).
        "preproc_include" | "preproc_def" | "preproc_ifdef" | "preproc_if" => None,

        // Scoped blocks
        "compound_statement" => {
            ctx.bindings.open();
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                eval(ctx, child, None, &[]);
            }
            ctx.bindings.close();
            None
        }

        // Variable declarations:
        // `nv::hybrid::ClipboardClient clipboard;`
        // `nv::hybrid::RichClipboardPayload rich{};`
        // `auto text = clipboard.read_text();`
        "declaration" => {
            let ty_node = node.child_by_field_name("type");
            let ann_ty = ty_node.and_then(|t| eval_cpp_type(ctx, t));
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if Some(child) == ty_node {
                    continue;
                }
                match child.kind() {
                    "init_declarator" => {
                        let init_ty = child
                            .child_by_field_name("value")
                            .and_then(|v| eval(ctx, v, ann_ty, &[]));
                        if let Some(decl) = child.child_by_field_name("declarator")
                            && let Some(name) = extract_cpp_declarator_name(ctx, decl)
                        {
                            ctx.bindings.bind(name, ann_ty.or(init_ty));
                        }
                    }
                    "identifier" | "reference_declarator" | "pointer_declarator" => {
                        if let Some(name) = extract_cpp_declarator_name(ctx, child) {
                            ctx.bindings.bind(name, ann_ty);
                        }
                    }
                    _ => {
                        eval(ctx, child, ann_ty, &[]);
                    }
                }
            }
            None
        }

        // `for (const auto& device : devices) { ... }`
        "for_range_loop" => {
            ctx.bindings.open();
            let ann_ty = node
                .child_by_field_name("type")
                .and_then(|t| eval_cpp_type(ctx, t));
            let range_ty = node
                .child_by_field_name("right")
                .and_then(|r| eval(ctx, r, None, &[]));
            if let Some(decl) = node.child_by_field_name("declarator")
                && let Some(name) = extract_cpp_declarator_name(ctx, decl)
            {
                ctx.bindings.bind(name, ann_ty.or(range_ty));
            }
            if let Some(body) = node.child_by_field_name("body") {
                eval(ctx, body, None, &[]);
            }
            ctx.bindings.close();
            None
        }

        // Function / method definitions & signatures
        "function_definition" | "field_declaration" => {
            let is_fn_def = node.kind() == "function_definition";
            if is_fn_def {
                ctx.bindings.open();
            }
            if let Some(t) = node.child_by_field_name("type") {
                eval_cpp_type(ctx, t);
            }
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if node.child_by_field_name("type") == Some(child) {
                    continue;
                }
                match child.kind() {
                    "function_declarator" => walk_fn_declarator(ctx, child),
                    "compound_statement" => {
                        eval(ctx, child, None, &[]);
                    }
                    "field_identifier" => {}
                    _ => {
                        eval(ctx, child, None, &[]);
                    }
                }
            }
            if is_fn_def {
                ctx.bindings.close();
            }
            None
        }

        "function_declarator" => {
            walk_fn_declarator(ctx, node);
            None
        }

        // Class / struct / enum definitions: skip defined name, walk base classes & body.
        "class_specifier" | "struct_specifier" | "enum_specifier" => {
            let def_name = node.child_by_field_name("name");
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if Some(child) != def_name {
                    eval(ctx, child, None, &[]);
                }
            }
            None
        }

        // Parameters: `const nv::hybrid::RichClipboardPayload& p`
        "parameter_declaration" => {
            let ty = node
                .child_by_field_name("type")
                .and_then(|t| eval_cpp_type(ctx, t));
            if let Some(decl) = node.child_by_field_name("declarator")
                && let Some(name) = extract_cpp_declarator_name(ctx, decl)
            {
                ctx.bindings.bind_param(name, ty);
            }
            None
        }

        // C++ lambdas: `[&](auto res) { ... }`, `[](const CapturedPhoto& photo) { ... }`
        "lambda_expression" => {
            ctx.bindings.open();
            if let Some(decl) = node.child_by_field_name("declarator")
                && let Some(params) = decl.child_by_field_name("parameters")
            {
                let mut idx = 0usize;
                let mut pc = params.walk();
                for p in params.named_children(&mut pc) {
                    if p.kind() == "parameter_declaration" {
                        let ann = p
                            .child_by_field_name("type")
                            .and_then(|t| eval_cpp_type(ctx, t));
                        let expected = callback_params.get(idx).copied().flatten();
                        if let Some(d) = p.child_by_field_name("declarator")
                            && let Some(name) = extract_cpp_declarator_name(ctx, d)
                        {
                            ctx.bindings.bind(name, ann.or(expected));
                        }
                        idx += 1;
                    }
                }
            }
            if let Some(body) = node.child_by_field_name("body") {
                eval(ctx, body, None, &[]);
            }
            ctx.bindings.close();
            None
        }

        // Calls: `clipboard.write_text("...")`, `nv::hybrid::ClipboardClient::register_provider(...)`
        "call_expression" => eval_call(ctx, node),

        // Member access: `rich.plainText`, `ptr->method`, `rich->html`
        "field_expression" => {
            let recv_ty = node
                .child_by_field_name("argument")
                .and_then(|v| eval(ctx, v, None, &[]));
            if let Some(field) = node.child_by_field_name("field") {
                return ctx.resolve_member_access(recv_ty, field, false).ty;
            }
            None
        }

        // Qualified identifiers & types: `nv::hybrid::ClipboardFormat::Html`, `std::optional`
        "qualified_identifier" | "scoped_type_identifier" => {
            let segs = collect_cpp_path(node);
            let ty = ctx.resolve_qualified_path(&segs, false, false).ty;
            walk_cpp_template_args(ctx, node);
            ty
        }

        // Template types: `std::optional<nv::hybrid::RichClipboardPayload>`
        "template_type" | "template_function" => {
            let ty = node
                .child_by_field_name("name")
                .and_then(|n| eval_cpp_type(ctx, n));
            if let Some(args) = node.child_by_field_name("arguments") {
                let mut ac = args.walk();
                for arg in args.named_children(&mut ac) {
                    eval_cpp_type(ctx, arg);
                }
            }
            ty
        }

        // Types
        "type_identifier" | "primitive_type" => ctx.resolve_type_ident(node),

        // Wrapper expressions (`*opt`, `(expr)`, `arr[0]`)
        "parenthesized_expression" | "pointer_expression" | "unary_expression" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if let Some(ty) = eval(ctx, child, expected_ty, callback_params) {
                    return Some(ty);
                }
            }
            None
        }
        "subscript_expression" => {
            let recv = node
                .child_by_field_name("argument")
                .and_then(|a| eval(ctx, a, None, &[]));
            if let Some(idx) = node.child_by_field_name("indices") {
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

fn eval_call<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) -> Option<usize> {
    let func = node.child_by_field_name("function")?;
    let args = node.child_by_field_name("arguments");

    let res = match func.kind() {
        "field_expression" => {
            let recv_ty = func
                .child_by_field_name("argument")
                .and_then(|v| eval(ctx, v, None, &[]));
            match func.child_by_field_name("field") {
                Some(f) => ctx.resolve_member_access(recv_ty, f, true),
                None => CallResolution::default(),
            }
        }
        "qualified_identifier" | "identifier" => {
            let segs = collect_cpp_path(func);
            ctx.resolve_qualified_path(&segs, true, false)
        }
        "template_function" => {
            if let Some(ta) = func.child_by_field_name("arguments") {
                let mut ac = ta.walk();
                for arg in ta.named_children(&mut ac) {
                    eval_cpp_type(ctx, arg);
                }
            }
            match func.child_by_field_name("name") {
                Some(n) => {
                    let segs = collect_cpp_path(n);
                    ctx.resolve_qualified_path(&segs, true, false)
                }
                None => CallResolution::default(),
            }
        }
        _ => {
            eval(ctx, func, None, &[]);
            CallResolution::default()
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

fn walk_fn_declarator<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) {
    if let Some(params) = node.child_by_field_name("parameters") {
        let mut pc = params.walk();
        for p in params.named_children(&mut pc) {
            eval(ctx, p, None, &[]);
        }
    }
    if let Some(trailing) = node.child_by_field_name("trailing_return_type") {
        eval_cpp_type(ctx, trailing);
    }
}

fn eval_cpp_type<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) -> Option<usize> {
    match node.kind() {
        "placeholder_type_specifier" => None,
        "type_identifier" | "primitive_type" => ctx.resolve_type_ident(node),
        "qualified_identifier" | "scoped_type_identifier" => {
            let segs = collect_cpp_path(node);
            let ty = ctx.resolve_qualified_path(&segs, false, false).ty;
            walk_cpp_template_args(ctx, node);
            ty
        }
        "template_type" => {
            let outer = node
                .child_by_field_name("name")
                .and_then(|n| eval_cpp_type(ctx, n));
            if let Some(args) = node.child_by_field_name("arguments") {
                let mut ac = args.walk();
                for arg in args.named_children(&mut ac) {
                    eval_cpp_type(ctx, arg);
                }
            }
            outer.or_else(|| primary_type_in_node(ctx.index, ctx.scope, ctx.src, node))
        }
        _ => {
            let mut found = None;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                let ty = eval_cpp_type(ctx, child);
                if found.is_none() {
                    found = ty;
                }
            }
            found
        }
    }
}

fn collect_cpp_path<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let mut segs = Vec::new();
    collect_cpp_path_into(node, &mut segs);
    segs
}

fn collect_cpp_path_into<'t>(node: Node<'t>, out: &mut Vec<Node<'t>>) {
    match node.kind() {
        "qualified_identifier" | "scoped_type_identifier" => {
            if let Some(scope) = node.child_by_field_name("scope") {
                collect_cpp_path_into(scope, out);
            }
            if let Some(name) = node.child_by_field_name("name") {
                collect_cpp_path_into(name, out);
            }
        }
        "identifier" | "type_identifier" | "namespace_identifier" | "field_identifier" => {
            out.push(node);
        }
        "template_type" => {
            if let Some(name) = node.child_by_field_name("name") {
                collect_cpp_path_into(name, out);
            }
        }
        _ => {}
    }
}

fn walk_cpp_template_args<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "template_type" {
            if let Some(args) = child.child_by_field_name("arguments") {
                let mut ac = args.walk();
                for arg in args.named_children(&mut ac) {
                    eval_cpp_type(ctx, arg);
                }
            }
        } else if matches!(child.kind(), "qualified_identifier" | "scoped_type_identifier") {
            walk_cpp_template_args(ctx, child);
        }
    }
}

fn extract_cpp_declarator_name<'s>(
    ctx: &SemanticContext<'_, 's>,
    node: Node<'_>,
) -> Option<&'s str> {
    if node.kind() == "identifier" {
        return Some(ctx.text(node));
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if let Some(name) = extract_cpp_declarator_name(ctx, child) {
            return Some(name);
        }
    }
    None
}
