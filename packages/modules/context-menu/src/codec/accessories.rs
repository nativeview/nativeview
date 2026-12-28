//! Zero-copy flat-word encoding, validation, and borrowed slice view for [`MenuAccessory`]
//! records inside [`crate::ContextMenuSpec`] (wire v3).

use nativeview_abi::NodeId;

use crate::types::{
    AccessoryAlignment, AccessoryDelayMs, AccessoryEdge, AccessoryLocation, AccessoryTransition,
    CONTEXT_MENU_ACCESSORY_WORDS, CONTEXT_MENU_MAX_ACCESSORIES,
    CONTEXT_MENU_MAX_TRANSITION_DELAY_MS, MenuAccessory,
};

/// Zero-copy borrowed value decoded from one encoded [`MenuAccessory`] record inside
/// [`ContextMenuAccessoriesView`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContextMenuAccessoryRef {
    /// Live scene node ID rendered inside this accessory overlay.
    pub node_id: NodeId,
    /// Anchor target surface ([`AccessoryLocation::Preview`] or [`AccessoryLocation::Menu`]).
    pub location: AccessoryLocation,
    /// Edge of the anchor surface where this accessory attaches.
    pub edge: AccessoryEdge,
    /// Cross-axis alignment along [`Self::edge`].
    pub alignment: AccessoryAlignment,
    /// Additional horizontal offset in logical px.
    pub offset_x: f32,
    /// Additional vertical offset in logical px.
    pub offset_y: f32,
    /// Whether this accessory accepts user interaction.
    pub interactive: bool,
    /// Entrance/exit transition style.
    pub transition: AccessoryTransition,
    /// Entrance transition delay in milliseconds (`0..=1000`).
    pub transition_delay_ms: AccessoryDelayMs,
}

impl ContextMenuAccessoryRef {
    /// Converts this borrowed accessory descriptor into an owned [`MenuAccessory`].
    #[inline]
    #[must_use]
    pub const fn to_owned(self) -> MenuAccessory {
        MenuAccessory {
            node_id: self.node_id,
            location: self.location,
            edge: self.edge,
            alignment: self.alignment,
            offset_x: self.offset_x,
            offset_y: self.offset_y,
            interactive: self.interactive,
            transition: self.transition,
            transition_delay_ms: self.transition_delay_ms,
        }
    }
}

impl From<ContextMenuAccessoryRef> for MenuAccessory {
    #[inline]
    fn from(value: ContextMenuAccessoryRef) -> Self {
        value.to_owned()
    }
}

/// Zero-copy, O(1) slice-backed view over encoded [`MenuAccessory`] records in a validated
/// [`crate::ContextMenuSpecView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextMenuAccessoriesView<'a> {
    pub(crate) words: &'a [u32],
}

impl<'a> ContextMenuAccessoriesView<'a> {
    /// Empty accessory view.
    pub const EMPTY: Self = Self { words: &[] };

    /// Number of encoded accessories (`0..=CONTEXT_MENU_MAX_ACCESSORIES`).
    #[inline]
    pub const fn len(&self) -> usize {
        self.words.len() / CONTEXT_MENU_ACCESSORY_WORDS
    }

    /// Returns `true` when zero accessories are attached.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Reads the `index`-th [`ContextMenuAccessoryRef`] in O(1) with zero heap allocations.
    #[inline]
    pub fn get(&self, index: usize) -> Option<ContextMenuAccessoryRef> {
        let base = index.checked_mul(CONTEXT_MENU_ACCESSORY_WORDS)?;
        let chunk = self.words.get(base..base + CONTEXT_MENU_ACCESSORY_WORDS)?;
        decode_accessory_words(chunk)
    }

    /// Returns a zero-allocation iterator over all encoded accessories.
    #[inline]
    pub const fn iter(&self) -> ContextMenuAccessoriesIter<'a> {
        ContextMenuAccessoriesIter {
            view: *self,
            index: 0,
        }
    }
}

impl<'a> IntoIterator for ContextMenuAccessoriesView<'a> {
    type Item = ContextMenuAccessoryRef;
    type IntoIter = ContextMenuAccessoriesIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Zero-allocation iterator over [`ContextMenuAccessoriesView`].
#[derive(Debug, Clone)]
pub struct ContextMenuAccessoriesIter<'a> {
    view: ContextMenuAccessoriesView<'a>,
    index: usize,
}

