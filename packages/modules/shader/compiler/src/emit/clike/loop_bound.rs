//! Static trip-count bound inference for C-like loop lowering (`SkSL`/AGSL and `GLSL ES 3.00`).
//!
//! Android AGSL (`RuntimeShader`, `SkSL::Analysis::CheckProgramUnrolledSize`) multiplies a `for`
//! loop's static upper bound by the AST complexity of its body and transitively called functions,
//! rejecting shaders whose unrolled count exceeds Skia's program size budget (`100,000`). Emitting
//! the exact static trip count of bounded WGSL `for` loops (falling back to [`MAX_LOOP_BOUND`]
//! whenever a bound cannot be proven soundly) keeps raymarching and multi-tap WESL shaders well
//! under AGSL's limit without altering semantics.

use naga::{
    BinaryOperator, Block, Expression, Function, Handle, Literal, LocalVariable, Module,
    ScalarKind, Statement, TypeInner, UnaryOperator,
};

/// Conservative fallback iteration cap for loops without a statically provable tighter bound.
pub(crate) const MAX_LOOP_BOUND: i32 = 4096;

/// Returns a sound upper bound in `0..=MAX_LOOP_BOUND` on the number of iterations `body` can
/// execute for a Naga `Statement::Loop`. Falls back to [`MAX_LOOP_BOUND`] whenever any premise
/// cannot be proven statically.
pub(crate) fn infer_static_loop_bound(
    module: &Module,
    func: &Function,
    prev_stmts: &[Statement],
    body: &Block,
    continuing: &Block,
    in_outer_loop: bool,
) -> i32 {
    let Some((var_h, op, limit)) = extract_leading_guard(module, func, body) else {
        return MAX_LOOP_BOUND;
    };
    let Some(is_u32) = local_int_signedness(module, func, var_h) else {
        return MAX_LOOP_BOUND;
    };
    if block_mutates_or_aliases_local(func, body, var_h, std::ptr::null()) {
        return MAX_LOOP_BOUND;
    }
    let Some(step) = extract_continuing_step(module, func, body, continuing, var_h) else {
        return MAX_LOOP_BOUND;
    };
    let Some(init) = infer_loop_var_init(module, func, prev_stmts, continuing, var_h, in_outer_loop)
    else {
        return MAX_LOOP_BOUND;
    };
    compute_exact_trips(init, limit, step, op, is_u32).unwrap_or(MAX_LOOP_BOUND)
}

fn local_int_signedness(
    module: &Module,
    func: &Function,
    var_h: Handle<LocalVariable>,
) -> Option<bool> {
    let ty = &module.types[func.local_variables[var_h].ty].inner;
    match ty {
        TypeInner::Scalar(s) if s.width == 4 && s.kind == ScalarKind::Sint => Some(false),
        TypeInner::Scalar(s) if s.width == 4 && s.kind == ScalarKind::Uint => Some(true),
        _ => None,
    }
}

fn extract_leading_guard(
    module: &Module,
    func: &Function,
    body: &Block,
) -> Option<(Handle<LocalVariable>, BinaryOperator, i64)> {
    let mut first_idx = None;
    for (idx, s) in body.iter().enumerate() {
        if !matches!(s, Statement::Emit(_)) {
            first_idx = Some(idx);
            break;
        }
    }
    let first_idx = first_idx?;
    let Statement::If {
        condition,
        accept,
        reject,
    } = &body[first_idx]
    else {
        return None;
    };
    let mut continue_when_true = if is_empty_exec(accept) && is_single_break(reject) {
        true
    } else if is_empty_exec(reject) && is_single_break(accept) {
        false
    } else {
        return None;
    };

    let mut cond_h = *condition;
    while let Expression::Unary {
        op: UnaryOperator::LogicalNot,
        expr,
    } = func.expressions[cond_h]
    {
        continue_when_true = !continue_when_true;
        cond_h = expr;
    }

    let Expression::Binary { op, left, right } = func.expressions[cond_h] else {
        return None;
    };
    let leading_emits = &body[..first_idx];
    let (var_h, load_h, mut norm_op, limit) = if let Some(v) = load_local_var(func, left) {
        let lim = eval_const_int_func(module, func, right, 0)?;
        (v, left, op, lim)
    } else if let Some(v) = load_local_var(func, right) {
        let lim = eval_const_int_func(module, func, left, 0)?;
        (v, right, swap_cmp(op)?, lim)
    } else {
        return None;
    };
    // Require the induction-variable `Load` to be emitted inside this loop iteration before the
    // guard `If`; a `Load` hoisted outside the loop would read a stale snapshot every iteration.
    if !emitted_in_stmts(leading_emits, load_h) {
        return None;
    }
    if !continue_when_true {
        norm_op = negate_cmp(norm_op)?;
    }
    match norm_op {
        BinaryOperator::Less
        | BinaryOperator::LessEqual
        | BinaryOperator::Greater
        | BinaryOperator::GreaterEqual
        | BinaryOperator::NotEqual => Some((var_h, norm_op, limit)),
        _ => None,
    }
}

