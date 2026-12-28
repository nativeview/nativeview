//! A [`FlatRecordDesc`] resolved into the comparisons its Rust validator makes.

use super::record::{
    flat_record_words, low_bits, FlatHeaderField, FlatRange, FlatRecordDesc, FlatRecordField,
    FlatRecordHeader, FlatRecordShape, FlatRecordStr, FlatRecordTail, FlatStrPolicy, OutOfRange,
};
use super::resource_uri::resource_uri_allowed;
use crate::{flat_op_str_word_len, FlatOpFieldType, FloatConstraint};

/// Most shapes a record, rules a shape's fixed fields or items, and enums a header can have. The
/// rules are checked slot by slot in straight-line code, so for a `static` [`FlatRecordRules`] every
/// slot folds to its constant comparison or to nothing.
pub const FLAT_RECORD_MAX_SLOTS: usize = 8;

/// The accepted words of one field.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Rule {
    Any,
    /// Any `f32` but NaN and the infinities.
    Finite,
    /// `lo..=hi`; NaN is outside every interval.
    Float { lo: f32, hi: f32 },
    /// `lo..=hi`.
    Word { lo: u32, hi: u32 },
}

impl Rule {
    #[inline(always)]
    pub(super) const fn accepts(self, word: u32) -> bool {
        match self {
            Self::Any => true,
            Self::Finite => word & f32::INFINITY.to_bits() != f32::INFINITY.to_bits(),
            Self::Float { lo, hi } => {
                let v = f32::from_bits(word);
                (v >= lo) & (v <= hi)
            }
            Self::Word { lo, hi } => word.wrapping_sub(lo) <= hi - lo,
        }
    }
}

/// A rule for `words` words from word `at` (`words == 0`: an unused slot).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Check {
    at: usize,
    words: usize,
    rule: Rule,
}

/// The rules of consecutive fields.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Checks {
    slots: [Check; FLAT_RECORD_MAX_SLOTS],
    /// The non-decreasing field: its word and its bounds.
    ordered: Option<(usize, f32, f32)>,
}

/// Fails to compile for a field no word or every word would satisfy by mistake.
const fn assert_field(f: &FlatRecordField) {
    assert!(f.words > 0, "a field has at least one word");
    let Some(FlatRange { min, max, outside }) = f.range else {
        assert!(
            matches!(f.ty, FlatOpFieldType::U32 | FlatOpFieldType::ColorRgba | FlatOpFieldType::F32(_)),
            "a field is U32, ColorRgba or F32"
        );
        return;
    };
    assert!(min <= max, "a range is not empty");
    assert!(
        matches!(f.ty, FlatOpFieldType::U32 | FlatOpFieldType::F32(_)),
        "only U32 and F32 fields have a range"
    );
    match f.ty {
        FlatOpFieldType::U32 => {
            assert!(matches!(outside, OutOfRange::Reject), "only F32 fields can be clamped");
            assert!(min as u32 as f64 == min && max as u32 as f64 == max, "U32 bounds are exact");
        }
        FlatOpFieldType::F32(constraint) => {
            assert!(min >= f32::MIN as f64 && max <= f32::MAX as f64, "F32 bounds are finite");
            assert!(min as f32 as f64 == min && max as f32 as f64 == max, "F32 bounds are exact");
            assert!(
                match constraint {
                    FloatConstraint::Finite => true,
                    FloatConstraint::NonNegative => min >= 0.0,
                    FloatConstraint::Positive => min > 0.0,
                },
                "a range keeps to its constraint"
            );
        }
        _ => {}
    }
}

