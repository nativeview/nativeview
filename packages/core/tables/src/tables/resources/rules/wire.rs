//! Low-level wire framing, pre-validation, and zero-copy keyed string codecs shared by
//! [`super::StyleRules`] and [`super::NodeSelectors`].

use nativeview_abi::Key64;
use nativeview_store::{FlatRuleList, RowPatchView, words_as_le_bytes};

use crate::container::{CONTAINER_FLAG_HAS_NAME, ContainerQuery, is_valid_container_name};
use crate::interaction::InteractionState;
use crate::media::MediaQuery;
use crate::tables::{Display, Layout};

use super::{
    AttrMatch, AttrMatchView, ContainerAtomView, HasChildPredicateView, MAX_ATTR_ATOMS,
    MAX_CONTAINER_ATOMS, RulePredicate, RulePredicateView, StructuralFlags, StyleRule,
    StyleRuleView, TargetStateMatchView,
};

/// Maximum UTF-8 byte length of a selector identifier (`group/<name>`, `peer/<name>`, `data-<key>`).
pub(crate) const MAX_SELECTOR_IDENT_BYTES: usize = 64;
/// Maximum UTF-8 byte length of a `data-*` attribute value.
pub(crate) const MAX_DATA_ATTR_VAL_BYTES: usize = 128;

// Rule header bit layout (`u32`):
pub(crate) const HDR_HAS_MEDIA: u32 = 1 << 0;
pub(crate) const HDR_CONTAINER_SHIFT: u32 = 1;
pub(crate) const HDR_CONTAINER_MASK: u32 = 0b111 << HDR_CONTAINER_SHIFT; // 0..=4
pub(crate) const HDR_HAS_SELF_STATE: u32 = 1 << 4;
pub(crate) const HDR_HAS_GROUP: u32 = 1 << 5;
pub(crate) const HDR_HAS_GROUP_NAME: u32 = 1 << 6;
pub(crate) const HDR_HAS_PEER: u32 = 1 << 7;
pub(crate) const HDR_HAS_PEER_NAME: u32 = 1 << 8;
pub(crate) const HDR_ATTR_SHIFT: u32 = 9;
pub(crate) const HDR_ATTR_MASK: u32 = 0b111 << HDR_ATTR_SHIFT; // 0..=4
pub(crate) const HDR_HAS_CHILD_HAS: u32 = 1 << 12;
pub(crate) const HDR_HAS_CHILD_DIRECT: u32 = 1 << 13;
pub(crate) const HDR_HAS_CHILD_ATTR: u32 = 1 << 14;
pub(crate) const HDR_STRUCTURAL_SHIFT: u32 = 16;
pub(crate) const HDR_STRUCTURAL_MASK: u32 = 0xFF << HDR_STRUCTURAL_SHIFT;
pub(crate) const HDR_RESERVED_MASK: u32 = (1 << 15) | (0xFF << 24);

pub(crate) const ATTR_FLAG_HAS_VALUE: u32 = 1 << 0;

