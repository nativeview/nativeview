//! Flat RPN `calc()` expression table ([`CalcTable`]) for [`super::super::Layout::calc_exprs`].
//!
//! Layout: `[entry_count: u32, (header_u32, op_words...)*]` where
//! `header_u32 = (slot as u32) | ((op_word_len as u32) << 16)`.
//!
//! Strictly validated at wire ingress (bounded entry count, strictly ascending unique `slot`
//! keys, bounded program length, finite float operands, stack simulation verifying depth `<= 16`,
//! zero underflow/overflow, exact final stack depth `1`, and zero `Vec::reserve` before validation).

mod eval;
#[cfg(test)]
mod tests;

pub use eval::{CalcEvalEnv, CalcExprView, CalcOpsIter};

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, ValidatedWords};

/// Maximum number of keyed `calc()` entries per [`CalcTable`].
pub const MAX_CALC_ENTRIES: usize = 64;
/// Maximum encoded `u32` words in a single `CalcExpr` RPN program.
pub const MAX_CALC_PROGRAM_WORDS: usize = 64;
/// Maximum RPN evaluation stack depth (fixed `[f32; 16]` stack, zero heap allocations).
pub const MAX_CALC_STACK: usize = 16;

/// Canonical `slot` (`field_id`) constants for [`super::super::Layout`] length properties.
pub mod calc_field {
    /// `Layout::width` calc slot.
    pub const WIDTH: u16 = 0;
    /// `Layout::height` calc slot.
    pub const HEIGHT: u16 = 1;
    /// `Layout::min_width` calc slot.
    pub const MIN_WIDTH: u16 = 2;
    /// `Layout::min_height` calc slot.
    pub const MIN_HEIGHT: u16 = 3;
    /// `Layout::max_width` calc slot.
    pub const MAX_WIDTH: u16 = 4;
    /// `Layout::max_height` calc slot.
    pub const MAX_HEIGHT: u16 = 5;
    /// `Layout::flex_basis` calc slot.
    pub const FLEX_BASIS: u16 = 6;
    /// `Layout::inset_top` calc slot.
    pub const INSET_TOP: u16 = 7;
    /// `Layout::inset_right` calc slot.
    pub const INSET_RIGHT: u16 = 8;
    /// `Layout::inset_bottom` calc slot.
    pub const INSET_BOTTOM: u16 = 9;
    /// `Layout::inset_left` calc slot.
    pub const INSET_LEFT: u16 = 10;
    /// `Layout::row_gap` calc slot.
    pub const ROW_GAP: u16 = 11;
    /// `Layout::column_gap` calc slot.
    pub const COLUMN_GAP: u16 = 12;
    /// `Layout::padding_top` calc slot.
    pub const PADDING_TOP: u16 = 13;
    /// `Layout::padding_right` calc slot.
    pub const PADDING_RIGHT: u16 = 14;
    /// `Layout::padding_bottom` calc slot.
    pub const PADDING_BOTTOM: u16 = 15;
    /// `Layout::padding_left` calc slot.
    pub const PADDING_LEFT: u16 = 16;
    /// `Layout::margin_top` calc slot.
    pub const MARGIN_TOP: u16 = 17;
    /// `Layout::margin_right` calc slot.
    pub const MARGIN_RIGHT: u16 = 18;
    /// `Layout::margin_bottom` calc slot.
    pub const MARGIN_BOTTOM: u16 = 19;
    /// `Layout::margin_left` calc slot.
    pub const MARGIN_LEFT: u16 = 20;
    /// Number of canonical `Layout` calc field slots (`0..COUNT`).
    pub const COUNT: usize = 21;
}