impl Checks {
    /// `items`: the fields repeat, so one of them can be ordered.
    const fn new(fields: &[FlatRecordField], items: bool) -> Self {
        let mut out = Self {
            slots: [Check { at: 0, words: 0, rule: Rule::Any }; FLAT_RECORD_MAX_SLOTS],
            ordered: None,
        };
        let (mut used, mut at, mut i) = (0, 0, 0);
        while i < fields.len() {
            let f = &fields[i];
            assert_field(f);
            let words = f.words as usize;
            let rule = f.rule();
            if f.non_decreasing {
                assert!(items, "only list items are ordered");
                assert!(out.ordered.is_none() && words == 1, "one ordered scalar per list");
                assert!(
                    !matches!(f.range, Some(FlatRange { outside: OutOfRange::Clamp, .. })),
                    "an ordered field is not clamped"
                );
                out.ordered = match rule {
                    Rule::Float { lo, hi } => Some((at, lo, hi)),
                    Rule::Finite => Some((at, f32::MIN, f32::MAX)),
                    Rule::Any | Rule::Word { .. } => None,
                };
                assert!(out.ordered.is_some(), "an ordered field is an F32");
            } else if !matches!(rule, Rule::Any) {
                assert!(used < FLAT_RECORD_MAX_SLOTS, "too many checked fields");
                out.slots[used] = Check { at, words, rule };
                used += 1;
            }
            at += words;
            i += 1;
        }
        out
    }

    #[inline(always)]
    fn slot<const I: usize>(&self, words: &[u32]) -> bool {
        let Check { at, words: n, rule } = self.slots[I];
        match n {
            0 => true,
            1 => rule.accepts(words[at]),
            _ => words[at..at + n].iter().fold(true, |ok, w| ok & rule.accepts(*w)),
        }
    }

    /// Whether `words` (at least all fields) satisfies every rule but the order.
    #[inline(always)]
    fn accept(&self, words: &[u32]) -> bool {
        self.slot::<0>(words)
            & self.slot::<1>(words)
            & self.slot::<2>(words)
            & self.slot::<3>(words)
            & self.slot::<4>(words)
            & self.slot::<5>(words)
            & self.slot::<6>(words)
            & self.slot::<7>(words)
    }
}

/// Where a shape's items are and what they hold.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ListRules {
    /// Word holding the item count.
    count_at: usize,
    /// Word holding the index of the first item, unless the items follow the fixed fields.
    offset_at: Option<usize>,
    stride: usize,
    item: Checks,
}

/// Where a shape's counted word-slices live and their per-slice maximum word count.
#[derive(Debug, Clone, Copy, PartialEq)]
struct WordSlicesRules {
    /// Word holding the slice count.
    count_at: usize,
    /// Largest accepted word length of a single sub-slice.
    max_slice_words: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ShapeRules {
    tag: u32,
    /// Words before the fixed fields and after them.
    start: usize,
    after: usize,
    fixed: Checks,
    /// The variable part: at most one of the three.
    list: Option<ListRules>,
    text: Option<FlatRecordStr>,
    slices: Option<WordSlicesRules>,
}

/// Word index of field `name`, a single `U32`.
const fn word_of(fields: &[FlatRecordField], name: &str, start: usize) -> usize {
    let (mut at, mut i) = (start, 0);
    while i < fields.len() && !str_eq(fields[i].name, name) {
        at += fields[i].words as usize;
        i += 1;
    }
    assert!(i < fields.len(), "a list names its count and offset fields");
    let field = &fields[i];
    assert!(field.words == 1 && matches!(field.ty, FlatOpFieldType::U32), "a list position is one U32");
    at
}

const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

impl ShapeRules {
    const fn new(shape: &FlatRecordShape, start: usize) -> Self {
        let mut out = Self {
            tag: shape.tag,
            start,
            after: start + flat_record_words(shape.fields),
            fixed: Checks::new(shape.fields, false),
            list: None,
            text: None,
            slices: None,
        };
        match &shape.tail {
            FlatRecordTail::None => {}
            FlatRecordTail::Str(s) => out.text = Some(*s),
            FlatRecordTail::List(l) => {
                let stride = flat_record_words(l.fields);
                assert!(stride > 0, "an item has at least one word");
                out.list = Some(ListRules {
                    count_at: word_of(shape.fields, l.count, start),
                    offset_at: match l.offset {
                        Some(name) => {
                            assert!(!str_eq(name, l.count), "a list's offset is its own field");
                            Some(word_of(shape.fields, name, start))
                        }
                        None => None,
                    },
                    stride,
                    item: Checks::new(l.fields, true),
                });
            }
            FlatRecordTail::WordSlices(ws) => {
                assert!(ws.max_slice_words > 0, "a word slice has a positive max_slice_words");
                out.slices = Some(WordSlicesRules {
                    count_at: word_of(shape.fields, ws.count, start),
                    max_slice_words: ws.max_slice_words as usize,
                });
            }
        }
        out
    }

