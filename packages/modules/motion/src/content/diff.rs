//! [`GlyphDiff`]: aligns the grapheme clusters of a text before and after a content change into
//! stable [`GlyphSlot`]s (kept, replaced, inserted, removed), the input of every content
//! transition.

use core::cmp::Ordering;
use core::ops::Range;

use unicode_bidi::{bidi_class, BidiClass};
use unicode_segmentation::UnicodeSegmentation;

/// How a [`GlyphDiff`] pairs the graphemes of the old text with those of the new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SlotAlignment {
    /// The whole text is one slot.
    Whole,
    /// Minimal edit alignment of graphemes: equal graphemes stay, others are replaced in place,
    /// inserted, or removed (ties pair graphemes from the end of the text).
    #[default]
    Glyphs,
    /// Place-value alignment for formatted numbers: the part from the first to the last digit
    /// pairs graphemes from the right (units with units, tens with tens, so `999` → `1,000` rolls
    /// three digits and inserts `1,`); the text before and after it aligns like
    /// [`Self::Glyphs`].
    Numeric,
}

/// Stable identity of one grapheme slot across content changes.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SlotId(pub u32);

/// What happened to a slot in the last [`GlyphDiff::update`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlotChange {
    /// Same grapheme as before.
    Kept,
    /// The slot existed and now shows a different grapheme.
    Replaced,
    /// The slot is new.
    Inserted,
}

/// One grapheme cluster of the current text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyphSlot {
    /// Identity, kept for as long as the slot exists.
    pub id: SlotId,
    /// Byte range of the grapheme in [`GlyphDiff::text`].
    pub range: Range<usize>,
    /// What the last update did to it.
    pub change: SlotChange,
}

/// Longest text (in graphemes) aligned glyph by glyph; longer texts are one slot.
pub const MAX_ALIGNED_GRAPHEMES: usize = 96;

/// Aligns successive versions of one text into [`GlyphSlot`]s, reusing its buffers.
///
/// ```rust
/// use nativeview_motion::content::{GlyphDiff, SlotAlignment, SlotChange};
///
/// let mut diff = GlyphDiff::new(SlotAlignment::Numeric);
/// diff.update("999");
/// let before: Vec<_> = diff.slots().iter().map(|s| s.id).collect();
/// diff.update("1,000");
/// let changes: Vec<_> = diff.slots().iter().map(|s| s.change).collect();
/// assert_eq!(
///     changes,
///     [SlotChange::Inserted, SlotChange::Inserted, SlotChange::Replaced, SlotChange::Replaced, SlotChange::Replaced]
/// );
/// // The three digits keep their slots (units with units).
/// assert_eq!(diff.slots()[2..].iter().map(|s| s.id).collect::<Vec<_>>(), before);
/// ```
#[derive(Debug, Default)]
pub struct GlyphDiff {
    alignment: SlotAlignment,
    /// Whether the current text is one slot.
    whole: bool,
    text: String,
    slots: Vec<GlyphSlot>,
    removed: Vec<(SlotId, usize)>,
    next_id: SlotId,
    // Scratch.
    old_text: String,
    old_slots: Vec<GlyphSlot>,
    graphemes: Vec<Range<usize>>,
    pairs: Vec<Pair>,
    cost: Vec<u16>,
}

/// One alignment step: old grapheme `i` and/or new grapheme `j`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pair {
    Both(usize, usize),
    Old(usize),
    New(usize),
}

impl GlyphDiff {
    /// An empty text aligned with `alignment`.
    pub fn new(alignment: SlotAlignment) -> Self {
        Self { alignment, ..Self::default() }
    }

    /// The alignment.
    #[inline]
    pub fn alignment(&self) -> SlotAlignment {
        self.alignment
    }

    /// The current text.
    #[inline]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The current slots, in text order.
    #[inline]
    pub fn slots(&self) -> &[GlyphSlot] {
        &self.slots
    }

    /// The grapheme of `slot`.
    #[inline]
    pub fn glyph(&self, slot: &GlyphSlot) -> &str {
        &self.text[slot.range.clone()]
    }

    /// Slots the last update removed, in text order, each with the index of the current slot it
    /// stood before ([`Self::slots`]`.len()` at the end).
    #[inline]
    pub fn removed(&self) -> &[(SlotId, usize)] {
        &self.removed
    }

    /// Whether any slot was inserted, replaced, or removed by the last update.
    pub fn changed(&self) -> bool {
        !self.removed.is_empty() || self.slots.iter().any(|s| s.change != SlotChange::Kept)
    }