pub(super) const OP_PX: u32 = 0x01;
pub(super) const OP_PCT: u32 = 0x02;
pub(super) const OP_VW: u32 = 0x03;
pub(super) const OP_VH: u32 = 0x04;
pub(super) const OP_DVH: u32 = 0x05;
pub(super) const OP_SVH: u32 = 0x06;
pub(super) const OP_LVH: u32 = 0x07;
pub(super) const OP_VMIN: u32 = 0x08;
pub(super) const OP_VMAX: u32 = 0x09;
pub(super) const OP_CQW: u32 = 0x0A;
pub(super) const OP_CQH: u32 = 0x0B;
pub(super) const OP_CQI: u32 = 0x0C;
pub(super) const OP_CQB: u32 = 0x0D;
pub(super) const OP_NUMBER: u32 = 0x0E;
pub(super) const OP_SAFE_TOP: u32 = 0x10;
pub(super) const OP_SAFE_RIGHT: u32 = 0x11;
pub(super) const OP_SAFE_BOTTOM: u32 = 0x12;
pub(super) const OP_SAFE_LEFT: u32 = 0x13;
pub(super) const OP_KB_BOTTOM: u32 = 0x14;
pub(super) const OP_ADD: u32 = 0x20;
pub(super) const OP_SUB: u32 = 0x21;
pub(super) const OP_MUL: u32 = 0x22;
pub(super) const OP_DIV: u32 = 0x23;
pub(super) const OP_MIN: u32 = 0x24;
pub(super) const OP_MAX: u32 = 0x25;
pub(super) const OP_CLAMP: u32 = 0x26;

/// One instruction in a reverse-Polish-notation [`CalcExpr`] program.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CalcOp {
    /// Push logical pixel length (`<v>px`).
    Px(f32),
    /// Push percentage of resolving basis (`<v>%`, evaluated as `basis * v / 100.0`).
    Pct(f32),
    /// Push viewport width percentage (`<v>vw`).
    Vw(f32),
    /// Push viewport height percentage (`<v>vh`).
    Vh(f32),
    /// Push dynamic viewport height percentage (`<v>dvh`).
    Dvh(f32),
    /// Push small viewport height percentage (`<v>svh`).
    Svh(f32),
    /// Push large viewport height percentage (`<v>lvh`).
    Lvh(f32),
    /// Push `min(vw, vh)` percentage (`<v>vmin`).
    Vmin(f32),
    /// Push `max(vw, vh)` percentage (`<v>vmax`).
    Vmax(f32),
    /// Push query container width percentage (`<v>cqw`).
    Cqw(f32),
    /// Push query container height percentage (`<v>cqh`).
    Cqh(f32),
    /// Push query container inline size percentage (`<v>cqi`).
    Cqi(f32),
    /// Push query container block size percentage (`<v>cqb`).
    Cqb(f32),
    /// Push dimensionless scalar number (for `*` / `/` scaling).
    Number(f32),
    /// Push `env(safe-area-inset-top)` in logical pixels.
    SafeTop,
    /// Push `env(safe-area-inset-right)` in logical pixels.
    SafeRight,
    /// Push `env(safe-area-inset-bottom)` in logical pixels.
    SafeBottom,
    /// Push `env(safe-area-inset-left)` in logical pixels.
    SafeLeft,
    /// Push soft keyboard bottom inset in logical pixels.
    KbBottom,
    /// Pop `b`, pop `a`, push `a + b`.
    Add,
    /// Pop `b`, pop `a`, push `a - b`.
    Sub,
    /// Pop `b`, pop `a`, push `a * b`.
    Mul,
    /// Pop `b`, pop `a`, push `if b == 0.0 { 0.0 } else { a / b }`.
    Div,
    /// Pop `b`, pop `a`, push `a.min(b)`.
    Min,
    /// Pop `b`, pop `a`, push `a.max(b)`.
    Max,
    /// Pop `max`, pop `val`, pop `min`, push `max(min, min(val, max))` (CSS Values 4 §10.6).
    Clamp,
}

impl CalcOp {
    /// Number of flat `u32` words occupied by this instruction (`1` for zero-arg ops, `2` for
    /// immediate-operand ops).
    #[inline(always)]
    pub const fn word_len(self) -> usize {
        match self {
            Self::Px(_)
            | Self::Pct(_)
            | Self::Vw(_)
            | Self::Vh(_)
            | Self::Dvh(_)
            | Self::Svh(_)
            | Self::Lvh(_)
            | Self::Vmin(_)
            | Self::Vmax(_)
            | Self::Cqw(_)
            | Self::Cqh(_)
            | Self::Cqi(_)
            | Self::Cqb(_)
            | Self::Number(_) => 2,
            _ => 1,
        }
    }

