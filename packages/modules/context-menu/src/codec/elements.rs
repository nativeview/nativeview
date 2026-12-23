//! Zero-copy borrowed element views, flat-word encoding, and strict validation for
//! [`ContextMenuItem`] lists (wire v3).

use nativeview_store::{
    padded_word_len, read_str_words_unchecked, validate_str_words, write_str_words,
};

use crate::types::{
    CONTEXT_MENU_ELEMENT_ACTION, CONTEXT_MENU_ELEMENT_DEFERRED, CONTEXT_MENU_ELEMENT_SEPARATOR,
    CONTEXT_MENU_ELEMENT_SUBMENU, CONTEXT_MENU_MAX_DEPTH, CONTEXT_MENU_MAX_ITEMS,
    CONTEXT_MENU_MAX_STR_BYTES, ContextMenuItem, MenuActionAttributes, MenuElementSize,
    MenuIconRenderingMode, MenuItemState, MenuSubmenuOptions,
};

/// Zero-copy borrowed reference to one encoded menu element inside [`crate::ContextMenuSpecView`]
/// or [`crate::ContextMenuDeferredView`].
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
        /// Optional icon tint color as a packed engine `Rgba` word.
        icon_color: Option<u32>,
        /// Icon rendering mode.
        icon_rendering: MenuIconRenderingMode,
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
        /// Optional icon tint color as a packed engine `Rgba` word.
        icon_color: Option<u32>,
        /// Icon rendering mode.
        icon_rendering: MenuIconRenderingMode,
        /// Submenu option bitflags.
        options: MenuSubmenuOptions,
        /// Preferred element layout size hint for children.
        preferred_element_size: MenuElementSize,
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

#[inline]
pub(crate) fn skip_str_words(words: &[u32], pos: &mut usize) -> Option<()> {
    let byte_len = *words.get(*pos)? as usize;
    *pos = pos.checked_add(1)?.checked_add(padded_word_len(byte_len))?;
    Some(())
}

pub(crate) fn skip_element(words: &[u32], pos: &mut usize) -> Option<()> {
    let kind = *words.get(*pos)?;
    *pos = pos.checked_add(1)?;
    match kind {
        CONTEXT_MENU_ELEMENT_ACTION => {
            *pos = pos.checked_add(4)?;
            skip_str_words(words, pos)?;
            skip_str_words(words, pos)?;
            skip_str_words(words, pos)?;
            Some(())
        }
        CONTEXT_MENU_ELEMENT_SUBMENU => {
            *pos = pos.checked_add(2)?;
            let child_count = *words.get(*pos)? as usize;
            *pos = pos.checked_add(3)?;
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
                let packed = *self.words.get(self.pos + 2)?;
                let raw_color = *self.words.get(self.pos + 3)?;
                let state = MenuItemState::try_from_u8((packed & 0xFF) as u8)?;
                let icon_rendering =
                    MenuIconRenderingMode::try_from_u8(((packed >> 8) & 0xFF) as u8)?;
                let has_color = (packed >> 16) & 0xFF;
                let icon_color = (has_color != 0).then_some(raw_color);
                self.pos += 4;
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
                    icon_color,
                    icon_rendering,
                    attributes: attrs,
                    state,
                })
            }
            CONTEXT_MENU_ELEMENT_SUBMENU => {
                let id = *self.words.get(self.pos)?;
                let options = MenuSubmenuOptions(*self.words.get(self.pos + 1)?);
                let child_count = *self.words.get(self.pos + 2)? as usize;
                let packed = *self.words.get(self.pos + 3)?;
                let raw_color = *self.words.get(self.pos + 4)?;
                let preferred_element_size =
                    MenuElementSize::try_from_u8((packed & 0xFF) as u8)?;
                let icon_rendering =
                    MenuIconRenderingMode::try_from_u8(((packed >> 8) & 0xFF) as u8)?;
                let has_color = (packed >> 16) & 0xFF;
                let icon_color = (has_color != 0).then_some(raw_color);
                self.pos += 5;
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
                    icon_color,
                    icon_rendering,
                    options,
                    preferred_element_size,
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
                let packed = (act.state as u32)
                    | ((act.icon_rendering as u32) << 8)
                    | (u32::from(act.icon_color.is_some()) << 16);
                out.push(CONTEXT_MENU_ELEMENT_ACTION);
                out.push(act.id);
                out.push(act.attributes.0);
                out.push(packed);
                out.push(act.icon_color.unwrap_or(0));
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
                let packed = (sub.preferred_element_size as u32)
                    | ((sub.icon_rendering as u32) << 8)
                    | (u32::from(sub.icon_color.is_some()) << 16);
                out.push(CONTEXT_MENU_ELEMENT_SUBMENU);
                out.push(sub.id);
                out.push(sub.options.0);
                out.push(sub.items.len() as u32);
                out.push(packed);
                out.push(sub.icon_color.unwrap_or(0));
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
                let (Some(&_id), Some(&attrs), Some(&packed), Some(&raw_color)) = (
                    words.get(*pos),
                    words.get(*pos + 1),
                    words.get(*pos + 2),
                    words.get(*pos + 3),
                ) else {
                    return false;
                };
                let state = packed & 0xFF;
                let rendering = (packed >> 8) & 0xFF;
                let has_color = (packed >> 16) & 0xFF;
                let reserved = (packed >> 24) & 0xFF;
                if (attrs & !MenuActionAttributes::ALL_BITS) != 0
                    || state > MenuItemState::Mixed as u32
                    || rendering > MenuIconRenderingMode::Multicolor as u32
                    || has_color > 1
                    || reserved != 0
                    || (has_color == 0 && raw_color != 0)
                {
                    return false;
                }
                *pos += 4;
                if !validate_str_words(words, pos, CONTEXT_MENU_MAX_STR_BYTES)
                    || !validate_str_words(words, pos, CONTEXT_MENU_MAX_STR_BYTES)
                    || !validate_str_words(words, pos, CONTEXT_MENU_MAX_STR_BYTES)
                {
                    return false;
                }
            }
            CONTEXT_MENU_ELEMENT_SUBMENU => {
                let (
                    Some(&_id),
                    Some(&opts),
                    Some(&child_count),
                    Some(&packed),
                    Some(&raw_color),
                ) = (
                    words.get(*pos),
                    words.get(*pos + 1),
                    words.get(*pos + 2),
                    words.get(*pos + 3),
                    words.get(*pos + 4),
                )
                else {
                    return false;
                };
                let elem_size = packed & 0xFF;
                let rendering = (packed >> 8) & 0xFF;
                let has_color = (packed >> 16) & 0xFF;
                let reserved = (packed >> 24) & 0xFF;
                if (opts & !MenuSubmenuOptions::ALL_BITS) != 0
                    || depth + 1 > CONTEXT_MENU_MAX_DEPTH
                    || elem_size > MenuElementSize::Large as u32
                    || rendering > MenuIconRenderingMode::Multicolor as u32
                    || has_color > 1
                    || reserved != 0
                    || (has_color == 0 && raw_color != 0)
                {
                    return false;
                }
                *pos += 5;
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