fn extract_continuing_step(
    module: &Module,
    func: &Function,
    body: &Block,
    continuing: &Block,
    var_h: Handle<LocalVariable>,
) -> Option<i64> {
    let mut step: Option<i64> = None;
    for (idx, stmt) in continuing.iter().enumerate() {
        match stmt {
            Statement::Emit(_) => {}
            Statement::Store { pointer, value } => {
                if expr_references_local_ptr(func, *pointer, var_h) {
                    if !matches!(func.expressions[*pointer], Expression::LocalVariable(v) if v == var_h)
                    {
                        return None;
                    }
                    if step.is_some() {
                        return None;
                    }
                    let (load_h, delta) = extract_linear_step(module, func, *value, var_h)?;
                    // Require the step `Load` to be emitted inside this loop iteration (either in
                    // `continuing` before this `Store` or unconditionally in `body`, which is
                    // already proven not to mutate `var_h`), never hoisted before the loop.
                    if !emitted_in_stmts(&continuing[..idx], load_h)
                        && !emitted_in_stmts(body, load_h)
                    {
                        return None;
                    }
                    step = Some(delta);
                }
            }
            _ => return None,
        }
    }
    step.filter(|&s| s != 0)
}

fn extract_linear_step(
    module: &Module,
    func: &Function,
    value: Handle<Expression>,
    var_h: Handle<LocalVariable>,
) -> Option<(Handle<Expression>, i64)> {
    let Expression::Binary { op, left, right } = func.expressions[value] else {
        return None;
    };
    match op {
        BinaryOperator::Add => {
            if load_local_var(func, left) == Some(var_h) {
                Some((left, eval_const_int_func(module, func, right, 0)?))
            } else if load_local_var(func, right) == Some(var_h) {
                Some((right, eval_const_int_func(module, func, left, 0)?))
            } else {
                None
            }
        }
        BinaryOperator::Subtract if load_local_var(func, left) == Some(var_h) => {
            Some((left, eval_const_int_func(module, func, right, 0)?.checked_neg()?))
        }
        _ => None,
    }
}

fn emitted_in_stmts(stmts: &[Statement], target: Handle<Expression>) -> bool {
    stmts.iter().any(|s| match s {
        Statement::Emit(range) => range.clone().any(|h| h == target),
        _ => false,
    })
}

fn infer_loop_var_init(
    module: &Module,
    func: &Function,
    prev_stmts: &[Statement],
    continuing: &Block,
    var_h: Handle<LocalVariable>,
    in_outer_loop: bool,
) -> Option<i64> {
    // 1. Direct preceding constant store in the same block (covers nested loops and reused vars).
    for stmt in prev_stmts.iter().rev() {
        match stmt {
            Statement::Emit(_) => {}
            Statement::Store { pointer, value } => {
                if expr_references_local_ptr(func, *pointer, var_h) {
                    if matches!(func.expressions[*pointer], Expression::LocalVariable(v) if v == var_h)
                    {
                        return eval_const_int_func(module, func, *value, 0);
                    }
                    return None;
                }
            }
            _ => break,
        }
    }

    // 2. Function-entry `LocalVariable.init` when the loop is not nested inside an outer loop
    //    and `var_h` is never written or aliased anywhere in the function outside `continuing`.
    if in_outer_loop {
        return None;
    }
    if block_mutates_or_aliases_local(func, &func.body, var_h, std::ptr::from_ref(continuing)) {
        return None;
    }
    match func.local_variables[var_h].init {
        Some(init_h) => eval_const_int_func(module, func, init_h, 0),
        None => Some(0),
    }
}