    #[inline(always)]
    fn write_to(self, out: &mut Vec<u32>) {
        match self {
            Self::Px(v) => out.extend_from_slice(&[OP_PX, v.to_bits()]),
            Self::Pct(v) => out.extend_from_slice(&[OP_PCT, v.to_bits()]),
            Self::Vw(v) => out.extend_from_slice(&[OP_VW, v.to_bits()]),
            Self::Vh(v) => out.extend_from_slice(&[OP_VH, v.to_bits()]),
            Self::Dvh(v) => out.extend_from_slice(&[OP_DVH, v.to_bits()]),
            Self::Svh(v) => out.extend_from_slice(&[OP_SVH, v.to_bits()]),
            Self::Lvh(v) => out.extend_from_slice(&[OP_LVH, v.to_bits()]),
            Self::Vmin(v) => out.extend_from_slice(&[OP_VMIN, v.to_bits()]),
            Self::Vmax(v) => out.extend_from_slice(&[OP_VMAX, v.to_bits()]),
            Self::Cqw(v) => out.extend_from_slice(&[OP_CQW, v.to_bits()]),
            Self::Cqh(v) => out.extend_from_slice(&[OP_CQH, v.to_bits()]),
            Self::Cqi(v) => out.extend_from_slice(&[OP_CQI, v.to_bits()]),
            Self::Cqb(v) => out.extend_from_slice(&[OP_CQB, v.to_bits()]),
            Self::Number(v) => out.extend_from_slice(&[OP_NUMBER, v.to_bits()]),
            Self::SafeTop => out.push(OP_SAFE_TOP),
            Self::SafeRight => out.push(OP_SAFE_RIGHT),
            Self::SafeBottom => out.push(OP_SAFE_BOTTOM),
            Self::SafeLeft => out.push(OP_SAFE_LEFT),
            Self::KbBottom => out.push(OP_KB_BOTTOM),
            Self::Add => out.push(OP_ADD),
            Self::Sub => out.push(OP_SUB),
            Self::Mul => out.push(OP_MUL),
            Self::Div => out.push(OP_DIV),
            Self::Min => out.push(OP_MIN),
            Self::Max => out.push(OP_MAX),
            Self::Clamp => out.push(OP_CLAMP),
        }
    }
}

/// Owned RPN `calc()` expression program.
#[derive(Debug, Clone, PartialEq)]
pub struct CalcExpr {
    /// Validated or to-be-validated RPN instruction sequence.
    pub ops: Arc<[CalcOp]>,
}

impl CalcExpr {
    /// Wraps an RPN instruction slice in a [`CalcExpr`].
    pub fn new(ops: impl Into<Arc<[CalcOp]>>) -> Self {
        Self { ops: ops.into() }
    }

    /// Returns the number of flat `u32` words required to encode this program.
    #[inline]
    pub fn encoded_word_len(&self) -> usize {
        self.ops.iter().map(|op| op.word_len()).sum()
    }

    /// Validates this RPN program (finite operands, stack depth `<= 16`, ends at depth `1`).
    pub fn is_valid(&self) -> bool {
        let word_len = self.encoded_word_len();
        if word_len == 0 || word_len > MAX_CALC_PROGRAM_WORDS {
            return false;
        }
        let mut depth: usize = 0;
        for &op in self.ops.iter() {
            match op {
                CalcOp::Px(v)
                | CalcOp::Pct(v)
                | CalcOp::Vw(v)
                | CalcOp::Vh(v)
                | CalcOp::Dvh(v)
                | CalcOp::Svh(v)
                | CalcOp::Lvh(v)
                | CalcOp::Vmin(v)
                | CalcOp::Vmax(v)
                | CalcOp::Cqw(v)
                | CalcOp::Cqh(v)
                | CalcOp::Cqi(v)
                | CalcOp::Cqb(v)
                | CalcOp::Number(v) => {
                    if !v.is_finite() || depth >= MAX_CALC_STACK {
                        return false;
                    }
                    depth += 1;
                }
                CalcOp::SafeTop
                | CalcOp::SafeRight
                | CalcOp::SafeBottom
                | CalcOp::SafeLeft
                | CalcOp::KbBottom => {
                    if depth >= MAX_CALC_STACK {
                        return false;
                    }
                    depth += 1;
                }
                CalcOp::Add | CalcOp::Sub | CalcOp::Mul | CalcOp::Div | CalcOp::Min | CalcOp::Max => {
                    if depth < 2 {
                        return false;
                    }
                    depth -= 1;
                }
                CalcOp::Clamp => {
                    if depth < 3 {
                        return false;
                    }
                    depth -= 2;
                }
            }
        }
        depth == 1
    }
}

