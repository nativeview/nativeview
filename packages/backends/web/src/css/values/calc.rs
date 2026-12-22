//! CSS serialization for [`CalcExprView`] RPN programs (`calc()`, `min()`, `max()`, `clamp()`).

use nativeview_abi::num::write_f32;
use nativeview_tables::tables::{CalcExprView, CalcOp};

use super::super::canonical_f32;

const MAX_STACK: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Prec {
    Atom,
    MulDiv,
    AddSub,
    Func,
}

#[inline]
fn fmt_unit(v: f32, suffix: &str) -> String {
    let mut s = String::with_capacity(12);
    write_f32(&mut s, canonical_f32(v));
    s.push_str(suffix);
    s
}

/// Formats a validated RPN [`CalcExprView`] as canonical CSS (`calc(...)`, `min(...)`, `max(...)`,
/// or `clamp(...)`) into `out`.
pub fn write_calc_expr(expr: CalcExprView<'_>, out: &mut String) {
    let mut stack: Vec<(String, Prec)> = Vec::with_capacity(8);
    for op in expr.iter() {
        match op {
            CalcOp::Px(v) => stack.push((fmt_unit(v, "px"), Prec::Atom)),
            CalcOp::Number(v) => stack.push((fmt_unit(v, ""), Prec::Atom)),
            CalcOp::Pct(v) => stack.push((fmt_unit(v, "%"), Prec::Atom)),
            CalcOp::Vw(v) => stack.push((fmt_unit(v, "vw"), Prec::Atom)),
            CalcOp::Vh(v) => stack.push((fmt_unit(v, "vh"), Prec::Atom)),
            CalcOp::Dvh(v) => stack.push((fmt_unit(v, "dvh"), Prec::Atom)),
            CalcOp::Svh(v) => stack.push((fmt_unit(v, "svh"), Prec::Atom)),
            CalcOp::Lvh(v) => stack.push((fmt_unit(v, "lvh"), Prec::Atom)),
            CalcOp::Vmin(v) => stack.push((fmt_unit(v, "vmin"), Prec::Atom)),
            CalcOp::Vmax(v) => stack.push((fmt_unit(v, "vmax"), Prec::Atom)),
            CalcOp::Cqw(v) => stack.push((fmt_unit(v, "cqw"), Prec::Atom)),
            CalcOp::Cqh(v) => stack.push((fmt_unit(v, "cqh"), Prec::Atom)),
            CalcOp::Cqi(v) => stack.push((fmt_unit(v, "cqi"), Prec::Atom)),
            CalcOp::Cqb(v) => stack.push((fmt_unit(v, "cqb"), Prec::Atom)),
            CalcOp::SafeTop => stack.push(("env(safe-area-inset-top,0px)".to_owned(), Prec::Atom)),
            CalcOp::SafeRight => {
                stack.push(("env(safe-area-inset-right,0px)".to_owned(), Prec::Atom));
            }
            CalcOp::SafeBottom => {
                stack.push(("env(safe-area-inset-bottom,0px)".to_owned(), Prec::Atom));
            }
            CalcOp::SafeLeft => {
                stack.push(("env(safe-area-inset-left,0px)".to_owned(), Prec::Atom));
            }
            CalcOp::KbBottom => {
                stack.push(("env(keyboard-inset-height,0px)".to_owned(), Prec::Atom));
            }
            CalcOp::Add | CalcOp::Sub => {
                let (Some((b, bp)), Some((a, _ap))) = (stack.pop(), stack.pop()) else {
                    out.push_str("0px");
                    return;
                };
                let is_sub = matches!(op, CalcOp::Sub);
                let mut s = String::with_capacity(a.len() + b.len() + 5);
                s.push_str(&a);
                s.push_str(if is_sub { " - " } else { " + " });
                if is_sub && bp == Prec::AddSub {
                    s.push('(');
                    s.push_str(&b);
                    s.push(')');
                } else {
                    s.push_str(&b);
                }
                stack.push((s, Prec::AddSub));
            }
            CalcOp::Mul | CalcOp::Div => {
                let (Some((b, bp)), Some((a, ap))) = (stack.pop(), stack.pop()) else {
                    out.push_str("0px");
                    return;
                };
                let is_div = matches!(op, CalcOp::Div);
                let mut s = String::with_capacity(a.len() + b.len() + 7);
                if ap == Prec::AddSub {
                    s.push('(');
                    s.push_str(&a);
                    s.push(')');
                } else {
                    s.push_str(&a);
                }
                s.push_str(if is_div { " / " } else { " * " });
                if bp == Prec::AddSub || (is_div && bp == Prec::MulDiv) {
                    s.push('(');
                    s.push_str(&b);
                    s.push(')');
                } else {
                    s.push_str(&b);
                }
                stack.push((s, Prec::MulDiv));
            }
            CalcOp::Min | CalcOp::Max => {
                let (Some((b, _)), Some((a, _))) = (stack.pop(), stack.pop()) else {
                    out.push_str("0px");
                    return;
                };
                let name = if matches!(op, CalcOp::Min) { "min(" } else { "max(" };
                let mut s = String::with_capacity(name.len() + a.len() + b.len() + 3);
                s.push_str(name);
                s.push_str(&a);
                s.push(',');
                s.push_str(&b);
                s.push(')');
                stack.push((s, Prec::Func));
            }
            CalcOp::Clamp => {
                let (Some((hi, _)), Some((v, _)), Some((lo, _))) =
                    (stack.pop(), stack.pop(), stack.pop())
                else {
                    out.push_str("0px");
                    return;
                };
                let mut s = String::with_capacity(lo.len() + v.len() + hi.len() + 10);
                s.push_str("clamp(");
                s.push_str(&lo);
                s.push(',');
                s.push_str(&v);
                s.push(',');
                s.push_str(&hi);
                s.push(')');
                stack.push((s, Prec::Func));
            }
        }
        if stack.len() > MAX_STACK {
            out.push_str("0px");
            return;
        }
    }
    let Some((top, prec)) = stack.pop() else {
        out.push_str("0px");
        return;
    };
    if !stack.is_empty() {
        out.push_str("0px");
        return;
    }
    if prec == Prec::Func {
        out.push_str(&top);
    } else {
        out.push_str("calc(");
        out.push_str(&top);
        out.push(')');
    }
}
