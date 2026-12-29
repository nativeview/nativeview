//! Statement and control-flow peepholes (`if`, `switch`, loops, returns, labels).

use std::collections::HashSet;

use super::super::*;
use super::expr::{simplify_cond, simplify_expr};

pub(super) fn simplify_stmts(
    stmts: &mut Vec<Stmt>,
    enclosing_loop_label: Option<&str>,
    locals: &HashSet<String>,
) {
    let mut out: Vec<Stmt> = Vec::with_capacity(stmts.len());
    for mut s in stmts.drain(..) {
        simplify_one(&mut s, locals);
        match s {
            Stmt::If(Expr::Bool(true), then_, _) if !has_lexical_decl(&then_) => {
                out.extend(then_);
                continue;
            }
            Stmt::If(Expr::Bool(false), _, Some(els)) if !has_lexical_decl(&els) => {
                out.extend(els);
                continue;
            }
            Stmt::If(Expr::Bool(false), _, None) => continue,
            Stmt::If(test, then_, None) if then_.is_empty() => {
                if !super::super::fold::is_effect_free(&test) {
                    out.push(Stmt::Expr(test));
                }
                continue;
            }
            Stmt::If(test, then_, Some(els))
                if ends_with_exit(&then_) && !has_lexical_decl(&els) =>
            {
                out.push(Stmt::If(test, then_, None));
                out.extend(els);
                continue;
            }
            Stmt::Block(inner) if !has_lexical_decl(&inner) => {
                out.extend(inner);
                continue;
            }
            Stmt::LoopForever(label, mut body)
                if matches!(
                    body.as_slice(),
                    [Stmt::If(_, then_, Some(els))]
                        if ends_with_fn_exit(els)
                            && !has_lexical_decl(els)
                            && !stmts_have_ctrl(then_, label.as_deref(), false, false, false)
                            && !stmts_have_ctrl(els, label.as_deref(), true, false, false)
                ) =>
            {
                if let Some(Stmt::If(cond, then_, Some(els))) = body.pop() {
                    let w = Stmt::While(cond, then_);
                    let loop_stmt = match label {
                        Some(l) if stmt_uses_label(&w, &l) => Stmt::Labeled(l, Box::new(w)),
                        _ => w,
                    };
                    out.push(loop_stmt);
                    out.extend(els);
                    continue;
                }
                out.push(Stmt::LoopForever(label, body));
            }
            other => out.push(other),
        }
    }

    if let Some(exit_pos) = out.iter().position(is_unconditional_exit)
        && !out[exit_pos + 1..].iter().any(|s| matches!(s, Stmt::FunctionDecl { .. }))
    {
        out.truncate(exit_pos + 1);
    }

    let mut folded: Vec<Stmt> = Vec::with_capacity(out.len());
    for s in out {
        if let Stmt::Return(Some(Expr::Ident(ref ret_name))) = s {
            if locals.contains(ret_name)
                && let Some(Stmt::Expr(Expr::Assign(lhs, _))) = folded.last()
                && matches!(&**lhs, Expr::Ident(id) if id == ret_name)
                && let Some(Stmt::Expr(Expr::Assign(_, rhs))) = folded.pop()
            {
                folded.push(Stmt::Return(Some(*rhs)));
                continue;
            }
            if let Some(Stmt::If(_, then_, Some(els))) = folded.last()
                && (tail_consumes_return(then_, ret_name, locals)
                    || tail_consumes_return(els, ret_name, locals))
                && let Some(Stmt::If(test, mut then_, Some(mut els))) = folded.pop()
            {
                if !ends_with_exit(&then_) {
                    then_.push(Stmt::Return(Some(Expr::Ident(ret_name.clone()))));
                }
                if !ends_with_exit(&els) {
                    els.push(Stmt::Return(Some(Expr::Ident(ret_name.clone()))));
                }
                let mut rebuilt = Stmt::If(test, then_, Some(els));
                simplify_one(&mut rebuilt, locals);
                let can_unwrap = matches!(
                    &rebuilt,
                    Stmt::If(_, th, Some(el)) if ends_with_exit(th) && !has_lexical_decl(el)
                );
                if can_unwrap && let Stmt::If(t, th, Some(el)) = rebuilt {
                    folded.push(Stmt::If(t, th, None));
                    folded.extend(el);
                } else {
                    folded.push(rebuilt);
                }
                continue;
            }
            if let Some(Stmt::Switch(_, cases)) = folded.last()
                && switch_has_default(cases)
                && !cases.iter().any(|c| has_lexical_decl(&c.body))
                && switch_benefits_from_return_push(cases, ret_name, locals)
                && let Some(Stmt::Switch(disc, mut cases)) = folded.pop()
            {
                push_return_into_switch(&mut cases, ret_name, locals);
                folded.push(Stmt::Switch(disc, cases));
                continue;
            }
        }
        if let Stmt::Return(Some(e2)) = s {
            if let Some(Stmt::If(_, then_, None)) = folded.last()
                && matches!(then_.as_slice(), [Stmt::Return(Some(_))])
                && let Some(Stmt::If(cond, mut then_, None)) = folded.pop()
                && let Some(Stmt::Return(Some(e1))) = then_.pop()
            {
                let mut ternary = Expr::Cond(Box::new(cond), Box::new(e1), Box::new(e2));
                simplify_expr(&mut ternary);
                folded.push(Stmt::Return(Some(ternary)));
                continue;
            }
            folded.push(Stmt::Return(Some(e2)));
            continue;
        }
        folded.push(s);
    }

    if let Some(loop_lbl) = enclosing_loop_label {
        trim_trailing_continue(&mut folded, loop_lbl);
    }

    *stmts = folded;
}