/// Owned table of keyed RPN `calc()` expressions (`nv.res.calc_table`), stored as a `FlatResource`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CalcTable {
    /// Sorted unique `(slot, expr)` entries keyed by `u16` slot (`calc_field::*`).
    pub entries: Vec<(u16, CalcExpr)>,
}

impl CalcTable {
    /// Creates an empty [`CalcTable`].
    #[inline]
    pub const fn new() -> Self {
        Self { entries: Vec::new() }
    }

    /// Returns the `calc()` expression for `slot`, if present.
    #[inline]
    pub fn get(&self, slot: u16) -> Option<&CalcExpr> {
        self.entries
            .binary_search_by_key(&slot, |&(k, _)| k)
            .ok()
            .map(|idx| &self.entries[idx].1)
    }

    /// Inserts or replaces the `calc()` expression for `slot`, keeping entries sorted by `slot`.
    pub fn set(&mut self, slot: u16, expr: CalcExpr) {
        match self.entries.binary_search_by_key(&slot, |&(k, _)| k) {
            Ok(idx) => self.entries[idx].1 = expr,
            Err(idx) => self.entries.insert(idx, (slot, expr)),
        }
    }

    /// Removes the `calc()` expression for `slot`, if present.
    pub fn remove(&mut self, slot: u16) {
        if let Ok(idx) = self.entries.binary_search_by_key(&slot, |&(k, _)| k) {
            self.entries.remove(idx);
        }
    }

    /// Returns `true` when this table contains no expressions.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns a merged [`CalcTable`] combining `self` with `overlay` (`overlay` wins per `slot`).
    pub fn merged_with(&self, overlay: &Self) -> Self {
        let mut out = self.clone();
        for (slot, expr) in &overlay.entries {
            out.set(*slot, expr.clone());
        }
        out
    }

    /// Merges two borrowed views (`overlay` wins per `slot`) into a new owned [`CalcTable`].
    pub fn merge_views(base: Option<CalcTableView<'_>>, overlay: CalcTableView<'_>) -> Self {
        let mut out = base.map_or_else(Self::new, CalcTableView::to_owned);
        for (slot, expr) in overlay.iter() {
            out.set(slot, expr.to_owned());
        }
        out
    }
}

fn validate_program_words(prog: &[u32]) -> bool {
    if prog.is_empty() || prog.len() > MAX_CALC_PROGRAM_WORDS {
        return false;
    }
    let mut pos = 0usize;
    let mut depth = 0usize;
    while pos < prog.len() {
        let op = prog[pos];
        pos += 1;
        match op {
            OP_PX..=OP_NUMBER => {
                let Some(&bits) = prog.get(pos) else {
                    return false;
                };
                pos += 1;
                if !f32::from_bits(bits).is_finite() || depth >= MAX_CALC_STACK {
                    return false;
                }
                depth += 1;
            }
            OP_SAFE_TOP..=OP_KB_BOTTOM => {
                if depth >= MAX_CALC_STACK {
                    return false;
                }
                depth += 1;
            }
            OP_ADD..=OP_MAX => {
                if depth < 2 {
                    return false;
                }
                depth -= 1;
            }
            OP_CLAMP => {
                if depth < 3 {
                    return false;
                }
                depth -= 2;
            }
            _ => return false,
        }
    }
    depth == 1
}

/// Zero-copy borrowed view over flat [`CalcTable`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalcTableView<'a>(&'a [u32]);

impl<'a> CalcTableView<'a> {
    /// Empty [`CalcTableView`] with zero entries.
    pub const EMPTY: Self = Self(&[0]);

    /// Returns the number of keyed `calc()` entries in this view.
    #[inline(always)]
    pub const fn len(self) -> usize {
        if self.0.is_empty() { 0 } else { self.0[0] as usize }
    }

