//! Zero-alloc RPN evaluation and instruction iteration over validated [`CalcExprView`] programs.

use super::{
    CalcExpr, CalcOp, MAX_CALC_STACK, OP_ADD, OP_CLAMP, OP_CQB, OP_CQH, OP_CQI, OP_CQW, OP_DIV,
    OP_DVH, OP_KB_BOTTOM, OP_LVH, OP_MAX, OP_MIN, OP_MUL, OP_NUMBER, OP_PCT, OP_PX, OP_SAFE_BOTTOM,
    OP_SAFE_LEFT, OP_SAFE_RIGHT, OP_SAFE_TOP, OP_SUB, OP_SVH, OP_VH, OP_VMAX, OP_VMIN, OP_VW,
};

/// Environment inputs for zero-alloc [`CalcExprView::eval`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CalcEvalEnv {
    /// Viewport width in logical pixels (`100vw`).
    pub vw: f32,
    /// Viewport height in logical pixels (`100vh`).
    pub vh: f32,
    /// Dynamic viewport height in logical pixels (`100dvh`).
    pub dvh: f32,
    /// Small viewport height in logical pixels (`100svh`).
    pub svh: f32,
    /// Large viewport height in logical pixels (`100lvh`).
    pub lvh: f32,
    /// Enclosing query container width / inline size in logical pixels (`100cqw` / `100cqi`).
    pub cq_w: f32,
    /// Enclosing query container height / block size in logical pixels (`100cqh` / `100cqb`).
    pub cq_h: f32,
    /// Safe-area top inset in logical pixels.
    pub safe_top: f32,
    /// Safe-area right inset in logical pixels.
    pub safe_right: f32,
    /// Safe-area bottom inset in logical pixels.
    pub safe_bottom: f32,
    /// Safe-area left inset in logical pixels.
    pub safe_left: f32,
    /// Soft keyboard bottom inset in logical pixels.
    pub kb_bottom: f32,
}

/// Zero-copy borrowed view over one validated RPN program inside a [`super::CalcTableView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalcExprView<'a>(&'a [u32]);

impl<'a> CalcExprView<'a> {
    #[inline(always)]
    pub(super) const fn new(words: &'a [u32]) -> Self {
        Self(words)
    }