impl Iterator for ContextMenuAccessoriesIter<'_> {
    type Item = ContextMenuAccessoryRef;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let item = self.view.get(self.index)?;
        self.index += 1;
        Some(item)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.view.len().saturating_sub(self.index);
        (rem, Some(rem))
    }
}

impl ExactSizeIterator for ContextMenuAccessoriesIter<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.view.len().saturating_sub(self.index)
    }
}

#[inline]
pub(crate) fn pack_accessory_meta(acc: &MenuAccessory) -> u32 {
    (acc.location as u32)
        | ((acc.edge as u32) << 8)
        | ((acc.alignment as u32) << 16)
        | (u32::from(acc.interactive) << 24)
}

#[inline]
pub(crate) fn pack_accessory_transition(acc: &MenuAccessory) -> u32 {
    (acc.transition as u32) | (u32::from(acc.transition_delay_ms.raw()) << 16)
}

#[inline]
pub(crate) fn decode_accessory_words(chunk: &[u32]) -> Option<ContextMenuAccessoryRef> {
    if chunk.len() < CONTEXT_MENU_ACCESSORY_WORDS {
        return None;
    }
    let node_id = NodeId::from_raw(chunk[0])?;
    let packed = chunk[1];
    let loc_raw = packed & 0xFF;
    let edge_raw = (packed >> 8) & 0xFF;
    let align_raw = (packed >> 16) & 0xFF;
    let interactive_raw = (packed >> 24) & 0xFF;
    if interactive_raw > 1 {
        return None;
    }
    let location = AccessoryLocation::try_from_u8(loc_raw as u8)?;
    let edge = AccessoryEdge::try_from_u8(edge_raw as u8)?;
    let alignment = AccessoryAlignment::try_from_u8(align_raw as u8)?;
    let offset_x = f32::from_bits(chunk[2]);
    let offset_y = f32::from_bits(chunk[3]);
    if !offset_x.is_finite() || !offset_y.is_finite() {
        return None;
    }
    let packed_tr = chunk[4];
    let tr_raw = packed_tr & 0xFF;
    let tr_reserved = (packed_tr >> 8) & 0xFF;
    let delay_ms = (packed_tr >> 16) & 0xFFFF;
    if tr_reserved != 0 || delay_ms > CONTEXT_MENU_MAX_TRANSITION_DELAY_MS {
        return None;
    }
    let transition = AccessoryTransition::try_from_u8(tr_raw as u8)?;
    Some(ContextMenuAccessoryRef {
        node_id,
        location,
        edge,
        alignment,
        offset_x,
        offset_y,
        interactive: interactive_raw != 0,
        transition,
        transition_delay_ms: AccessoryDelayMs(delay_ms as u16),
    })
}

pub(crate) fn write_accessories(accessories: &[MenuAccessory], out: &mut Vec<u32>) -> bool {
    if accessories.len() > CONTEXT_MENU_MAX_ACCESSORIES {
        return false;
    }
    for acc in accessories {
        if !acc.offset_x.is_finite()
            || !acc.offset_y.is_finite()
            || u32::from(acc.transition_delay_ms.raw()) > CONTEXT_MENU_MAX_TRANSITION_DELAY_MS
        {
            return false;
        }
        out.push(acc.node_id.raw());
        out.push(pack_accessory_meta(acc));
        out.push(acc.offset_x.to_bits());
        out.push(acc.offset_y.to_bits());
        out.push(pack_accessory_transition(acc));
    }
    true
}

pub(crate) fn validate_accessories(words: &[u32], start: usize, count: usize) -> bool {
    if count > CONTEXT_MENU_MAX_ACCESSORIES {
        return false;
    }
    let Some(total_words) = count.checked_mul(CONTEXT_MENU_ACCESSORY_WORDS) else {
        return false;
    };
    let Some(end) = start.checked_add(total_words) else {
        return false;
    };
    if end > words.len() {
        return false;
    }
    for i in 0..count {
        let base = start + i * CONTEXT_MENU_ACCESSORY_WORDS;
        if decode_accessory_words(&words[base..base + CONTEXT_MENU_ACCESSORY_WORDS]).is_none() {
            return false;
        }
    }
    true
}
