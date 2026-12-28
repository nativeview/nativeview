//! Usage analysis, struct elision checks, multi-use expression counting, and shared C-like
//! reserved identifier table for SkSL/AGSL and GLSL ES 3.00.

use std::collections::{HashMap, HashSet};

use naga::proc::TypeResolution;
use naga::valid::{FunctionInfo, ModuleInfo};
use naga::{
    AddressSpace, BinaryOperator, Block, Expression, Function, Handle, MathFunction, Module,
    RelationalFunction, Scalar, ScalarKind, Statement, Type, TypeInner,
};

use crate::reflect::{FragmentContract, FragmentOutput, PositionInput};

/// Summary of uniform, input-struct, and output-struct references across a module.
pub(crate) struct UsageSummary {
    pub(crate) used_uniform_members: HashSet<u32>,
    pub(crate) whole_uniform_loaded: bool,
    pub(crate) whole_input_struct_used: bool,
    pub(crate) output_struct_used: bool,
}

pub(crate) fn scan_usage(
    module: &Module,
    info: &ModuleInfo,
    contract: &FragmentContract,
) -> UsageSummary {
    let mut used_uniform_members = HashSet::new();
    let mut whole_uniform_loaded = false;
    let mut whole_input_struct_used = false;
    let mut output_struct_used = false;

    let uniform_struct_ty = contract.uniform_struct_ty;
    let input_struct_ty = match contract.position_input {
        PositionInput::StructMember { struct_ty, .. } => Some(struct_ty),
        _ => None,
    };
    let output_struct_ty = match contract.output_kind {
        FragmentOutput::StructMember { struct_ty, .. } => Some(struct_ty),
        _ => None,
    };

    // Private globals referencing any special struct force it to be emitted.
    for (_, gv) in module.global_variables.iter() {
        if gv.space != AddressSpace::Private {
            continue;
        }
        if uniform_struct_ty.is_some_and(|t| type_contains(module, gv.ty, t)) {
            whole_uniform_loaded = true;
        }
        if input_struct_ty.is_some_and(|t| type_contains(module, gv.ty, t)) {
            whole_input_struct_used = true;
        }
        if output_struct_ty.is_some_and(|t| type_contains(module, gv.ty, t)) {
            output_struct_used = true;
        }
    }

    // Helper functions referencing special structs or uniforms.
    for (fn_h, func) in module.functions.iter() {
        let f_info = &info[fn_h];
        if let Some(ugv) = contract.uniform_global {
            scan_uniform_uses_in_fn(
                module,
                func,
                f_info,
                ugv,
                uniform_struct_ty,
                &mut used_uniform_members,
                &mut whole_uniform_loaded,
            );
        }
        if input_struct_ty.is_some_and(|t| helper_references_type(module, func, f_info, t)) {
            whole_input_struct_used = true;
        }
        if output_struct_ty.is_some_and(|t| helper_references_type(module, func, f_info, t)) {
            output_struct_used = true;
        }
    }

    // Entry point analysis.
    let ep = &module.entry_points[contract.entry_point_index];
    let ep_fn = &ep.function;
    let ep_info = info.get_entry_point(contract.entry_point_index);

    if let Some(ugv) = contract.uniform_global {
        scan_uniform_uses_in_fn(
            module,
            ep_fn,
            ep_info,
            ugv,
            uniform_struct_ty,
            &mut used_uniform_members,
            &mut whole_uniform_loaded,
        );
    }

    if let PositionInput::StructMember {
        arg_index,
        struct_ty,
        member_index,
    } = contract.position_input
        && !whole_input_struct_used
    {
        whole_input_struct_used =
            entry_uses_input_struct(module, ep_fn, ep_info, arg_index, struct_ty, member_index);
    }

    if let FragmentOutput::StructMember { struct_ty, .. } = contract.output_kind
        && !output_struct_used
    {
        output_struct_used = entry_uses_output_struct(module, ep_fn, ep_info, struct_ty);
    }

    UsageSummary {
        used_uniform_members,
        whole_uniform_loaded,
        whole_input_struct_used,
        output_struct_used,
    }
}