/// Returns `true` iff `name` is a valid selector identifier for `group/<name>` or `peer/<name>`
/// (`1..=64` ASCII `[A-Za-z0-9_-]`, not starting with a digit or `--`).
#[inline]
pub fn is_valid_selector_ident(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_SELECTOR_IDENT_BYTES {
        return false;
    }
    if bytes[0].is_ascii_digit() {
        return false;
    }
    if bytes[0] == b'-' && bytes.get(1).is_none_or(|&b| b == b'-' || b.is_ascii_digit()) {
        return false;
    }
    bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Returns `true` iff `key` is a valid `data-*` attribute key without the `data-` prefix
/// (`1..=64` lowercase ASCII `[a-z0-9_-]`, starting with `[a-z]`, excluding the reserved
/// engine-internal `nv` / `nv-*` namespace).
#[inline]
pub fn is_valid_data_attr_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_SELECTOR_IDENT_BYTES {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() {
        return false;
    }
    if key == "nv" || key.starts_with("nv-") {
        return false;
    }
    bytes
        .iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Returns `true` iff `val` is a valid `data-*` attribute value (`<= 128` UTF-8 bytes, no ASCII
/// control characters).
#[inline]
pub fn is_valid_data_attr_val(val: &str) -> bool {
    val.len() <= MAX_DATA_ATTR_VAL_BYTES && !val.bytes().any(|b| b < 0x20 || b == 0x7F)
}

#[inline(always)]
pub(crate) const fn pack_cq(q: ContainerQuery) -> (u32, u32, u32) {
    let w0 = (q.min_width_px as u32) | ((q.max_width_px as u32) << 16);
    let w1 = (q.min_height_px as u32) | ((q.max_height_px as u32) << 16);
    let w2 = (q.flags as u32)
        | ((q.anchored_fallback as u32) << 8)
        | ((q._pad[0] as u32) << 16)
        | ((q._pad[1] as u32) << 24);
    (w0, w1, w2)
}

#[inline(always)]
pub(crate) const fn unpack_cq(w0: u32, w1: u32, w2: u32) -> ContainerQuery {
    ContainerQuery {
        min_width_px: (w0 & 0xFFFF) as u16,
        max_width_px: (w0 >> 16) as u16,
        min_height_px: (w1 & 0xFFFF) as u16,
        max_height_px: (w1 >> 16) as u16,
        flags: (w2 & 0xFF) as u8,
        anchored_fallback: ((w2 >> 8) & 0xFF) as u8,
        _pad: [((w2 >> 16) & 0xFF) as u8, ((w2 >> 24) & 0xFF) as u8],
    }
}

#[inline(always)]
pub(crate) const fn unpack_mq(w0: u32, w1: u32) -> MediaQuery {
    MediaQuery {
        min_width_px: (w0 & 0xFFFF) as u16,
        max_width_px: (w0 >> 16) as u16,
        flags: (w1 & 0xFF) as u8,
        color_scheme: ((w1 >> 8) & 0xFF) as u8,
        pointer: ((w1 >> 16) & 0xFF) as u8,
        extra_flags: crate::media::MediaExtraFlags(((w1 >> 24) & 0xFF) as u8),
    }
}

#[inline]
pub(crate) fn patch_enters_display_contents(patch: RowPatchView<'_>) -> bool {
    patch.get_prop(Layout::DISPLAY) == Some(Display::Contents)
}

/// Writes `[key_lo, key_hi, byte_len, le_packed_utf8_words...]` into `out`.
pub(crate) fn write_keyed_str(s: &str, out: &mut Vec<u32>) {
    let key = Key64::of(s).0;
    let bytes = s.as_bytes();
    out.push(key as u32);
    out.push((key >> 32) as u32);
    out.push(bytes.len() as u32);
    for chunk in bytes.chunks(4) {
        let mut buf = [0u8; 4];
        buf[..chunk.len()].copy_from_slice(chunk);
        out.push(u32::from_le_bytes(buf));
    }
}

/// Validates and decodes `[key_lo, key_hi, byte_len, le_packed_utf8_words...]` zero-copy.
pub(crate) fn decode_keyed_str<'a>(
    words: &'a [u32],
    pos: &mut usize,
    max_bytes: usize,
    allow_empty: bool,
    validate_str: impl FnOnce(&str) -> bool,
) -> Option<(Key64, &'a str)> {
    let p = *pos;
    let key_lo = *words.get(p)?;
    let key_hi = *words.get(p + 1)?;
    let byte_len = *words.get(p + 2)? as usize;
    if byte_len > max_bytes || (!allow_empty && byte_len == 0) {
        return None;
    }
    let word_count = byte_len.div_ceil(4);
    let data = words.get(p + 3..p + 3 + word_count)?;
    let raw_bytes = words_as_le_bytes(data);
    if raw_bytes[byte_len..].iter().any(|&b| b != 0) {
        return None;
    }
    let s = core::str::from_utf8(&raw_bytes[..byte_len]).ok()?;
    if !validate_str(s) {
        return None;
    }
    let key = Key64(u64::from(key_lo) | (u64::from(key_hi) << 32));
    if key != Key64::of(s) {
        return None;
    }
    *pos = p + 3 + word_count;
    Some((key, s))
}

/// Fast zero-copy read of an ingress-validated keyed string.
#[inline]
pub(crate) fn read_keyed_str<'a>(words: &'a [u32], pos: &mut usize) -> Option<(Key64, &'a str)> {
    let p = *pos;
    let key_lo = *words.get(p)?;
    let key_hi = *words.get(p + 1)?;
    let byte_len = *words.get(p + 2)? as usize;
    let word_count = byte_len.div_ceil(4);
    let data = words.get(p + 3..p + 3 + word_count)?;
    let raw_bytes = words_as_le_bytes(data);
    let s = core::str::from_utf8(&raw_bytes[..byte_len]).ok()?;
    let key = Key64(u64::from(key_lo) | (u64::from(key_hi) << 32));
    *pos = p + 3 + word_count;
    Some((key, s))
}

pub(crate) fn write_attr_match(attr: &AttrMatch, out: &mut Vec<u32>) {
    let flags = if attr.value.is_some() { ATTR_FLAG_HAS_VALUE } else { 0 };
    out.push(flags);
    write_keyed_str(&attr.key, out);
    if let Some(ref val) = attr.value {
        write_keyed_str(val, out);
    }
}

pub(crate) fn decode_attr_match<'a>(words: &'a [u32], pos: &mut usize) -> Option<AttrMatchView<'a>> {
    let flags = *words.get(*pos)?;
    if (flags & !ATTR_FLAG_HAS_VALUE) != 0 {
        return None;
    }
    *pos += 1;
    let (key_hash, key) = decode_keyed_str(
        words,
        pos,
        MAX_SELECTOR_IDENT_BYTES,
        false,
        is_valid_data_attr_key,
    )?;
    let value = if (flags & ATTR_FLAG_HAS_VALUE) != 0 {
        Some(decode_keyed_str(
            words,
            pos,
            MAX_DATA_ATTR_VAL_BYTES,
            true,
            is_valid_data_attr_val,
        )?)
    } else {
        None
    };
    Some(AttrMatchView { key_hash, key, value })
}