fn compute_exact_trips(
    init: i64,
    limit: i64,
    step: i64,
    op: BinaryOperator,
    is_u32: bool,
) -> Option<i32> {
    let init = i128::from(init);
    let limit = i128::from(limit);
    let step = i128::from(step);
    let (min_v, max_v): (i128, i128) = if is_u32 {
        (0, i128::from(u32::MAX))
    } else {
        (i128::from(i32::MIN), i128::from(i32::MAX))
    };
    if init < min_v || init > max_v || limit < min_v || limit > max_v {
        return None;
    }

    let trips = if step > 0 {
        let t = match op {
            BinaryOperator::Less => {
                if init >= limit {
                    0
                } else {
                    (limit - init + step - 1) / step
                }
            }
            BinaryOperator::LessEqual => {
                if init > limit {
                    0
                } else {
                    (limit - init + step) / step
                }
            }
            BinaryOperator::NotEqual if step == 1 && init <= limit => limit - init,
            _ => return None,
        };
        let end_v = init.checked_add(t.checked_mul(step)?)?;
        if end_v < min_v || end_v > max_v {
            return None;
        }
        t
    } else {
        let s = step.checked_neg()?;
        let t = match op {
            BinaryOperator::Greater => {
                if init <= limit {
                    0
                } else {
                    (init - limit + s - 1) / s
                }
            }
            BinaryOperator::GreaterEqual => {
                if init < limit {
                    0
                } else {
                    (init - limit + s) / s
                }
            }
            BinaryOperator::NotEqual if s == 1 && init >= limit => init - limit,
            _ => return None,
        };
        let end_v = init.checked_sub(t.checked_mul(s)?)?;
        if end_v < min_v || end_v > max_v {
            return None;
        }
        t
    };

    let clamped = trips.clamp(0, i128::from(MAX_LOOP_BOUND));
    i32::try_from(clamped).ok()
}

fn is_empty_exec(block: &Block) -> bool {
    block.iter().all(|s| matches!(s, Statement::Emit(_)))
}

fn is_single_break(block: &Block) -> bool {
    let mut saw_break = false;
    for s in block.iter() {
        match s {
            Statement::Emit(_) => {}
            Statement::Break if !saw_break => saw_break = true,
            _ => return false,
        }
    }
    saw_break
}

fn load_local_var(func: &Function, handle: Handle<Expression>) -> Option<Handle<LocalVariable>> {
    match func.expressions[handle] {
        Expression::Load { pointer } => match func.expressions[pointer] {
            Expression::LocalVariable(v) => Some(v),
            _ => None,
        },
        _ => None,
    }
}

fn swap_cmp(op: BinaryOperator) -> Option<BinaryOperator> {
    Some(match op {
        BinaryOperator::Less => BinaryOperator::Greater,
        BinaryOperator::LessEqual => BinaryOperator::GreaterEqual,
        BinaryOperator::Greater => BinaryOperator::Less,
        BinaryOperator::GreaterEqual => BinaryOperator::LessEqual,
        BinaryOperator::Equal => BinaryOperator::Equal,
        BinaryOperator::NotEqual => BinaryOperator::NotEqual,
        _ => return None,
    })
}

fn negate_cmp(op: BinaryOperator) -> Option<BinaryOperator> {
    Some(match op {
        BinaryOperator::Less => BinaryOperator::GreaterEqual,
        BinaryOperator::LessEqual => BinaryOperator::Greater,
        BinaryOperator::Greater => BinaryOperator::LessEqual,
        BinaryOperator::GreaterEqual => BinaryOperator::Less,
        BinaryOperator::Equal => BinaryOperator::NotEqual,
        BinaryOperator::NotEqual => BinaryOperator::Equal,
        _ => return None,
    })
}