    #[inline(always)]
    fn accept<'a>(&self, words: &'a [u32], le_bytes: impl FnOnce(&'a [u32]) -> &'a [u8]) -> bool {
        if words.len() < self.after || !self.fixed.accept(&words[self.start..self.after]) {
            return false;
        }
        if let Some(list) = &self.list {
            return list.accept(words, self.after);
        }
        if let Some(slices) = &self.slices {
            return slices.accept(words, self.after);
        }
        match &self.text {
            Some(text) => text.accepts(&words[self.after..], le_bytes),
            None => words.len() == self.after,
        }
    }
}

impl WordSlicesRules {
    /// Whether `count` monotonic end-word indices at `after..after+count` partition
    /// `after+count..words.len()` into non-empty slices each `<= max_slice_words`.
    #[inline(always)]
    fn accept(&self, words: &[u32], after: usize) -> bool {
        let count = words[self.count_at] as usize;
        let Some(data_start) = after.checked_add(count) else {
            return false;
        };
        if data_start > words.len() {
            return false;
        }
        let mut prev = data_start;
        for i in 0..count {
            let end = words[after + i] as usize;
            if end <= prev || end > words.len() || end - prev > self.max_slice_words {
                return false;
            }
            prev = end;
        }
        prev == words.len()
    }
}

impl ListRules {
    /// Whether exactly the counted items, all valid, end `words`, whose fixed fields end at `after`.
    #[inline(always)]
    fn accept(&self, words: &[u32], after: usize) -> bool {
        let at = match self.offset_at {
            Some(at) => words[at] as usize,
            None => after,
        };
        if at < after || at > words.len() {
            return false;
        }
        let items = &words[at..];
        if (words[self.count_at] as usize).checked_mul(self.stride) != Some(items.len()) {
            return false;
        }
        let mut items = items.chunks_exact(self.stride);
        let Some((at, lo, hi)) = self.item.ordered else {
            return items.all(|words| self.item.accept(words));
        };
        // A loop, not `all`: with the captured `last` the rules above stay run-time data and a list
        // of 4096 stops takes six times as long.
        let mut last = lo;
        for words in items {
            let v = f32::from_bits(words[at]);
            if !(v >= last && v <= hi && self.item.accept(words)) {
                return false;
            }
            last = v;
        }
        true
    }
}

impl FlatRecordStr {
    /// Whether `tail` is exactly `[byte_len, zero_padded_utf8...]` and follows the rules.
    #[inline(always)]
    fn accepts<'a>(&self, tail: &'a [u32], le_bytes: impl FnOnce(&'a [u32]) -> &'a [u8]) -> bool {
        let Some((&len, text)) = tail.split_first() else { return false };
        if len > self.max_bytes || text.len() != flat_op_str_word_len(len as usize) {
            return false;
        }
        let (text, padding) = le_bytes(text).split_at(len as usize);
        padding.iter().all(|b| *b == 0)
            && core::str::from_utf8(text).is_ok()
            && match self.policy {
                None => true,
                Some(FlatStrPolicy::ResourceUri) => resource_uri_allowed(text),
            }
    }
}

/// A descriptor resolved for validation: every word index, stride and bound is a number. Kept in a
/// `static`, it costs what hand-written comparisons cost.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatRecordRules {
    header: Option<HeaderRules>,
    shapes: [Option<ShapeRules>; FLAT_RECORD_MAX_SLOTS],
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct HeaderRules {
    tag_mask: u32,
    reserved_mask: u32,
    /// Bits above the tag that hold enums, and the largest accepted value of each.
    enums: [Option<FlatHeaderField>; FLAT_RECORD_MAX_SLOTS],
}

impl HeaderRules {
    const fn new(h: &FlatRecordHeader) -> Self {
        assert!(h.tag_bits > 0 && h.tag_bits < 32, "a tag has 1 to 31 bits");
        assert!(h.fields.len() <= FLAT_RECORD_MAX_SLOTS, "too many header enums");
        let mut enums = [None; FLAT_RECORD_MAX_SLOTS];
        let mut used = low_bits(h.tag_bits);
        let mut i = 0;
        while i < h.fields.len() {
            let f = h.fields[i];
            assert!(
                f.bits > 0 && f.bits < 32 && f.shift < 32 && f.shift + f.bits <= 32,
                "a header enum fits the header word"
            );
            let mask = low_bits(f.bits) << f.shift;
            assert!(used & mask == 0, "header enums do not overlap");
            assert!(f.max <= low_bits(f.bits), "a header enum can hold its largest value");
            used |= mask;
            enums[i] = Some(f);
            i += 1;
        }
        Self { tag_mask: low_bits(h.tag_bits), reserved_mask: h.reserved_mask(), enums }
    }