fn simplify_one(s: &mut Stmt, locals: &HashSet<String>) {
    match s {
        Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Const(_, e) => simplify_expr(e),
        Stmt::Let(_, Some(e)) => simplify_expr(e),
        Stmt::Lets(decls) => {
            for (_, init) in decls {
                if let Some(e) = init {
                    simplify_expr(e);
                }
            }
        }
        Stmt::Return(Some(e)) => {
            simplify_expr(e);
            if matches!(e, Expr::Undefined) {
                *s = Stmt::Return(None);
            }
        }
        Stmt::If(test, then_, els) => {
            simplify_cond(test);
            simplify_stmts(then_, None, locals);
            if let Some(e) = els {
                simplify_stmts(e, None, locals);
                if e.is_empty() {
                    *els = None;
                }
            }
            if then_.is_empty()
                && let Some(e) = els.take()
            {
                let mut neg_test = not(std::mem::replace(test, Expr::Bool(false)));
                simplify_cond(&mut neg_test);
                *test = neg_test;
                *then_ = e;
            }
            if let (Expr::Unary(UnOp::Not, _), Some(e)) = (&*test, els.as_mut())
                && !matches!(e.as_slice(), [Stmt::If(..)])
                && let Expr::Unary(UnOp::Not, inner) = std::mem::replace(test, Expr::Bool(false))
            {
                let mut next_test = *inner;
                simplify_cond(&mut next_test);
                *test = next_test;
                std::mem::swap(then_, e);
            }
            if els.is_none()
                && matches!(then_.as_slice(), [Stmt::If(_, _, None)])
                && let Some(Stmt::If(b, inner_then, None)) = then_.pop()
            {
                let a = std::mem::replace(test, Expr::Bool(false));
                let mut combined = binary(BinOp::And, a, b);
                simplify_cond(&mut combined);
                *test = combined;
                *then_ = inner_then;
            }
            if let Some(e) = els
                && let [Stmt::Expr(Expr::Assign(lhs1, _))] = then_.as_slice()
                && let [Stmt::Expr(Expr::Assign(lhs2, _))] = e.as_slice()
                && let (Expr::Ident(n1), Expr::Ident(n2)) = (&**lhs1, &**lhs2)
                && n1 == n2
            {
                let target = Expr::Ident(n1.clone());
                let cond_expr = std::mem::replace(test, Expr::Bool(false));
                if let (
                    Some(Stmt::Expr(Expr::Assign(_, e1))),
                    Some(Stmt::Expr(Expr::Assign(_, e2))),
                ) = (then_.pop(), e.pop())
                {
                    let mut ternary = Expr::Cond(Box::new(cond_expr), e1, e2);
                    simplify_expr(&mut ternary);
                    *s = Stmt::Expr(Expr::Assign(Box::new(target), Box::new(ternary)));
                    return;
                }
            }
            if let Some(e) = els
                && matches!(then_.as_slice(), [Stmt::Return(Some(_))])
                && matches!(e.as_slice(), [Stmt::Return(Some(_))])
            {
                let cond_expr = std::mem::replace(test, Expr::Bool(false));
                if let (Some(Stmt::Return(Some(e1))), Some(Stmt::Return(Some(e2)))) =
                    (then_.pop(), e.pop())
                {
                    let mut ternary = Expr::Cond(Box::new(cond_expr), Box::new(e1), Box::new(e2));
                    simplify_expr(&mut ternary);
                    *s = Stmt::Return(Some(ternary));
                }
            }
        }
        Stmt::Switch(disc, cases) => {
            simplify_expr(disc);
            for c in cases.iter_mut() {
                for t in &mut c.tests {
                    simplify_expr(t);
                }
                simplify_stmts(&mut c.body, None, locals);
            }
            if let Some(last) = cases.last_mut()
                && matches!(last.body.last(), Some(Stmt::Break(None)))
            {
                last.body.pop();
            }
        }
        Stmt::While(test, body) => {
            simplify_cond(test);
            simplify_stmts(body, Some(""), locals);
        }
        Stmt::LoopForever(label, body) => {
            let lbl_key = label.as_deref().unwrap_or("");
            simplify_stmts(body, Some(lbl_key), locals);
            if let [Stmt::If(_, _, Some(els))] = body.as_slice()
                && is_self_break(els, label.as_deref())
                && let Some(Stmt::If(cond, then_, Some(_))) = body.pop()
            {
                let lbl = label.take();
                let w = Stmt::While(cond, then_);
                *s = match lbl {
                    Some(l) if stmt_uses_label(&w, &l) => Stmt::Labeled(l, Box::new(w)),
                    _ => w,
                };
                return;
            }
            if let Some(Stmt::If(_, then_, els)) = body.first()
                && is_self_break(then_, label.as_deref())
                && !els.as_ref().is_some_and(|e| has_lexical_decl(e))
                && (els.is_some() || body.len() > 1)
            {
                let first = body.remove(0);
                if let Stmt::If(cond, _, els) = first {
                    let mut neg_cond = not(cond);
                    simplify_cond(&mut neg_cond);
                    let mut new_body = els.unwrap_or_default();
                    new_body.append(body);
                    let lbl = label.take();
                    let w = Stmt::While(neg_cond, new_body);
                    *s = match lbl {
                        Some(l) if stmt_uses_label(&w, &l) => Stmt::Labeled(l, Box::new(w)),
                        _ => w,
                    };
                    return;
                }
            }
            if let Some(l) = label.as_deref()
                && !stmts_use_label(body, l)
            {
                *label = None;
            }
        }
        Stmt::Labeled(label, inner) => {
            if let Stmt::While(test, body) = &mut **inner {
                simplify_cond(test);
                simplify_stmts(body, Some(label.as_str()), locals);
            } else {
                simplify_one(inner, locals);
            }
            if !stmt_uses_label(inner, label) {
                let unwrapped = std::mem::replace(&mut **inner, Stmt::Block(Vec::new()));
                *s = unwrapped;
            }
        }
        Stmt::Block(body) => simplify_stmts(body, None, locals),
        Stmt::FunctionDecl { body, .. } => simplify_stmts(body, None, &HashSet::new()),
        _ => {}
    }
}

