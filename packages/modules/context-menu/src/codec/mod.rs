//! Zero-copy flat-word encoding, strict validation, and borrowed views for
//! [`ContextMenuSpec`] (`nv.res.context_menu_spec`) and [`ContextMenuDeferred`]
//! (`nv.res.context_menu_deferred`).

mod accessories;
mod deferred;

use nativeview_abi::{Key64, NodeId};
use nativeview_store::{
    FlatResource, ValidatedWords, padded_word_len, read_str_words_unchecked, validate_str_words,
    write_str_words,
};

use crate::types::{
    CONTEXT_MENU_ACCESSORY_WORDS, CONTEXT_MENU_ELEMENT_ACTION, CONTEXT_MENU_ELEMENT_DEFERRED,
    CONTEXT_MENU_ELEMENT_SEPARATOR, CONTEXT_MENU_ELEMENT_SUBMENU, CONTEXT_MENU_MAX_ACCESSORIES,
    CONTEXT_MENU_MAX_DEPTH, CONTEXT_MENU_MAX_ITEMS, CONTEXT_MENU_MAX_STR_BYTES,
    CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES, CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW,
    CONTEXT_MENU_SPEC_HEADER_WORDS, CONTEXT_MENU_WIRE_VERSION, ContextMenuItem, ContextMenuSpec,
    MenuActionAttributes, MenuItemState, MenuSubmenuOptions, PreviewCommitStyle, PreviewConfig,
    SPEC_FLAGS_ALL,
};

pub use accessories::{
    ContextMenuAccessoriesIter, ContextMenuAccessoriesView, ContextMenuAccessoryRef,
};
pub use deferred::ContextMenuDeferredView;

/// Zero-copy borrowed reference to one encoded menu element inside [`ContextMenuSpecView`] or
/// [`ContextMenuDeferredView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextMenuElementRef<'a> {
    /// Action leaf.
    Action {
        /// Action identifier.
        id: u32,
        /// Action title.
        title: &'a str,
        /// Optional non-empty subtitle.
        subtitle: Option<&'a str>,
        /// Optional non-empty icon name.
        icon: Option<&'a str>,
        /// Action attribute bitflags.
        attributes: MenuActionAttributes,
        /// Tri-state checkmark state.
        state: MenuItemState,
    },
    /// Nested submenu.
    Submenu {
        /// Submenu identifier.
        id: u32,
        /// Submenu title.
        title: &'a str,
        /// Optional non-empty subtitle.
        subtitle: Option<&'a str>,
        /// Optional non-empty icon name.
        icon: Option<&'a str>,
        /// Submenu option bitflags.
        options: MenuSubmenuOptions,
        /// Zero-copy view over child items.
        children: ContextMenuItemsView<'a>,
    },
    /// Visual separator.
    Separator,
    /// Async deferred placeholder.
    Deferred {
        /// Deferred placeholder identifier.
        deferred_id: u32,
    },
}

/// Zero-copy, zero-allocation borrowed list of sibling elements inside a validated flat buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextMenuItemsView<'a> {
    pub(crate) words: &'a [u32],
    pub(crate) start: usize,
    pub(crate) count: usize,
}

impl<'a> ContextMenuItemsView<'a> {
    /// Number of direct child items in this list.
    #[inline]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Returns `true` when this list has zero items.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns a zero-allocation iterator over direct child items.
    #[inline]
    pub const fn iter(&self) -> ContextMenuItemsIter<'a> {
        ContextMenuItemsIter {
            words: self.words,
            pos: self.start,
            remaining: self.count,
        }
    }
}