fn scan_uniform_uses_in_fn(
    module: &Module,
    func: &Function,
    func_info: &FunctionInfo,
    ugv: Handle<naga::GlobalVariable>,
    uniform_struct_ty: Option<Handle<Type>>,
    used_members: &mut HashSet<u32>,
    whole_uniform: &mut bool,
) {
    let mut ugv_handles = HashSet::new();
    for (h, expr) in func.expressions.iter() {
        if matches!(expr, Expression::GlobalVariable(g) if *g == ugv) {
            ugv_handles.insert(h);
        }
    }
    if let Some(ust) = uniform_struct_ty {
        if func
            .local_variables
            .iter()
            .any(|(_, lv)| type_contains(module, lv.ty, ust))
            || func
                .arguments
                .iter()
                .any(|a| type_contains(module, a.ty, ust))
            || func
                .result
                .as_ref()
                .is_some_and(|r| type_contains(module, r.ty, ust))
        {
            *whole_uniform = true;
        }
        for (h, _) in func.expressions.iter() {
            if !ugv_handles.contains(&h) && res_contains(module, &func_info[h].ty, ust) {
                *whole_uniform = true;
            }
        }
    }
    for (_, expr) in func.expressions.iter() {
        if let Expression::AccessIndex { base, index } = expr
            && ugv_handles.contains(base)
        {
            used_members.insert(*index);
            continue;
        }
        for_each_expr_child(expr, &mut |child| {
            if ugv_handles.contains(&child) {
                *whole_uniform = true;
            }
        });
    }
    for (_, lv) in func.local_variables.iter() {
        if let Some(init) = lv.init
            && ugv_handles.contains(&init)
        {
            *whole_uniform = true;
        }
    }
    for_each_stmt_expr(&func.body, &mut |child, _is_return| {
        if ugv_handles.contains(&child) {
            *whole_uniform = true;
        }
    });
}

fn helper_references_type(
    module: &Module,
    func: &Function,
    func_info: &FunctionInfo,
    target_ty: Handle<Type>,
) -> bool {
    if func
        .result
        .as_ref()
        .is_some_and(|r| type_contains(module, r.ty, target_ty))
        || func
            .arguments
            .iter()
            .any(|a| type_contains(module, a.ty, target_ty))
        || func
            .local_variables
            .iter()
            .any(|(_, lv)| type_contains(module, lv.ty, target_ty))
    {
        return true;
    }
    func.expressions
        .iter()
        .any(|(h, _)| res_contains(module, &func_info[h].ty, target_ty))
}

fn entry_uses_input_struct(
    module: &Module,
    func: &Function,
    func_info: &FunctionInfo,
    arg_index: u32,
    struct_ty: Handle<Type>,
    member_index: u32,
) -> bool {
    if func
        .local_variables
        .iter()
        .any(|(_, lv)| type_contains(module, lv.ty, struct_ty))
    {
        return true;
    }

    let mut arg_handles = HashSet::new();
    for (h, expr) in func.expressions.iter() {
        if matches!(expr, Expression::FunctionArgument(a) if *a == arg_index) {
            arg_handles.insert(h);
        } else if res_contains(module, &func_info[h].ty, struct_ty) {
            return true;
        }
    }

    let mut non_member_use = false;
    for (_, expr) in func.expressions.iter() {
        if let Expression::AccessIndex { base, index } = expr
            && arg_handles.contains(base)
        {
            if *index != member_index {
                return true;
            }
            continue;
        }
        for_each_expr_child(expr, &mut |child| {
            if arg_handles.contains(&child) {
                non_member_use = true;
            }
        });
        if non_member_use {
            return true;
        }
    }

    for (_, lv) in func.local_variables.iter() {
        if let Some(init) = lv.init
            && arg_handles.contains(&init)
        {
            return true;
        }
    }

    for_each_stmt_expr(&func.body, &mut |child, _| {
        if arg_handles.contains(&child) {
            non_member_use = true;
        }
    });
    non_member_use
}