fn is_self_break(stmts: &[Stmt], loop_label: Option<&str>) -> bool {
    match stmts {
        [Stmt::Break(None)] => true,
        [Stmt::Break(Some(l))] => loop_label == Some(l.as_str()),
        _ => false,
    }
}

fn trim_trailing_continue(stmts: &mut Vec<Stmt>, loop_lbl: &str) {
    let matches_loop = |s: &Stmt| match s {
        Stmt::Continue(None) => true,
        Stmt::Continue(Some(l)) => !loop_lbl.is_empty() && l == loop_lbl,
        _ => false,
    };
    while stmts.last().is_some_and(matches_loop) {
        stmts.pop();
    }
    if let Some(Stmt::If(test, then_, els)) = stmts.last_mut() {
        trim_trailing_continue(then_, loop_lbl);
        if let Some(e) = els {
            trim_trailing_continue(e, loop_lbl);
            if e.is_empty() {
                *els = None;
            }
        }
        if then_.is_empty() && els.is_none() && super::super::fold::is_effect_free(test) {
            stmts.pop();
        }
    }
}

fn switch_has_default(cases: &[SwitchCase]) -> bool {
    cases.last().is_some_and(|c| c.tests.is_empty())
}

fn tail_consumes_return(stmts: &[Stmt], ret_name: &str, locals: &HashSet<String>) -> bool {
    if ends_with_exit(stmts) {
        return true;
    }
    match stmts.last() {
        Some(Stmt::Expr(Expr::Assign(lhs, _))) => {
            locals.contains(ret_name) && matches!(&**lhs, Expr::Ident(id) if id == ret_name)
        }
        Some(Stmt::If(_, then_, Some(els))) => {
            tail_consumes_return(then_, ret_name, locals)
                && tail_consumes_return(els, ret_name, locals)
        }
        Some(Stmt::Switch(_, cases)) => {
            switch_has_default(cases) && switch_benefits_from_return_push(cases, ret_name, locals)
        }
        _ => false,
    }
}