impl<'a> IntoIterator for ContextMenuItemsView<'a> {
    type Item = ContextMenuElementRef<'a>;
    type IntoIter = ContextMenuItemsIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Zero-allocation iterator over one level of [`ContextMenuItemsView`].
#[derive(Debug, Clone)]
pub struct ContextMenuItemsIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

#[inline]
fn opt_non_empty(s: &str) -> Option<&str> {
    (!s.is_empty()).then_some(s)
}

fn skip_str_words(words: &[u32], pos: &mut usize) -> Option<()> {
    let byte_len = *words.get(*pos)? as usize;
    *pos = pos.checked_add(1)?.checked_add(padded_word_len(byte_len))?;
    Some(())
}

pub(crate) fn skip_element(words: &[u32], pos: &mut usize) -> Option<()> {
    let kind = *words.get(*pos)?;
    *pos = pos.checked_add(1)?;
    match kind {
        CONTEXT_MENU_ELEMENT_ACTION => {
            *pos = pos.checked_add(3)?;
            skip_str_words(words, pos)?;
            skip_str_words(words, pos)?;
            skip_str_words(words, pos)?;
            Some(())
        }
        CONTEXT_MENU_ELEMENT_SUBMENU => {
            *pos = pos.checked_add(2)?;
            let child_count = *words.get(*pos)? as usize;
            *pos = pos.checked_add(1)?;
            skip_str_words(words, pos)?;
            skip_str_words(words, pos)?;
            skip_str_words(words, pos)?;
            for _ in 0..child_count {
                skip_element(words, pos)?;
            }
            Some(())
        }
        CONTEXT_MENU_ELEMENT_SEPARATOR => Some(()),
        CONTEXT_MENU_ELEMENT_DEFERRED => {
            *pos = pos.checked_add(1)?;
            Some(())
        }
        _ => None,
    }
}

impl<'a> Iterator for ContextMenuItemsIter<'a> {
    type Item = ContextMenuElementRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let kind = *self.words.get(self.pos)?;
        self.pos += 1;
        self.remaining -= 1;
        match kind {
            CONTEXT_MENU_ELEMENT_ACTION => {
                let id = *self.words.get(self.pos)?;
                let attrs = MenuActionAttributes(*self.words.get(self.pos + 1)?);
                let state = MenuItemState::try_from_u8(*self.words.get(self.pos + 2)? as u8)?;
                self.pos += 3;
                // SAFETY: `ContextMenuItemsView` is only built from validated `ContextMenuSpec`
                // or `ContextMenuDeferred` words where every string passed `validate_str_words`.
                let title = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
                // SAFETY: Same validated invariant.
                let subtitle = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
                // SAFETY: Same validated invariant.
                let icon = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
                Some(ContextMenuElementRef::Action {
                    id,
                    title,
                    subtitle: opt_non_empty(subtitle),
                    icon: opt_non_empty(icon),
                    attributes: attrs,
                    state,
                })
            }
            CONTEXT_MENU_ELEMENT_SUBMENU => {
                let id = *self.words.get(self.pos)?;
                let options = MenuSubmenuOptions(*self.words.get(self.pos + 1)?);
                let child_count = *self.words.get(self.pos + 2)? as usize;
                self.pos += 3;
                // SAFETY: `ContextMenuItemsView` is only built from validated resource words.
                let title = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
                // SAFETY: Same validated invariant.
                let subtitle = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
                // SAFETY: Same validated invariant.
                let icon = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
                let child_start = self.pos;
                for _ in 0..child_count {
                    skip_element(self.words, &mut self.pos)?;
                }
                Some(ContextMenuElementRef::Submenu {
                    id,
                    title,
                    subtitle: opt_non_empty(subtitle),
                    icon: opt_non_empty(icon),
                    options,
                    children: ContextMenuItemsView {
                        words: self.words,
                        start: child_start,
                        count: child_count,
                    },
                })
            }
            CONTEXT_MENU_ELEMENT_SEPARATOR => Some(ContextMenuElementRef::Separator),
            CONTEXT_MENU_ELEMENT_DEFERRED => {
                let deferred_id = *self.words.get(self.pos)?;
                self.pos += 1;
                Some(ContextMenuElementRef::Deferred { deferred_id })
            }
            _ => None,
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for ContextMenuItemsIter<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.remaining
    }
}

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
        let raw_node = *self.words.get(3)?;
        let width = f32::from_bits(*self.words.get(4)?);
        let height = f32::from_bits(*self.words.get(5)?);
        let border_radius = f32::from_bits(*self.words.get(6)?);
        let commit_style = PreviewCommitStyle::try_from_u8(*self.words.get(7)? as u8)?;
        Some(PreviewConfig {
            custom_node_id: NodeId::from_raw(raw_node),
            width,
            height,
            border_radius,
            commit_style,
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

pub(crate) fn write_elements(
    items: &[ContextMenuItem],
    depth: usize,
    total: &mut usize,
    allow_deferred: bool,
    out: &mut Vec<u32>,
) -> bool {
    if depth > CONTEXT_MENU_MAX_DEPTH {
        return false;
    }
    for item in items {
        *total += 1;
        if *total > CONTEXT_MENU_MAX_ITEMS {
            return false;
        }
        match item {
            ContextMenuItem::Action(act) => {
                if (act.attributes.0 & !MenuActionAttributes::ALL_BITS) != 0 {
                    return false;
                }
                out.push(CONTEXT_MENU_ELEMENT_ACTION);
                out.push(act.id);
                out.push(act.attributes.0);
                out.push(act.state as u32);
                let sub = act.subtitle.as_deref().unwrap_or("");
                let icon = act.icon.as_deref().unwrap_or("");
                if !write_str_words(out, &act.title, CONTEXT_MENU_MAX_STR_BYTES)
                    || !write_str_words(out, sub, CONTEXT_MENU_MAX_STR_BYTES)
                    || !write_str_words(out, icon, CONTEXT_MENU_MAX_STR_BYTES)
                {
                    return false;
                }
            }
            ContextMenuItem::Submenu(sub) => {
                if (sub.options.0 & !MenuSubmenuOptions::ALL_BITS) != 0
                    || depth + 1 > CONTEXT_MENU_MAX_DEPTH
                {
                    return false;
                }
                out.push(CONTEXT_MENU_ELEMENT_SUBMENU);
                out.push(sub.id);
                out.push(sub.options.0);
                out.push(sub.items.len() as u32);
                let subtitle = sub.subtitle.as_deref().unwrap_or("");
                let icon = sub.icon.as_deref().unwrap_or("");
                if !write_str_words(out, &sub.title, CONTEXT_MENU_MAX_STR_BYTES)
                    || !write_str_words(out, subtitle, CONTEXT_MENU_MAX_STR_BYTES)
                    || !write_str_words(out, icon, CONTEXT_MENU_MAX_STR_BYTES)
                {
                    return false;
                }
                if !write_elements(&sub.items, depth + 1, total, allow_deferred, out) {
                    return false;
                }
            }
            ContextMenuItem::Separator => {
                out.push(CONTEXT_MENU_ELEMENT_SEPARATOR);
            }
            ContextMenuItem::Deferred { deferred_id } => {
                if !allow_deferred {
                    return false;
                }
                out.push(CONTEXT_MENU_ELEMENT_DEFERRED);
                out.push(*deferred_id);
            }
        }
    }
    true
}

pub(crate) fn validate_elements(
    words: &[u32],
    pos: &mut usize,
    count: usize,
    depth: usize,
    total: &mut usize,
    allow_deferred: bool,
) -> bool {
    if depth > CONTEXT_MENU_MAX_DEPTH {
        return false;
    }
    for _ in 0..count {
        *total += 1;
        if *total > CONTEXT_MENU_MAX_ITEMS {
            return false;
        }
        let Some(&kind) = words.get(*pos) else {
            return false;
        };
        *pos += 1;
        match kind {
            CONTEXT_MENU_ELEMENT_ACTION => {
                let (Some(&_id), Some(&attrs), Some(&state)) =
                    (words.get(*pos), words.get(*pos + 1), words.get(*pos + 2))
                else {
                    return false;
                };
                if (attrs & !MenuActionAttributes::ALL_BITS) != 0
                    || state > MenuItemState::Mixed as u32
                {
                    return false;
                }
                *pos += 3;
                if !validate_str_words(words, pos, CONTEXT_MENU_MAX_STR_BYTES)
                    || !validate_str_words(words, pos, CONTEXT_MENU_MAX_STR_BYTES)
                    || !validate_str_words(words, pos, CONTEXT_MENU_MAX_STR_BYTES)
                {
                    return false;
                }
            }
            CONTEXT_MENU_ELEMENT_SUBMENU => {
                let (Some(&_id), Some(&opts), Some(&child_count)) =
                    (words.get(*pos), words.get(*pos + 1), words.get(*pos + 2))
                else {
                    return false;
                };
                if (opts & !MenuSubmenuOptions::ALL_BITS) != 0
                    || depth + 1 > CONTEXT_MENU_MAX_DEPTH
                {
                    return false;
                }
                *pos += 3;
                if !validate_str_words(words, pos, CONTEXT_MENU_MAX_STR_BYTES)
                    || !validate_str_words(words, pos, CONTEXT_MENU_MAX_STR_BYTES)
                    || !validate_str_words(words, pos, CONTEXT_MENU_MAX_STR_BYTES)
                {
                    return false;
                }
                if !validate_elements(
                    words,
                    pos,
                    child_count as usize,
                    depth + 1,
                    total,
                    allow_deferred,
                ) {
                    return false;
                }
            }
            CONTEXT_MENU_ELEMENT_SEPARATOR => {}
            CONTEXT_MENU_ELEMENT_DEFERRED => {
                if !allow_deferred || words.get(*pos).is_none() {
                    return false;
                }
                *pos += 1;
            }
            _ => return false,
        }
    }
    true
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
        out.push(CONTEXT_MENU_WIRE_VERSION);
        out.push(flags);
        out.push(self.accessories.len() as u32);
        out.push(preview.custom_node_id.map_or(0, NodeId::raw));
        out.push(preview.width.to_bits());
        out.push(preview.height.to_bits());
        out.push(preview.border_radius.to_bits());
        out.push(preview.commit_style as u32);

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
        if words.len() < CONTEXT_MENU_SPEC_HEADER_WORDS + 2 || words[0] != CONTEXT_MENU_WIRE_VERSION {
            return false;
        }
        let flags = words[1];
        if (flags & !SPEC_FLAGS_ALL) != 0 {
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
        let width = f32::from_bits(words[4]);
        let height = f32::from_bits(words[5]);
        let radius = f32::from_bits(words[6]);
        if !width.is_finite()
            || width < 0.0
            || !height.is_finite()
            || height < 0.0
            || !radius.is_finite()
            || words[7] > PreviewCommitStyle::Pop as u32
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