#[inline]
pub(crate) fn read_attr_match<'a>(words: &'a [u32], pos: &mut usize) -> Option<AttrMatchView<'a>> {
    let flags = *words.get(*pos)?;
    *pos += 1;
    let (key_hash, key) = read_keyed_str(words, pos)?;
    let value = if (flags & ATTR_FLAG_HAS_VALUE) != 0 {
        Some(read_keyed_str(words, pos)?)
    } else {
        None
    };
    Some(AttrMatchView { key_hash, key, value })
}

fn validate_attr_owned(attr: &AttrMatch) -> bool {
    is_valid_data_attr_key(&attr.key)
        && attr.value.as_deref().is_none_or(is_valid_data_attr_val)
}

pub(crate) fn prevalidate_rule(rule: &StyleRule) -> bool {
    let pred = &rule.predicate;
    if pred.containers.len() > MAX_CONTAINER_ATOMS || pred.state.attrs.len() > MAX_ATTR_ATOMS {
        return false;
    }
    if let Some(mq) = pred.media
        && (!mq.is_valid() || mq.is_empty())
    {
        return false;
    }
    for atom in &pred.containers {
        let mut q = atom.query;
        if atom.name.is_some() {
            q.flags |= CONTAINER_FLAG_HAS_NAME;
        } else if q.has_name() {
            return false;
        }
        if !q.is_valid() {
            return false;
        }
        if let Some(ref n) = atom.name
            && !is_valid_container_name(n)
        {
            return false;
        }
    }
    let max_state = InteractionState::ALL.bits();
    let target_state_mask = max_state & !InteractionState::GROUP_MASK.bits();
    if (pred.state.self_mask.bits() & !max_state) != 0 {
        return false;
    }
    if let Some(ref g) = pred.state.group {
        if g.state.is_empty() || (g.state.bits() & !target_state_mask) != 0 {
            return false;
        }
        if let Some(ref n) = g.name
            && !is_valid_selector_ident(n)
        {
            return false;
        }
    }
    if let Some(ref p) = pred.state.peer {
        if p.state.is_empty() || (p.state.bits() & !target_state_mask) != 0 {
            return false;
        }
        if let Some(ref n) = p.name
            && !is_valid_selector_ident(n)
        {
            return false;
        }
    }
    for a in &pred.state.attrs {
        if !validate_attr_owned(a) {
            return false;
        }
    }
    if let Some(ref h) = pred.state.has_child {
        if h.is_empty() || (h.state.bits() & !target_state_mask) != 0 {
            return false;
        }
        if let Some(ref a) = h.attr
            && !validate_attr_owned(a)
        {
            return false;
        }
    }
    if (pred.state.structural.bits() & !StructuralFlags::ALL.bits()) != 0 {
        return false;
    }
    if !rule.patch.can_write_words() {
        return false;
    }
    if !pred.containers.is_empty() && rule.patch.get_prop(Layout::DISPLAY) == Some(Display::Contents)
    {
        return false;
    }
    true
}