    /// Aligns `text` with the current text and makes it current. Returns [`Self::changed`].
    pub fn update(&mut self, text: &str) -> bool {
        self.removed.clear();
        if self.text == text {
            for s in &mut self.slots {
                s.change = SlotChange::Kept;
            }
            return false;
        }
        core::mem::swap(&mut self.text, &mut self.old_text);
        core::mem::swap(&mut self.slots, &mut self.old_slots);
        self.text.clear();
        self.text.push_str(text);
        self.slots.clear();
        self.graphemes.clear();
        self.graphemes.extend(text.grapheme_indices(true).map(|(i, g)| i..i + g.len()));
        let was_whole = self.whole;
        self.whole = self.alignment == SlotAlignment::Whole
            || self.graphemes.len() > MAX_ALIGNED_GRAPHEMES
            || needs_whole_slot(text);
        if was_whole != self.whole && !self.old_slots.is_empty() {
            // One slot for the old text and one per grapheme for the new (or the reverse): the
            // old slots leave and the new ones arrive.
            if self.whole {
                self.align_whole(false);
            } else {
                self.pairs.clear();
                self.pairs.extend((0..self.old_slots.len()).map(Pair::Old));
                self.pairs.extend((0..self.graphemes.len()).map(Pair::New));
                self.apply_pairs();
            }
        } else if self.whole {
            self.align_whole(true);
        } else {
            self.align_glyphs();
        }
        self.changed()
    }

    fn fresh_id(&mut self) -> SlotId {
        let id = self.next_id;
        self.next_id = SlotId(self.next_id.0.wrapping_add(1));
        id
    }

    /// One slot for the whole text; with `keep`, the previous whole slot keeps its identity.
    fn align_whole(&mut self, keep: bool) {
        let kept = if keep && !self.text.is_empty() { self.old_slots.first().map(|s| s.id) } else { None };
        for s in &self.old_slots {
            if Some(s.id) != kept {
                self.removed.push((s.id, 0));
            }
        }
        if self.text.is_empty() {
            return;
        }
        let (id, change) = match kept {
            Some(id) => (id, SlotChange::Replaced),
            None => (self.fresh_id(), SlotChange::Inserted),
        };
        self.slots.push(GlyphSlot { id, range: 0..self.text.len(), change });
    }

    fn align_glyphs(&mut self) {
        self.pairs.clear();
        let (old_n, new_n) = (self.old_slots.len(), self.graphemes.len());
        let numeric_body = match self.alignment {
            SlotAlignment::Numeric => {
                let old = digit_span(old_n, |i| &self.old_text[self.old_slots[i].range.clone()]);
                old.zip(digit_span(new_n, |j| &self.text[self.graphemes[j].clone()]))
            }
            _ => None,
        };
        match numeric_body {
            Some((old_body, new_body)) => {
                self.align_edit(0..old_body.start, 0..new_body.start);
                // Place value: pair from the right (units with units), in text order.
                let (ol, nl) = (old_body.len(), new_body.len());
                for from_right in (0..ol.max(nl)).rev() {
                    let o = (from_right < ol).then(|| old_body.end - 1 - from_right);
                    let n = (from_right < nl).then(|| new_body.end - 1 - from_right);
                    self.pairs.push(match (o, n) {
                        (Some(i), Some(j)) => Pair::Both(i, j),
                        (Some(i), None) => Pair::Old(i),
                        (None, Some(j)) => Pair::New(j),
                        (None, None) => unreachable!("from_right < max(ol, nl)"),
                    });
                }
                self.align_edit(old_body.end..old_n, new_body.end..new_n);
            }
            None => self.align_edit(0..old_n, 0..new_n),
        }
        self.apply_pairs();
    }

    /// Minimal edit alignment of old graphemes `a` with new graphemes `b`: an equal pair costs
    /// 0, a replacement, insertion, or removal 1. Backtracking from the end prefers pairs, so ties
    /// align from the end of the text. Appends the steps to `self.pairs` in text order.
    fn align_edit(&mut self, a: Range<usize>, b: Range<usize>) {
        let (n, m) = (a.len(), b.len());
        let w = m + 1;
        self.cost.clear();
        self.cost.resize((n + 1) * w, 0);
        for i in 0..=n {
            for j in 0..=m {
                self.cost[i * w + j] = match (i, j) {
                    (0, j) => j as u16,
                    (i, 0) => i as u16,
                    _ => {
                        let sub = self.cost[(i - 1) * w + j - 1] + u16::from(!self.same(a.start + i - 1, b.start + j - 1));
                        sub.min(self.cost[(i - 1) * w + j] + 1).min(self.cost[i * w + j - 1] + 1)
                    }
                };
            }
        }
        let start = self.pairs.len();
        let (mut i, mut j) = (n, m);
        while i > 0 || j > 0 {
            let here = self.cost[i * w + j];
            if i > 0 && j > 0 {
                let sub = self.cost[(i - 1) * w + j - 1] + u16::from(!self.same(a.start + i - 1, b.start + j - 1));
                if sub == here {
                    self.pairs.push(Pair::Both(a.start + i - 1, b.start + j - 1));
                    i -= 1;
                    j -= 1;
                    continue;
                }
            }
            if i > 0 && self.cost[(i - 1) * w + j] + 1 == here {
                self.pairs.push(Pair::Old(a.start + i - 1));
                i -= 1;
            } else {
                self.pairs.push(Pair::New(b.start + j - 1));
                j -= 1;
            }
        }
        self.pairs[start..].reverse();
    }