fn entry_uses_output_struct(
    module: &Module,
    func: &Function,
    func_info: &FunctionInfo,
    struct_ty: Handle<Type>,
) -> bool {
    if func
        .local_variables
        .iter()
        .any(|(_, lv)| type_contains(module, lv.ty, struct_ty))
    {
        return true;
    }

    let mut return_uses: HashMap<Handle<Expression>, u32> = HashMap::new();
    let mut other_uses: HashMap<Handle<Expression>, u32> = HashMap::new();

    for (_, expr) in func.expressions.iter() {
        for_each_expr_child(expr, &mut |child| {
            *other_uses.entry(child).or_insert(0) += 1;
        });
    }
    for (_, lv) in func.local_variables.iter() {
        if let Some(init) = lv.init {
            *other_uses.entry(init).or_insert(0) += 1;
        }
    }
    for_each_stmt_expr(&func.body, &mut |child, is_return| {
        if is_return {
            *return_uses.entry(child).or_insert(0) += 1;
        } else {
            *other_uses.entry(child).or_insert(0) += 1;
        }
    });

    for (h, expr) in func.expressions.iter() {
        if !res_contains(module, &func_info[h].ty, struct_ty) {
            continue;
        }
        let is_direct_compose = matches!(expr, Expression::Compose { ty, .. } if *ty == struct_ty);
        let is_named = func.named_expressions.contains_key(&h);
        let non_ret = other_uses.get(&h).copied().unwrap_or(0);
        let ret = return_uses.get(&h).copied().unwrap_or(0);
        if !is_direct_compose || is_named || non_ret > 0 || ret > 1 {
            return true;
        }
    }

    false
}

fn type_contains(module: &Module, ty_h: Handle<Type>, target: Handle<Type>) -> bool {
    if ty_h == target {
        return true;
    }
    match &module.types[ty_h].inner {
        TypeInner::Pointer { base, .. } | TypeInner::Array { base, .. } => {
            type_contains(module, *base, target)
        }
        TypeInner::Struct { members, .. } => members
            .iter()
            .any(|m| type_contains(module, m.ty, target)),
        _ => false,
    }
}

fn res_contains(module: &Module, res: &TypeResolution, target: Handle<Type>) -> bool {
    match res {
        TypeResolution::Handle(h) => type_contains(module, *h, target),
        TypeResolution::Value(TypeInner::Pointer { base, .. } | TypeInner::Array { base, .. }) => {
            type_contains(module, *base, target)
        }
        TypeResolution::Value(_) => false,
    }
}

fn resolve_ty<'a>(module: &'a Module, res: &'a TypeResolution) -> &'a TypeInner {
    match res {
        TypeResolution::Handle(h) => &module.types[*h].inner,
        TypeResolution::Value(inner) => inner,
    }
}

pub(super) fn is_float_type(inner: &TypeInner) -> bool {
    matches!(
        inner,
        TypeInner::Scalar(Scalar {
            kind: ScalarKind::Float,
            ..
        }) | TypeInner::Vector {
            scalar: Scalar {
                kind: ScalarKind::Float,
                ..
            },
            ..
        }
    )
}

fn is_bool_vec_type(inner: &TypeInner) -> bool {
    matches!(
        inner,
        TypeInner::Vector {
            scalar: Scalar {
                kind: ScalarKind::Bool,
                ..
            },
            ..
        }
    )
}

