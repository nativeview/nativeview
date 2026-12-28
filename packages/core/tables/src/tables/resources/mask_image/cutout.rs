//! Zero-copy `Cutout` mask view ([`CutoutShapesView`], [`CutoutShapesIter`]) and encoding/validation
//! helpers for `NV_MASK_IMAGE_TAG_CUTOUT` (`nv.res.mask_image`).

use nativeview_abi::{
    NV_MASK_CUTOUT_FLAG_CLIP_TO_BOX, NV_MASK_CUTOUT_MAX_SHAPES, NV_MASK_IMAGE_TAG_CUTOUT,
};
use nativeview_codec::{FlatRecordField, FlatRecordShape, FlatRecordTail, FlatRecordWordSlices, flat_record_words};
use nativeview_store::FlatResource;

use crate::shape::{BoxShape, BoxShapeRes, BoxShapeView};

use super::super::{IndexedView, IndexedViewIter};
use super::{header_word, MaskMode};

/// Largest accepted word length of a single `Cutout` `nv.res.box_shape` sub-slice.
pub(super) const MAX_CUTOUT_SHAPE_WORDS: u32 = 4096;

pub(super) const CUTOUT_FLAGS: FlatRecordField =
    FlatRecordField::u32_in("cutout_flags", 0, NV_MASK_CUTOUT_FLAG_CLIP_TO_BOX);
pub(super) const CUTOUT_COUNT: FlatRecordField =
    FlatRecordField::u32_in("cutout_count", 1, NV_MASK_CUTOUT_MAX_SHAPES);

pub(super) const CUTOUT: FlatRecordShape = FlatRecordShape {
    name: "Cutout",
    tag: NV_MASK_IMAGE_TAG_CUTOUT,
    fields: &[CUTOUT_FLAGS, CUTOUT_COUNT],
    tail: FlatRecordTail::WordSlices(FlatRecordWordSlices {
        name: "cutout_shape",
        count: "cutout_count",
        max_slice_words: MAX_CUTOUT_SHAPE_WORDS,
    }),
};

pub(super) const CUTOUT_MAX_WORDS: usize = 1
    + flat_record_words(CUTOUT.fields)
    + NV_MASK_CUTOUT_MAX_SHAPES as usize * (1 + MAX_CUTOUT_SHAPE_WORDS as usize);

/// Zero-copy borrowed view over `1..=64` cutout [`BoxShapeView`] slices inside a validated
/// `nv.res.mask_image` `Cutout` record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutoutShapesView<'a> {
    pub(super) record: &'a [u32],
    pub(super) table_words: usize,
    pub(super) count: usize,
}

impl<'a> CutoutShapesView<'a> {
    /// Returns the number of cutout shapes (`1..=64`).
    #[inline(always)]
    pub const fn len(self) -> usize {
        self.count
    }

    /// Returns `true` when there are no cutout shapes.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.count == 0
    }

    /// Returns the raw validated `nv.res.box_shape` word slice for cutout `index`.
    #[inline]
    pub fn get_words(self, index: usize) -> Option<&'a [u32]> {
        if index >= self.count {
            return None;
        }
        let start = if index == 0 {
            self.table_words + self.count
        } else {
            self.record[self.table_words + index - 1] as usize
        };
        let end = self.record[self.table_words + index] as usize;
        self.record.get(start..end)
    }

    /// Decodes cutout `index` into a zero-copy [`BoxShapeView`], or `None` if out of bounds.
    #[inline]
    pub fn get(self, index: usize) -> Option<BoxShapeView<'a>> {
        self.get_words(index).map(BoxShapeRes::view_words)
    }

    /// Zero-allocation iterator over all cutout [`BoxShapeView`]s.
    #[inline]
    pub fn iter(self) -> CutoutShapesIter<'a> {
        IndexedViewIter::new(self)
    }

    /// Materializes all cutout shapes into an owned `Vec<BoxShape>`.
    pub fn to_vec(self) -> Vec<BoxShape> {
        self.iter().map(BoxShapeView::to_owned).collect()
    }
}

impl<'a> IndexedView for CutoutShapesView<'a> {
    type Item = BoxShapeView<'a>;

    #[inline(always)]
    fn view_len(self) -> usize {
        self.count
    }

    #[inline]
    fn view_get(self, index: usize) -> Option<Self::Item> {
        self.get(index)
    }
}

/// Zero-allocation `ExactSizeIterator + DoubleEndedIterator` over [`CutoutShapesView`].
pub type CutoutShapesIter<'a> = IndexedViewIter<CutoutShapesView<'a>>;

/// Appends a `Cutout` mask; leaves `out` untouched and unreserved when any shape is invalid.
pub(super) fn write_cutout(
    out: &mut Vec<u32>,
    mode: MaskMode,
    shapes: &[BoxShape],
    clip_to_box: bool,
) -> bool {
    let count = shapes.len();
    if count == 0 || count > NV_MASK_CUTOUT_MAX_SHAPES as usize {
        return false;
    }
    if shapes.iter().any(BoxShape::is_none) {
        return false;
    }
    let mut data = Vec::new();
    let mut lens = [0usize; NV_MASK_CUTOUT_MAX_SHAPES as usize];
    for (i, shape) in shapes.iter().enumerate() {
        let before = data.len();
        if !BoxShapeRes(shape.clone()).write_words(&mut data) {
            return false;
        }
        let slen = data.len() - before;
        if slen == 0 || slen > MAX_CUTOUT_SHAPE_WORDS as usize {
            return false;
        }
        lens[i] = slen;
    }
    let table_words = 1 + flat_record_words(CUTOUT.fields);
    out.reserve(table_words + count + data.len());
    out.push(header_word(&CUTOUT, mode));
    out.push(if clip_to_box { NV_MASK_CUTOUT_FLAG_CLIP_TO_BOX } else { 0 });
    out.push(count as u32);
    let mut end = table_words + count;
    for &slen in &lens[..count] {
        end += slen;
        out.push(end as u32);
    }
    out.extend_from_slice(&data);
    true
}

/// Validates every embedded `nv.res.box_shape` sub-slice of a structurally valid `Cutout` record.
#[inline]
pub(super) fn validate_cutout_slices(words: &[u32]) -> bool {
    let count = words[2] as usize;
    let mut prev = 3 + count;
    for i in 0..count {
        let end = words[3 + i] as usize;
        let slice = &words[prev..end];
        if !BoxShapeRes::validate(slice) || slice[0] == 0 {
            return false;
        }
        prev = end;
    }
    true
}