pub(crate) fn encode_rule_header(pred: &RulePredicate) -> u32 {
    let mut hdr = 0u32;
    if pred.media.is_some() {
        hdr |= HDR_HAS_MEDIA;
    }
    hdr |= (pred.containers.len() as u32) << HDR_CONTAINER_SHIFT;
    if !pred.state.self_mask.is_empty() {
        hdr |= HDR_HAS_SELF_STATE;
    }
    if let Some(ref g) = pred.state.group {
        hdr |= HDR_HAS_GROUP;
        if g.name.is_some() {
            hdr |= HDR_HAS_GROUP_NAME;
        }
    }
    if let Some(ref p) = pred.state.peer {
        hdr |= HDR_HAS_PEER;
        if p.name.is_some() {
            hdr |= HDR_HAS_PEER_NAME;
        }
    }
    hdr |= (pred.state.attrs.len() as u32) << HDR_ATTR_SHIFT;
    if let Some(ref h) = pred.state.has_child {
        hdr |= HDR_HAS_CHILD_HAS;
        if h.direct_only {
            hdr |= HDR_HAS_CHILD_DIRECT;
        }
        if h.attr.is_some() {
            hdr |= HDR_HAS_CHILD_ATTR;
        }
    }
    hdr |= u32::from(pred.state.structural.bits()) << HDR_STRUCTURAL_SHIFT;
    hdr
}