pub(crate) fn count_expression_uses(
    module: &Module,
    func: &Function,
    func_info: &FunctionInfo,
    supports_uint: bool,
    supports_isnan_isinf: bool,
) -> HashMap<Handle<Expression>, u32> {
    let mut counts: HashMap<Handle<Expression>, u32> = HashMap::new();
    let mut bump = |h: Handle<Expression>| {
        *counts.entry(h).or_insert(0) += 1;
    };

    for (_, expr) in func.expressions.iter() {
        for_each_expr_child(expr, &mut bump);

        // Extra bumps force multi-use operands of lowered multi-reference forms to bake once so
        // complex/side-effecting subexpressions are never evaluated multiple times.
        match expr {
            Expression::Binary {
                op: BinaryOperator::Modulo,
                left,
                right,
            } if is_float_type(resolve_ty(module, &func_info[*left].ty))
                || is_float_type(resolve_ty(module, &func_info[*right].ty)) =>
            {
                bump(*left);
                bump(*right);
            }
            Expression::Binary {
                op: BinaryOperator::And | BinaryOperator::InclusiveOr,
                left,
                right,
            } if is_bool_vec_type(resolve_ty(module, &func_info[*left].ty)) => {
                bump(*left);
                bump(*right);
            }
            Expression::Select {
                condition,
                accept,
                reject,
            } if matches!(
                resolve_ty(module, &func_info[*condition].ty),
                TypeInner::Vector { .. }
            ) =>
            {
                bump(*condition);
                bump(*accept);
                bump(*reject);
            }
            Expression::Math {
                fun:
                    MathFunction::Trunc
                    | MathFunction::Sinh
                    | MathFunction::Cosh
                    | MathFunction::Tanh
                    | MathFunction::Asinh
                    | MathFunction::Acosh
                    | MathFunction::Atanh,
                arg,
                ..
            } if !supports_uint => {
                bump(*arg);
            }
            Expression::Relational {
                fun: RelationalFunction::IsNan,
                argument,
            } if !supports_isnan_isinf => {
                bump(*argument);
            }
            _ => {}
        }
    }

    for (_, lv) in func.local_variables.iter() {
        if let Some(init) = lv.init {
            bump(init);
        }
    }
    for_each_stmt_expr(&func.body, &mut |h, _| bump(h));
    counts
}

pub(crate) fn for_each_expr_child(expr: &Expression, f: &mut impl FnMut(Handle<Expression>)) {
    match expr {
        Expression::Compose { components, .. } => {
            for &c in components {
                f(c);
            }
        }
        Expression::Access { base, index } => {
            f(*base);
            f(*index);
        }
        Expression::AccessIndex { base, .. } => f(*base),
        Expression::Splat { value, .. } => f(*value),
        Expression::Swizzle { vector, .. } => f(*vector),
        Expression::Load { pointer } => f(*pointer),
        Expression::Unary { expr, .. } => f(*expr),
        Expression::Binary { left, right, .. } => {
            f(*left);
            f(*right);
        }
        Expression::Select {
            condition,
            accept,
            reject,
        } => {
            f(*condition);
            f(*accept);
            f(*reject);
        }
        Expression::Relational { argument, .. } => f(*argument),
        Expression::Math {
            arg,
            arg1,
            arg2,
            arg3,
            ..
        } => {
            f(*arg);
            if let Some(a) = arg1 {
                f(*a);
            }
            if let Some(a) = arg2 {
                f(*a);
            }
            if let Some(a) = arg3 {
                f(*a);
            }
        }
        Expression::As { expr, .. } | Expression::Bitcast { expr, .. } => f(*expr),
        _ => {}
    }
}

pub(crate) fn for_each_stmt_expr(block: &Block, f: &mut impl FnMut(Handle<Expression>, bool)) {
    for stmt in block.iter() {
        match stmt {
            Statement::Block(b) => for_each_stmt_expr(b, f),
            Statement::If {
                condition,
                accept,
                reject,
            } => {
                f(*condition, false);
                for_each_stmt_expr(accept, f);
                for_each_stmt_expr(reject, f);
            }
            Statement::Switch { selector, cases } => {
                f(*selector, false);
                for c in cases {
                    for_each_stmt_expr(&c.body, f);
                }
            }
            Statement::Loop {
                body,
                continuing,
                break_if,
            } => {
                for_each_stmt_expr(body, f);
                for_each_stmt_expr(continuing, f);
                if let Some(b) = break_if {
                    f(*b, false);
                }
            }
            Statement::Return { value: Some(v) } => f(*v, true),
            Statement::Store { pointer, value } => {
                f(*pointer, false);
                f(*value, false);
            }
            Statement::Call { arguments, .. } => {
                for &a in arguments {
                    f(a, false);
                }
            }
            _ => {}
        }
    }
}