    /// Returns `true` when this view contains no entries.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Zero-alloc lookup of the [`CalcExprView`] keyed by `slot`.
    #[inline]
    pub fn get(self, slot: u16) -> Option<CalcExprView<'a>> {
        let count = self.len();
        let mut pos = 1usize;
        for _ in 0..count {
            let hdr = *self.0.get(pos)?;
            let k = (hdr & 0xFFFF) as u16;
            let wlen = (hdr >> 16) as usize;
            let start = pos + 1;
            let end = start.checked_add(wlen)?;
            if k == slot {
                return Some(CalcExprView::new(self.0.get(start..end)?));
            }
            if k > slot {
                return None;
            }
            pos = end;
        }
        None
    }

    /// Returns a zero-alloc iterator yielding `(slot, CalcExprView)` pairs.
    #[inline]
    pub fn iter(self) -> CalcTableIter<'a> {
        CalcTableIter {
            words: if self.0.len() > 1 { &self.0[1..] } else { &[] },
            pos: 0,
            remaining: self.len(),
        }
    }

    /// Returns `true` if any expression in this table uses viewport or safe-area/keyboard units.
    #[inline]
    pub fn has_viewport_or_env_unit(self) -> bool {
        self.iter().any(|(_, e)| e.uses_viewport_or_env_unit())
    }

    /// Returns `true` if any expression in this table uses container-query units (`cqw`–`cqb`).
    #[inline]
    pub fn has_container_unit(self) -> bool {
        self.iter().any(|(_, e)| e.uses_container_unit())
    }

    /// Clones this borrowed table into an owned [`CalcTable`].
    pub fn to_owned(self) -> CalcTable {
        CalcTable {
            entries: self.iter().map(|(k, e)| (k, e.to_owned())).collect(),
        }
    }
}

/// Zero-alloc iterator over `(slot, CalcExprView)` entries in a [`CalcTableView`].
#[derive(Debug, Clone)]
pub struct CalcTableIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for CalcTableIter<'a> {
    type Item = (u16, CalcExprView<'a>);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let hdr = *self.words.get(self.pos)?;
        let slot = (hdr & 0xFFFF) as u16;
        let wlen = (hdr >> 16) as usize;
        let start = self.pos + 1;
        let end = start.checked_add(wlen)?;
        let slice = self.words.get(start..end)?;
        self.pos = end;
        self.remaining -= 1;
        Some((slot, CalcExprView::new(slice)))
    }
}

impl FlatResource for CalcTable {
    const KIND: Key64 = Key64::of("nv.res.calc_table");
    type View<'a> = CalcTableView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.entries.len() > MAX_CALC_ENTRIES {
            return false;
        }
        // Validate every entry and compute total word size BEFORE reserving (zero-reserve-on-invalid).
        let mut total_words = 1usize;
        let mut prev_slot: Option<u16> = None;
        for (slot, expr) in &self.entries {
            if prev_slot.is_some_and(|p| *slot <= p) || !expr.is_valid() {
                return false;
            }
            prev_slot = Some(*slot);
            let wlen = expr.encoded_word_len();
            let Some(next) = total_words.checked_add(1 + wlen) else {
                return false;
            };
            total_words = next;
        }
        let start = out.len();
        out.reserve(total_words);
        out.push(self.entries.len() as u32);
        for (slot, expr) in &self.entries {
            let wlen = expr.encoded_word_len() as u32;
            out.push(u32::from(*slot) | (wlen << 16));
            for &op in expr.ops.iter() {
                op.write_to(out);
            }
        }
        debug_assert!(Self::validate(&out[start..]));
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&count_u32) = words.first() else {
            return false;
        };
        let count = count_u32 as usize;
        if count > MAX_CALC_ENTRIES {
            return false;
        }
        let mut pos = 1usize;
        let mut prev_slot: Option<u16> = None;
        for _ in 0..count {
            let Some(&hdr) = words.get(pos) else {
                return false;
            };
            let slot = (hdr & 0xFFFF) as u16;
            let wlen = (hdr >> 16) as usize;
            if prev_slot.is_some_and(|p| slot <= p) || wlen == 0 || wlen > MAX_CALC_PROGRAM_WORDS {
                return false;
            }
            prev_slot = Some(slot);
            let start = pos + 1;
            let Some(end) = start.checked_add(wlen) else {
                return false;
            };
            let Some(prog) = words.get(start..end) else {
                return false;
            };
            if !validate_program_words(prog) {
                return false;
            }
            pos = end;
        }
        pos == words.len()
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> CalcTableView<'_> {
        CalcTableView(words.as_slice())
    }
}