fn switch_benefits_from_return_push(
    cases: &[SwitchCase],
    ret_name: &str,
    locals: &HashSet<String>,
) -> bool {
    let mut delta: isize = -9; // eliminates trailing `;return <ret>`
    let len = cases.len();
    for (idx, case) in cases.iter().enumerate() {
        count_switch_break_delta(&case.body, ret_name, locals, &mut delta);
        if idx + 1 == len && !ends_with_exit(&case.body) {
            delta += if tail_consumes_return(&case.body, ret_name, locals) { 5 } else { 9 };
        }
    }
    delta <= 0
}

fn count_switch_break_delta(
    stmts: &[Stmt],
    ret_name: &str,
    locals: &HashSet<String>,
    delta: &mut isize,
) {
    for (i, s) in stmts.iter().enumerate() {
        match s {
            Stmt::Break(None) => {
                let folds_assign = locals.contains(ret_name)
                    && i > 0
                    && matches!(
                        &stmts[i - 1],
                        Stmt::Expr(Expr::Assign(lhs, _))
                            if matches!(&**lhs, Expr::Ident(id) if id == ret_name)
                    );
                *delta += if folds_assign { -1 } else { 3 };
            }
            Stmt::Block(b) => count_switch_break_delta(b, ret_name, locals, delta),
            Stmt::If(_, then_, els) => {
                count_switch_break_delta(then_, ret_name, locals, delta);
                if let Some(e) = els {
                    count_switch_break_delta(e, ret_name, locals, delta);
                }
            }
            Stmt::Labeled(_, inner) => {
                count_switch_break_delta(std::slice::from_ref(inner), ret_name, locals, delta);
            }
            Stmt::While(..) | Stmt::LoopForever(..) | Stmt::Switch(..) => {}
            _ => {}
        }
    }
}

fn push_return_into_switch(cases: &mut [SwitchCase], ret_name: &str, locals: &HashSet<String>) {
    let len = cases.len();
    for (idx, case) in cases.iter_mut().enumerate() {
        replace_switch_breaks(&mut case.body, ret_name);
        if idx + 1 == len && !ends_with_exit(&case.body) {
            case.body.push(Stmt::Return(Some(Expr::Ident(ret_name.to_owned()))));
        }
        simplify_stmts(&mut case.body, None, locals);
    }
}

fn replace_switch_breaks(stmts: &mut [Stmt], ret_name: &str) {
    for s in stmts {
        match s {
            Stmt::Break(None) => *s = Stmt::Return(Some(Expr::Ident(ret_name.to_owned()))),
            Stmt::Block(b) => replace_switch_breaks(b, ret_name),
            Stmt::If(_, then_, els) => {
                replace_switch_breaks(then_, ret_name);
                if let Some(e) = els {
                    replace_switch_breaks(e, ret_name);
                }
            }
            Stmt::Labeled(_, inner) => replace_switch_breaks(std::slice::from_mut(inner), ret_name),
            Stmt::While(..) | Stmt::LoopForever(..) | Stmt::Switch(..) => {}
            _ => {}
        }
    }
}

