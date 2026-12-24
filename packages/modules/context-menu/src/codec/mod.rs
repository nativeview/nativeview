//! Zero-copy flat-word encoding, strict validation, and borrowed views for
//! [`ContextMenuSpec`] (`nv.res.context_menu_spec`) and [`ContextMenuDeferred`]
//! (`nv.res.context_menu_deferred`, wire v3).

mod accessories;
mod deferred;
mod elements;

use nativeview_abi::{Key64, NodeId};
use nativeview_store::{
    FlatResource, ValidatedWords, read_str_words_unchecked, validate_str_words, write_str_words,
};

use crate::types::{
    CONTEXT_MENU_ACCESSORY_WORDS, CONTEXT_MENU_MAX_ACCESSORIES, CONTEXT_MENU_MAX_STR_BYTES,
    CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES, CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW,
    CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW_BG_COLOR, CONTEXT_MENU_SPEC_HEADER_WORDS,
    CONTEXT_MENU_WIRE_VERSION, ContextMenuSpec, MenuElementSize, PreviewCommitStyle,
    PreviewConfig, PreviewSize, SPEC_FLAGS_ALL,
};

pub use accessories::{
    ContextMenuAccessoriesIter, ContextMenuAccessoriesView, ContextMenuAccessoryRef,
};
pub use deferred::ContextMenuDeferredView;
pub use elements::{ContextMenuElementRef, ContextMenuItemsIter, ContextMenuItemsView};
pub(crate) use elements::{skip_element, skip_str_words, validate_elements, write_elements};

/// Zero-copy, zero-allocation borrowed view over a validated [`ContextMenuSpec`] word buffer.
#[derive(Debug, Clone, Copy)]
pub struct ContextMenuSpecView<'a> {
    words: &'a [u32],
}

impl<'a> ContextMenuSpecView<'a> {
    /// Underlying validated `u32` word slice.
    #[inline]
    pub const fn as_words(&self) -> &'a [u32] {
        self.words
    }

    #[inline]
    fn accessory_word_end(&self) -> usize {
        let count = self.words.get(2).copied().unwrap_or(0) as usize;
        CONTEXT_MENU_SPEC_HEADER_WORDS + count * CONTEXT_MENU_ACCESSORY_WORDS
    }

    /// Preferred element layout size hint for top-level menu items.
    #[inline]
    pub fn preferred_element_size(&self) -> MenuElementSize {
        self.words
            .get(3)
            .and_then(|&w| MenuElementSize::try_from_u8(w as u8))
            .unwrap_or(MenuElementSize::Default)
    }

    /// Top-level menu header title (empty when untitled).
    #[inline]
    pub fn title(&self) -> &'a str {
        let mut pos = self.accessory_word_end();
        // SAFETY: `ContextMenuSpecView` is constructed exclusively from `ValidatedWords`.
        unsafe { read_str_words_unchecked(self.words, &mut pos) }.unwrap_or("")
    }

    /// Optional [`PreviewConfig`] encoded in the spec header.
    #[inline]
    pub fn preview(&self) -> Option<PreviewConfig> {
        let flags = *self.words.get(1)?;
        if (flags & CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW) == 0 {
            return None;
        }
        let raw_custom = *self.words.get(4)?;
        let raw_target = *self.words.get(5)?;
        let width = f32::from_bits(*self.words.get(6)?);
        let height = f32::from_bits(*self.words.get(7)?);
        let border_radius = f32::from_bits(*self.words.get(8)?);
        let raw_bg = *self.words.get(9)?;
        let meta = *self.words.get(10)?;
        let commit_style = PreviewCommitStyle::try_from_u8((meta & 0xFF) as u8)?;
        let size_mode = PreviewSize::try_from_u8(((meta >> 8) & 0xFF) as u8)?;
        let background_color =
            ((flags & CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW_BG_COLOR) != 0).then_some(raw_bg);
        Some(PreviewConfig {
            custom_node_id: NodeId::from_raw(raw_custom),
            target_node_id: NodeId::from_raw(raw_target),
            width,
            height,
            border_radius,
            background_color,
            commit_style,
            size_mode,
        })
    }

    /// Zero-copy, O(1) slice-backed view over attached [`crate::MenuAccessory`] records.
    #[inline]
    pub fn accessories(&self) -> ContextMenuAccessoriesView<'a> {
        let flags = self.words.get(1).copied().unwrap_or(0);
        if (flags & CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES) == 0 {
            return ContextMenuAccessoriesView::EMPTY;
        }
        let end = self.accessory_word_end();
        match self.words.get(CONTEXT_MENU_SPEC_HEADER_WORDS..end) {
            Some(words) => ContextMenuAccessoriesView { words },
            None => ContextMenuAccessoriesView::EMPTY,
        }
    }

    /// Zero-copy view over top-level menu items.
    #[inline]
    pub fn items(&self) -> ContextMenuItemsView<'a> {
        let mut pos = self.accessory_word_end();
        if skip_str_words(self.words, &mut pos).is_none() {
            return ContextMenuItemsView {
                words: self.words,
                start: self.words.len(),
                count: 0,
            };
        }
        let count = self.words.get(pos).copied().unwrap_or(0) as usize;
        ContextMenuItemsView {
            words: self.words,
            start: pos + 1,
            count,
        }
    }
}