    /// Whether old grapheme `i` equals new grapheme `j`.
    #[inline]
    fn same(&self, i: usize, j: usize) -> bool {
        self.old_text[self.old_slots[i].range.clone()] == self.text[self.graphemes[j].clone()]
    }

    fn apply_pairs(&mut self) {
        for k in 0..self.pairs.len() {
            match self.pairs[k] {
                Pair::Both(i, j) => {
                    let change = if self.same(i, j) { SlotChange::Kept } else { SlotChange::Replaced };
                    let id = self.old_slots[i].id;
                    self.slots.push(GlyphSlot { id, range: self.graphemes[j].clone(), change });
                }
                Pair::Old(i) => self.removed.push((self.old_slots[i].id, self.slots.len())),
                Pair::New(j) => {
                    let id = self.fresh_id();
                    self.slots.push(GlyphSlot { id, range: self.graphemes[j].clone(), change: SlotChange::Inserted });
                }
            }
        }
    }
}

/// Whether a grapheme is a digit (its first scalar is a numeric character).
#[inline]
fn is_digit(g: &str) -> bool {
    g.chars().next().is_some_and(char::is_numeric)
}

/// Indices of the first through the last digit among `len` graphemes.
fn digit_span<'a>(len: usize, glyph: impl Fn(usize) -> &'a str) -> Option<Range<usize>> {
    let first = (0..len).position(|i| is_digit(glyph(i)))?;
    let last = (0..len).rposition(|i| is_digit(glyph(i)))?;
    Some(first..last + 1)
}

/// Text whose graphemes cannot be laid out one by one in logical order: right-to-left letters
/// and explicit bidi controls reorder glyphs visually.
pub fn needs_whole_slot(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            bidi_class(c),
            BidiClass::R | BidiClass::AL | BidiClass::RLE | BidiClass::RLO | BidiClass::RLI | BidiClass::FSI
        )
    })
}

/// Whether `new` is a larger number than `old`, from their digits: a leading minus sign (`-` or
/// `U+2212`) negates, more significant digits win, and equal digit strings count as increasing.
///
/// Every digit counts, separators do not, so the fraction must keep its number of digits (as
/// currency formatting does); pass the numeric values to
/// [`crate::content::ContentTransition`] when it does not.
///
/// ```rust
/// use nativeview_motion::content::counts_up;
///
/// assert!(counts_up("£32.50", "£47.25"));
/// assert!(!counts_up("1,000", "999"));
/// assert!(counts_up("-5", "3"));
/// assert!(!counts_up("-5", "-7"));
/// ```
pub fn counts_up(old: &str, new: &str) -> bool {
    compare_numbers(new, old) != Ordering::Less
}

fn compare_numbers(a: &str, b: &str) -> Ordering {
    let (neg_a, neg_b) = (is_negative(a), is_negative(b));
    match (neg_a, neg_b) {
        (false, true) => return Ordering::Greater,
        (true, false) => return Ordering::Less,
        _ => {}
    }
    let magnitude = compare_digits(a, b);
    if neg_a { magnitude.reverse() } else { magnitude }
}

/// A minus sign before the first digit with no letter after it (`-£5`, `£ -5`; not `a-b 5`).
fn is_negative(s: &str) -> bool {
    let prefix = s.split(char::is_numeric).next().unwrap_or("");
    s.contains(char::is_numeric)
        && prefix
            .rfind(['-', '\u{2212}'])
            .is_some_and(|at| !prefix[at..].chars().skip(1).any(char::is_alphabetic))
}

/// Decimal value of a digit character (ASCII and the common Unicode decimal digit blocks).
fn digit_value(c: char) -> Option<u32> {
    const ZEROS: [u32; 7] = [0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xFF10];
    let cp = c as u32;
    ZEROS.iter().find_map(|&z| (cp >= z && cp < z + 10).then(|| cp - z))
}

fn compare_digits(a: &str, b: &str) -> Ordering {
    let digits = |s: &str| s.chars().filter_map(digit_value).skip_while(|&d| d == 0).collect::<Vec<_>>();
    let (a, b) = (digits(a), digits(b));
    a.len().cmp(&b.len()).then_with(|| a.cmp(&b))
}