fn has_lexical_decl(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| {
        matches!(s, Stmt::Let(..) | Stmt::Lets(_) | Stmt::Const(..) | Stmt::FunctionDecl { .. })
    })
}

fn is_unconditional_exit(s: &Stmt) -> bool {
    match s {
        Stmt::Return(_) | Stmt::Throw(_) | Stmt::Break(_) | Stmt::Continue(_) => true,
        other if is_trap(other) => true,
        Stmt::If(_, then_, Some(els)) => ends_with_exit(then_) && ends_with_exit(els),
        Stmt::Block(b) => ends_with_exit(b),
        _ => false,
    }
}

fn ends_with_exit(stmts: &[Stmt]) -> bool {
    stmts.last().is_some_and(is_unconditional_exit)
}

fn is_fn_exit(s: &Stmt) -> bool {
    match s {
        Stmt::Return(_) | Stmt::Throw(_) => true,
        other if is_trap(other) => true,
        Stmt::If(_, then_, Some(els)) => ends_with_fn_exit(then_) && ends_with_fn_exit(els),
        Stmt::Block(b) => ends_with_fn_exit(b),
        _ => false,
    }
}

fn ends_with_fn_exit(stmts: &[Stmt]) -> bool {
    stmts.last().is_some_and(is_fn_exit)
}

fn stmts_have_ctrl(
    stmts: &[Stmt],
    loop_label: Option<&str>,
    include_continue: bool,
    in_inner_break: bool,
    in_inner_loop: bool,
) -> bool {
    stmts.iter().any(|s| {
        stmt_has_ctrl(s, loop_label, include_continue, in_inner_break, in_inner_loop)
    })
}

fn stmt_has_ctrl(
    s: &Stmt,
    loop_label: Option<&str>,
    include_continue: bool,
    in_inner_break: bool,
    in_inner_loop: bool,
) -> bool {
    match s {
        Stmt::Break(None) => !in_inner_break,
        Stmt::Break(Some(l)) => loop_label == Some(l.as_str()),
        Stmt::Continue(None) => include_continue && !in_inner_loop,
        Stmt::Continue(Some(l)) => include_continue && loop_label == Some(l.as_str()),
        Stmt::Block(b) => {
            stmts_have_ctrl(b, loop_label, include_continue, in_inner_break, in_inner_loop)
        }
        Stmt::If(_, t, e) => {
            stmts_have_ctrl(t, loop_label, include_continue, in_inner_break, in_inner_loop)
                || e.as_ref().is_some_and(|el| {
                    stmts_have_ctrl(
                        el,
                        loop_label,
                        include_continue,
                        in_inner_break,
                        in_inner_loop,
                    )
                })
        }
        Stmt::Labeled(_, inner) => {
            stmt_has_ctrl(inner, loop_label, include_continue, in_inner_break, in_inner_loop)
        }
        Stmt::While(_, b) | Stmt::LoopForever(_, b) => {
            stmts_have_ctrl(b, loop_label, include_continue, true, true)
        }
        Stmt::Switch(_, cases) => cases
            .iter()
            .any(|c| stmts_have_ctrl(&c.body, loop_label, include_continue, true, in_inner_loop)),
        _ => false,
    }
}

pub(crate) fn stmts_use_label(stmts: &[Stmt], label: &str) -> bool {
    stmts.iter().any(|s| stmt_uses_label(s, label))
}

fn stmt_uses_label(s: &Stmt, label: &str) -> bool {
    match s {
        Stmt::Break(Some(l)) | Stmt::Continue(Some(l)) => l == label,
        Stmt::Block(body) | Stmt::While(_, body) | Stmt::LoopForever(_, body) => {
            stmts_use_label(body, label)
        }
        Stmt::Labeled(_, inner) => stmt_uses_label(inner, label),
        Stmt::If(_, then_, els) => {
            stmts_use_label(then_, label) || els.as_ref().is_some_and(|e| stmts_use_label(e, label))
        }
        Stmt::Switch(_, cases) => cases.iter().any(|c| stmts_use_label(&c.body, label)),
        _ => false,
    }
}