pub(crate) fn decode_rule_validated<'a>(words: &'a [u32], pos: &mut usize) -> Option<StyleRuleView<'a>> {
    let hdr = *words.get(*pos)?;
    if (hdr & HDR_RESERVED_MASK) != 0 {
        return None;
    }
    *pos += 1;

    let mut pred = RulePredicateView::EMPTY;
    let max_state = InteractionState::ALL.bits();
    let target_state_mask = max_state & !InteractionState::GROUP_MASK.bits();

    if (hdr & HDR_HAS_MEDIA) != 0 {
        let mq = unpack_mq(*words.get(*pos)?, *words.get(*pos + 1)?);
        if !mq.is_valid() || mq.is_empty() {
            return None;
        }
        *pos += 2;
        pred.media = Some(mq);
    }

    let ccount = ((hdr & HDR_CONTAINER_MASK) >> HDR_CONTAINER_SHIFT) as usize;
    if ccount > MAX_CONTAINER_ATOMS {
        return None;
    }
    pred.container_count = ccount as u8;
    for slot in pred.containers.iter_mut().take(ccount) {
        let cq = unpack_cq(*words.get(*pos)?, *words.get(*pos + 1)?, *words.get(*pos + 2)?);
        if !cq.is_valid() {
            return None;
        }
        *pos += 3;
        let (name_key, name) = if cq.has_name() {
            let (k, s) = decode_keyed_str(
                words,
                pos,
                crate::container::MAX_CONTAINER_NAME_BYTES,
                false,
                is_valid_container_name,
            )?;
            (k, Some(s))
        } else {
            (Key64(0), None)
        };
        *slot = Some(ContainerAtomView { name_key, name, query: cq });
    }

    if (hdr & HDR_HAS_SELF_STATE) != 0 {
        let bits = *words.get(*pos)?;
        if bits == 0 || (bits & !max_state) != 0 {
            return None;
        }
        *pos += 1;
        pred.self_mask = InteractionState::from_bits_truncate(bits);
    }

    let has_group = (hdr & HDR_HAS_GROUP) != 0;
    let has_group_name = (hdr & HDR_HAS_GROUP_NAME) != 0;
    if has_group_name && !has_group {
        return None;
    }
    if has_group {
        let bits = *words.get(*pos)?;
        if bits == 0 || (bits & !target_state_mask) != 0 {
            return None;
        }
        *pos += 1;
        let (name_key, name) = if has_group_name {
            let (k, s) = decode_keyed_str(words, pos, MAX_SELECTOR_IDENT_BYTES, false, is_valid_selector_ident)?;
            (k, Some(s))
        } else {
            (Key64(0), None)
        };
        pred.group = Some(TargetStateMatchView {
            name_key,
            name,
            state: InteractionState::from_bits_truncate(bits),
        });
    }

    let has_peer = (hdr & HDR_HAS_PEER) != 0;
    let has_peer_name = (hdr & HDR_HAS_PEER_NAME) != 0;
    if has_peer_name && !has_peer {
        return None;
    }
    if has_peer {
        let bits = *words.get(*pos)?;
        if bits == 0 || (bits & !target_state_mask) != 0 {
            return None;
        }
        *pos += 1;
        let (name_key, name) = if has_peer_name {
            let (k, s) = decode_keyed_str(words, pos, MAX_SELECTOR_IDENT_BYTES, false, is_valid_selector_ident)?;
            (k, Some(s))
        } else {
            (Key64(0), None)
        };
        pred.peer = Some(TargetStateMatchView {
            name_key,
            name,
            state: InteractionState::from_bits_truncate(bits),
        });
    }

    let acount = ((hdr & HDR_ATTR_MASK) >> HDR_ATTR_SHIFT) as usize;
    if acount > MAX_ATTR_ATOMS {
        return None;
    }
    pred.attr_count = acount as u8;
    for slot in pred.attrs.iter_mut().take(acount) {
        *slot = Some(decode_attr_match(words, pos)?);
    }

    let has_child = (hdr & HDR_HAS_CHILD_HAS) != 0;
    let direct_only = (hdr & HDR_HAS_CHILD_DIRECT) != 0;
    let has_child_attr = (hdr & HDR_HAS_CHILD_ATTR) != 0;
    if (direct_only || has_child_attr) && !has_child {
        return None;
    }
    if has_child {
        let bits = *words.get(*pos)?;
        if (bits & !target_state_mask) != 0 {
            return None;
        }
        *pos += 1;
        let attr = if has_child_attr { Some(decode_attr_match(words, pos)?) } else { None };
        let state = InteractionState::from_bits_truncate(bits);
        if state.is_empty() && attr.is_none() {
            return None;
        }
        pred.has_child = Some(HasChildPredicateView { state, attr, direct_only });
    }

    let struct_bits = ((hdr & HDR_STRUCTURAL_MASK) >> HDR_STRUCTURAL_SHIFT) as u8;
    if (struct_bits & !StructuralFlags::ALL.bits()) != 0 {
        return None;
    }
    pred.structural = StructuralFlags::from_bits_truncate(struct_bits);

    let patch = FlatRuleList::validate_patch(words, pos)?;
    if pred.container_count > 0 && patch_enters_display_contents(patch) {
        return None;
    }
    Some(StyleRuleView { predicate: pred, patch })
}