fn eval_const_int_func(
    module: &Module,
    func: &Function,
    handle: Handle<Expression>,
    depth: u8,
) -> Option<i64> {
    if depth > 16 {
        return None;
    }
    match func.expressions[handle] {
        Expression::Literal(lit) => literal_as_i64(lit),
        Expression::ZeroValue(_) => Some(0),
        Expression::Constant(c) => {
            eval_const_int_global(module, module.constants[c].init, depth + 1)
        }
        Expression::Unary {
            op: UnaryOperator::Negate,
            expr,
        } => {
            let v = eval_const_int_func(module, func, expr, depth + 1)?;
            if v == i64::from(i32::MIN) || v > i64::from(i32::MAX) {
                return None;
            }
            v.checked_neg()
        }
        _ => None,
    }
}

fn eval_const_int_global(
    module: &Module,
    handle: Handle<Expression>,
    depth: u8,
) -> Option<i64> {
    if depth > 16 {
        return None;
    }
    match module.global_expressions[handle] {
        Expression::Literal(lit) => literal_as_i64(lit),
        Expression::ZeroValue(_) => Some(0),
        Expression::Constant(c) => {
            eval_const_int_global(module, module.constants[c].init, depth + 1)
        }
        Expression::Unary {
            op: UnaryOperator::Negate,
            expr,
        } => {
            let v = eval_const_int_global(module, expr, depth + 1)?;
            if v == i64::from(i32::MIN) || v > i64::from(i32::MAX) {
                return None;
            }
            v.checked_neg()
        }
        _ => None,
    }
}

fn literal_as_i64(lit: Literal) -> Option<i64> {
    match lit {
        Literal::I32(v) => Some(i64::from(v)),
        Literal::U32(v) => Some(i64::from(v)),
        Literal::AbstractInt(v) => Some(v),
        _ => None,
    }
}

fn expr_references_local_ptr(
    func: &Function,
    handle: Handle<Expression>,
    var_h: Handle<LocalVariable>,
) -> bool {
    match func.expressions[handle] {
        Expression::LocalVariable(v) => v == var_h,
        Expression::Access { base, .. } | Expression::AccessIndex { base, .. } => {
            expr_references_local_ptr(func, base, var_h)
        }
        _ => false,
    }
}

fn block_mutates_or_aliases_local(
    func: &Function,
    block: &Block,
    var_h: Handle<LocalVariable>,
    skip_block: *const Block,
) -> bool {
    if std::ptr::eq(block, skip_block) {
        return false;
    }
    for stmt in block.iter() {
        match stmt {
            Statement::Store { pointer, .. } => {
                if expr_references_local_ptr(func, *pointer, var_h) {
                    return true;
                }
            }
            Statement::Call { arguments, .. } => {
                if arguments
                    .iter()
                    .any(|&arg| expr_references_local_ptr(func, arg, var_h))
                {
                    return true;
                }
            }
            Statement::Block(b) => {
                if block_mutates_or_aliases_local(func, b, var_h, skip_block) {
                    return true;
                }
            }
            Statement::If { accept, reject, .. } => {
                if block_mutates_or_aliases_local(func, accept, var_h, skip_block)
                    || block_mutates_or_aliases_local(func, reject, var_h, skip_block)
                {
                    return true;
                }
            }
            Statement::Switch { cases, .. } => {
                if cases
                    .iter()
                    .any(|c| block_mutates_or_aliases_local(func, &c.body, var_h, skip_block))
                {
                    return true;
                }
            }
            Statement::Loop {
                body, continuing, ..
            } => {
                if block_mutates_or_aliases_local(func, body, var_h, skip_block)
                    || block_mutates_or_aliases_local(func, continuing, var_h, skip_block)
                {
                    return true;
                }
            }
            Statement::Emit(_)
            | Statement::Break
            | Statement::Continue
            | Statement::Return { .. }
            | Statement::Kill => {}
            _ => return true,
        }
    }
    false
}