/// Lower small, non-fallthrough switches after local renaming. The scratch name is fresh
/// throughout the function, including free variables and captures. A block-local declaration
/// keeps nested decisions independent and snapshots even a getter or a call exactly once.
pub(crate) fn compact_switch(stmt: &mut Stmt, scratch: &str, repeatable_ident: bool) {
    let Stmt::Switch(disc, cases) = stmt else { return };
    let Some((fallback, arms)) = cases.split_last() else { return };
    if !fallback.tests.is_empty()
        || !matches!(arms.len(), 1 | 2)
        || arms.iter().any(|c| c.tests.len() != 1 || !ends_with_exit(&c.body))
        || cases.iter().any(|c| {
            let body = arm_body(&c.body);
            has_lexical_decl(body) || stmts_have_ctrl(body, None, false, false, false)
        })
    {
        return;
    }

    // Hybrid enum tags often materialize a boolean as `predicate ? 0 : 1` for MIR.
    // Both arms are known here. Keep the predicate in its original truthiness context.
    if let [first, second] = arms
        && let Expr::Cond(test, yes, no) = disc
        && let (Expr::Num(x), Expr::Num(y)) = (&**yes, &**no)
        && let ([Expr::Num(a)], [Expr::Num(b)]) = (&first.tests[..], &second.tests[..])
        && x.is_finite() && y.is_finite() && a != b
        && ((x == a && y == b) || (x == b && y == a))
    {
        let (yes, no) = if x == a { (first, second) } else { (second, first) };
        let yes = arm_body(&yes.body).to_vec();
        let no = arm_body(&no.body).to_vec();
        *stmt = match (yes.is_empty(), no.is_empty()) {
            (false, false) => if_else(*test.clone(), yes, no),
            (false, true) => if_(*test.clone(), yes),
            (true, false) => if_(not(*test.clone()), no),
            (true, true) => if_(*test.clone(), Vec::new()),
        };
        return;
    }

    // Only the final unlabeled break targets the removed switch. Preserve labeled exits,
    // loop continues and breaks belonging to inner loops/switches. A default is still
    // necessary even for a two-variant enum (NaN, wrong numeric domain, invalid tag).
    let mut result = Vec::new();
    // Free names may invoke global getters. Only repeat a known local across literal
    // tests, since an effectful case could reassign even that local.
    let repeatable = repeatable_ident && matches!(disc, Expr::Ident(_))
        && arms.iter().all(|arm| matches!(arm.tests[0],
            Expr::Num(_) | Expr::BigInt(_) | Expr::Str(_) | Expr::Bool(_)
            | Expr::Undefined | Expr::Null
        ));
    let value = if arms.len() == 1 || repeatable {
        disc.clone()
    } else {
        result.push(let_(scratch, disc.clone()));
        id(scratch)
    };
    let mut tail = arm_body(&fallback.body).to_vec();
    for arm in arms.iter().rev() {
        let body = arm_body(&arm.body).to_vec();
        let exits = ends_with_exit(&body);
        let inverted = body.is_empty() || (!exits && ends_with_exit(&tail));
        let test = binary(
            if inverted { BinOp::StrictNe } else { BinOp::StrictEq },
            value.clone(),
            arm.tests[0].clone(),
        );
        let (yes, no) = if inverted { (tail, body) } else { (body, tail) };
        if no.is_empty() || ends_with_exit(&yes) {
            tail = vec![if_(test, yes)];
            tail.extend(no);
        } else {
            tail = vec![if_else(test, yes, no)];
        }
    }
    result.extend(tail);
    let next = Stmt::Block(result);
    // Compare the actual compact spellings, including any needed braces and scratch.
    if stmt_to_string_styled(&next, Style::Compact).len()
        < stmt_to_string_styled(stmt, Style::Compact).len()
    {
        *stmt = next;
    }
}

fn arm_body(body: &[Stmt]) -> &[Stmt] {
    body.strip_suffix(&[Stmt::Break(None)]).unwrap_or(body)
}