    #[inline(always)]
    fn accepts(&self, word: u32) -> bool {
        word & self.reserved_mask == 0
            && self.enums.iter().all(|e| match e {
                Some(e) => e.read(word) <= e.max,
                None => true,
            })
    }
}

impl FlatRecordDesc {
    /// Resolves the descriptor. In a `static` or `const` a descriptor that makes no sense (an
    /// unknown count field, an empty range, a repeated tag, overlapping header bits, more than
    /// [`FLAT_RECORD_MAX_SLOTS`] of anything) does not compile.
    pub const fn rules(&self) -> FlatRecordRules {
        let header = match &self.header {
            None => None,
            Some(h) => Some(HeaderRules::new(h)),
        };
        assert!(!self.shapes.is_empty(), "a record has a shape");
        assert!(self.shapes.len() <= FLAT_RECORD_MAX_SLOTS, "too many shapes");
        assert!(header.is_some() || self.shapes.len() == 1, "a record without header has one shape");
        let start = if header.is_some() { 1 } else { 0 };
        let tag_mask = if let Some(h) = &header { h.tag_mask } else { 0 };
        let mut shapes = [None; FLAT_RECORD_MAX_SLOTS];
        let mut i = 0;
        while i < self.shapes.len() {
            let tag = self.shapes[i].tag;
            assert!(tag & !tag_mask == 0, "a shape's tag fits the header");
            let mut before = 0;
            while before < i {
                assert!(self.shapes[before].tag != tag, "every shape has its own tag");
                before += 1;
            }
            shapes[i] = Some(ShapeRules::new(&self.shapes[i], start));
            i += 1;
        }
        FlatRecordRules { header, shapes }
    }
}

impl FlatRecordRules {
    /// Whether `words` is a well-formed record. `le_bytes` views a tail of `words` as its
    /// little-endian bytes (this crate has no `unsafe` to do it), so strings are checked in place.
    #[inline(always)]
    pub fn accept<'a>(&self, words: &'a [u32], le_bytes: impl FnOnce(&'a [u32]) -> &'a [u8]) -> bool {
        let tag = match &self.header {
            None => 0,
            Some(header) => match words.first() {
                Some(word) if header.accepts(*word) => word & header.tag_mask,
                _ => return false,
            },
        };
        macro_rules! first_with_tag {
            ($($i:literal)*) => {$(
                if let Some(shape) = &self.shapes[$i]
                    && shape.tag == tag
                {
                    return shape.accept(words, le_bytes);
                }
            )*};
        }
        first_with_tag!(0 1 2 3 4 5 6 7);
        false
    }
}

#[cfg(test)]
mod tests;