    /// Returns the raw validated word slice of this RPN program.
    #[inline(always)]
    pub const fn words(self) -> &'a [u32] {
        self.0
    }

    /// Returns a zero-alloc iterator over the [`CalcOp`] instructions in this program.
    #[inline]
    pub fn iter(self) -> CalcOpsIter<'a> {
        CalcOpsIter { words: self.0, pos: 0 }
    }

    /// Clones this borrowed RPN program into an owned [`CalcExpr`].
    pub fn to_owned(self) -> CalcExpr {
        CalcExpr::new(self.iter().collect::<Vec<_>>())
    }

    /// Returns `true` if this program references percentage units (`%`).
    #[inline]
    pub fn uses_percent(self) -> bool {
        let mut pos = 0usize;
        while pos < self.0.len() {
            let op = self.0[pos];
            if op == OP_PCT {
                return true;
            }
            pos += if (OP_PX..=OP_NUMBER).contains(&op) { 2 } else { 1 };
        }
        false
    }

    /// Returns `true` if this program references viewport or safe-area/keyboard environment units.
    #[inline]
    pub fn uses_viewport_or_env_unit(self) -> bool {
        let mut pos = 0usize;
        while pos < self.0.len() {
            let op = self.0[pos];
            if (OP_VW..=OP_VMAX).contains(&op) || (OP_SAFE_TOP..=OP_KB_BOTTOM).contains(&op) {
                return true;
            }
            pos += if (OP_PX..=OP_NUMBER).contains(&op) { 2 } else { 1 };
        }
        false
    }

    /// Returns `true` if this program references container-query units (`cqw`/`cqh`/`cqi`/`cqb`).
    #[inline]
    pub fn uses_container_unit(self) -> bool {
        let mut pos = 0usize;
        while pos < self.0.len() {
            let op = self.0[pos];
            if (OP_CQW..=OP_CQB).contains(&op) {
                return true;
            }
            pos += if (OP_PX..=OP_NUMBER).contains(&op) { 2 } else { 1 };
        }
        false
    }

    /// Evaluates this RPN program with a fixed 16-entry stack (zero heap allocations).
    /// Non-finite intermediates/results clamp cleanly to `0.0`.
    #[inline]
    pub fn eval(self, basis: f32, env: &CalcEvalEnv) -> f32 {
        let mut stack = [0.0f32; MAX_CALC_STACK];
        let mut sp = 0usize;
        let mut pos = 0usize;
        let words = self.0;
        while pos < words.len() {
            let op = words[pos];
            pos += 1;
            match op {
                OP_PX..=OP_NUMBER => {
                    let Some(&bits) = words.get(pos) else {
                        return 0.0;
                    };
                    pos += 1;
                    let v = f32::from_bits(bits);
                    let pushed = match op {
                        OP_PX | OP_NUMBER => v,
                        OP_PCT => basis * v / 100.0,
                        OP_VW => env.vw * v / 100.0,
                        OP_VH => env.vh * v / 100.0,
                        OP_DVH => env.dvh * v / 100.0,
                        OP_SVH => env.svh * v / 100.0,
                        OP_LVH => env.lvh * v / 100.0,
                        OP_VMIN => env.vw.min(env.vh) * v / 100.0,
                        OP_VMAX => env.vw.max(env.vh) * v / 100.0,
                        OP_CQW | OP_CQI => env.cq_w * v / 100.0,
                        OP_CQH | OP_CQB => env.cq_h * v / 100.0,
                        _ => 0.0,
                    };
                    if sp >= MAX_CALC_STACK {
                        return 0.0;
                    }
                    stack[sp] = pushed;
                    sp += 1;
                }
                OP_SAFE_TOP | OP_SAFE_RIGHT | OP_SAFE_BOTTOM | OP_SAFE_LEFT | OP_KB_BOTTOM => {
                    if sp >= MAX_CALC_STACK {
                        return 0.0;
                    }
                    stack[sp] = match op {
                        OP_SAFE_TOP => env.safe_top,
                        OP_SAFE_RIGHT => env.safe_right,
                        OP_SAFE_BOTTOM => env.safe_bottom,
                        OP_SAFE_LEFT => env.safe_left,
                        OP_KB_BOTTOM => env.kb_bottom,
                        _ => 0.0,
                    };
                    sp += 1;
                }
                OP_ADD | OP_SUB | OP_MUL | OP_DIV | OP_MIN | OP_MAX => {
                    if sp < 2 {
                        return 0.0;
                    }
                    let b = stack[sp - 1];
                    let a = stack[sp - 2];
                    sp -= 1;
                    stack[sp - 1] = match op {
                        OP_ADD => a + b,
                        OP_SUB => a - b,
                        OP_MUL => a * b,
                        OP_DIV => if b == 0.0 { 0.0 } else { a / b },
                        OP_MIN => a.min(b),
                        OP_MAX => a.max(b),
                        _ => 0.0,
                    };
                }
                OP_CLAMP => {
                    if sp < 3 {
                        return 0.0;
                    }
                    let hi = stack[sp - 1];
                    let val = stack[sp - 2];
                    let lo = stack[sp - 3];
                    sp -= 2;
                    // CSS Values 4 §10.6: `clamp(MIN, VAL, MAX)` = `max(MIN, min(VAL, MAX))`.
                    stack[sp - 1] = val.min(hi).max(lo);
                }
                _ => return 0.0,
            }
        }
        if sp == 1 && stack[0].is_finite() {
            stack[0]
        } else {
            0.0
        }
    }
}

/// Zero-alloc iterator over [`CalcOp`]s in a [`CalcExprView`].
#[derive(Debug, Clone)]
pub struct CalcOpsIter<'a> {
    words: &'a [u32],
    pos: usize,
}

impl Iterator for CalcOpsIter<'_> {
    type Item = CalcOp;

    #[inline]
    fn next(&mut self) -> Option<CalcOp> {
        let op = *self.words.get(self.pos)?;
        self.pos += 1;
        let decoded = match op {
            OP_PX..=OP_NUMBER => {
                let v = f32::from_bits(*self.words.get(self.pos)?);
                self.pos += 1;
                match op {
                    OP_PX => CalcOp::Px(v),
                    OP_PCT => CalcOp::Pct(v),
                    OP_VW => CalcOp::Vw(v),
                    OP_VH => CalcOp::Vh(v),
                    OP_DVH => CalcOp::Dvh(v),
                    OP_SVH => CalcOp::Svh(v),
                    OP_LVH => CalcOp::Lvh(v),
                    OP_VMIN => CalcOp::Vmin(v),
                    OP_VMAX => CalcOp::Vmax(v),
                    OP_CQW => CalcOp::Cqw(v),
                    OP_CQH => CalcOp::Cqh(v),
                    OP_CQI => CalcOp::Cqi(v),
                    OP_CQB => CalcOp::Cqb(v),
                    OP_NUMBER => CalcOp::Number(v),
                    _ => return None,
                }
            }
            OP_SAFE_TOP => CalcOp::SafeTop,
            OP_SAFE_RIGHT => CalcOp::SafeRight,
            OP_SAFE_BOTTOM => CalcOp::SafeBottom,
            OP_SAFE_LEFT => CalcOp::SafeLeft,
            OP_KB_BOTTOM => CalcOp::KbBottom,
            OP_ADD => CalcOp::Add,
            OP_SUB => CalcOp::Sub,
            OP_MUL => CalcOp::Mul,
            OP_DIV => CalcOp::Div,
            OP_MIN => CalcOp::Min,
            OP_MAX => CalcOp::Max,
            OP_CLAMP => CalcOp::Clamp,
            _ => return None,
        };
        Some(decoded)
    }
}