impl FlatResource for ContextMenuSpec {
    const KIND: Key64 = Key64::of("nv.res.context_menu_spec");

    type View<'a> = ContextMenuSpecView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let start = out.len();
        let mut flags = 0u32;
        let preview = match self.preview {
            Some(p) => {
                if !p.width.is_finite()
                    || p.width < 0.0
                    || !p.height.is_finite()
                    || p.height < 0.0
                    || !p.border_radius.is_finite()
                {
                    return false;
                }
                flags |= CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW;
                if p.background_color.is_some() {
                    flags |= CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW_BG_COLOR;
                }
                p
            }
            None => PreviewConfig::default(),
        };
        if self.accessories.len() > CONTEXT_MENU_MAX_ACCESSORIES {
            return false;
        }
        if !self.accessories.is_empty() {
            flags |= CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES;
        }
        let pv_meta = (preview.commit_style as u32) | ((preview.size_mode as u32) << 8);
        out.push(CONTEXT_MENU_WIRE_VERSION);
        out.push(flags);
        out.push(self.accessories.len() as u32);
        out.push(self.preferred_element_size as u32);
        out.push(preview.custom_node_id.map_or(0, NodeId::raw));
        out.push(preview.target_node_id.map_or(0, NodeId::raw));
        out.push(preview.width.to_bits());
        out.push(preview.height.to_bits());
        out.push(preview.border_radius.to_bits());
        out.push(preview.background_color.unwrap_or(0));
        out.push(pv_meta);

        if !accessories::write_accessories(&self.accessories, out) {
            out.truncate(start);
            return false;
        }
        if !write_str_words(out, &self.title, CONTEXT_MENU_MAX_STR_BYTES) {
            out.truncate(start);
            return false;
        }
        out.push(self.items.len() as u32);
        let mut total = 0usize;
        if !write_elements(&self.items, 0, &mut total, true, out) {
            out.truncate(start);
            return false;
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        if words.len() < CONTEXT_MENU_SPEC_HEADER_WORDS + 2
            || words[0] != CONTEXT_MENU_WIRE_VERSION
        {
            return false;
        }
        let flags = words[1];
        if (flags & !SPEC_FLAGS_ALL) != 0 {
            return false;
        }
        let has_preview = (flags & CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW) != 0;
        let has_pv_bg = (flags & CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW_BG_COLOR) != 0;
        if has_pv_bg && !has_preview {
            return false;
        }
        let acc_count = words[2] as usize;
        let has_acc = (flags & CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES) != 0;
        if acc_count > CONTEXT_MENU_MAX_ACCESSORIES
            || (!has_acc && acc_count != 0)
            || (has_acc && acc_count == 0)
        {
            return false;
        }
        if words[3] > MenuElementSize::Large as u32 {
            return false;
        }
        let width = f32::from_bits(words[6]);
        let height = f32::from_bits(words[7]);
        let radius = f32::from_bits(words[8]);
        let pv_meta = words[10];
        let commit_raw = pv_meta & 0xFF;
        let size_mode_raw = (pv_meta >> 8) & 0xFF;
        let pv_reserved = pv_meta >> 16;
        if !width.is_finite()
            || width < 0.0
            || !height.is_finite()
            || height < 0.0
            || !radius.is_finite()
            || commit_raw > PreviewCommitStyle::Pop as u32
            || size_mode_raw > PreviewSize::Stretch as u32
            || pv_reserved != 0
        {
            return false;
        }
        let mut pos = CONTEXT_MENU_SPEC_HEADER_WORDS;
        if !accessories::validate_accessories(words, pos, acc_count) {
            return false;
        }
        pos += acc_count * CONTEXT_MENU_ACCESSORY_WORDS;
        if !validate_str_words(words, &mut pos, CONTEXT_MENU_MAX_STR_BYTES) {
            return false;
        }
        let Some(&item_count) = words.get(pos) else {
            return false;
        };
        pos += 1;
        let mut total = 0usize;
        if !validate_elements(words, &mut pos, item_count as usize, 0, &mut total, true) {
            return false;
        }
        pos == words.len()
    }

    #[inline]
    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        ContextMenuSpecView {
            words: words.as_slice(),
        }
    }
}
