//! Sparse [`NodeSelectors`] (`nv.res.node_selectors`) `FlatResource` carrying optional named
//! `group/<name>`, named `peer/<name>`, and custom `data-*` attributes for a node.
//!
//! Unnamed `.group` and `.peer` markers use the 1-bit `Interaction::{is_group, is_peer}` flags
//! with zero resource allocation; `NodeSelectors` is interned only when a node actually declares a
//! named group, named peer, or custom `data-*` attribute.

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, ValidatedWords};

use super::wire::{
    decode_attr_match, decode_keyed_str, is_valid_data_attr_key, is_valid_data_attr_val,
    is_valid_selector_ident, read_keyed_str, write_attr_match, write_keyed_str,
    ATTR_FLAG_HAS_VALUE, MAX_SELECTOR_IDENT_BYTES,
};
use super::{AttrMatch, AttrMatchView};

/// Maximum number of custom `data-*` attributes stored per node in [`NodeSelectors`].
pub const MAX_NODE_SELECTOR_ATTRS: usize = 64;

const SEL_HAS_GROUP_NAME: u32 = 1 << 0;
const SEL_HAS_PEER_NAME: u32 = 1 << 1;
const SEL_ATTR_COUNT_SHIFT: u32 = 8;
const SEL_ATTR_COUNT_MASK: u32 = 0xFF << SEL_ATTR_COUNT_SHIFT;
const SEL_RESERVED_MASK: u32 = !(SEL_HAS_GROUP_NAME | SEL_HAS_PEER_NAME | SEL_ATTR_COUNT_MASK);

/// Sparse per-node selector metadata (`group/<name>`, `peer/<name>`, and custom `data-*` attributes).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct NodeSelectors {
    /// Optional named group identifier (`group/<name>`).
    pub group_name: Option<Arc<str>>,
    /// Optional named peer identifier (`peer/<name>`).
    pub peer_name: Option<Arc<str>>,
    /// Custom `data-*` attributes attached to this node (`key` without `data-` prefix).
    pub data_attrs: Vec<AttrMatch>,
}

impl NodeSelectors {
    /// Creates an empty [`NodeSelectors`].
    #[inline]
    pub const fn new() -> Self {
        Self {
            group_name: None,
            peer_name: None,
            data_attrs: Vec::new(),
        }
    }

    /// Returns `true` when no group name, peer name, or `data-*` attributes are set.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.group_name.is_none() && self.peer_name.is_none() && self.data_attrs.is_empty()
    }

    /// Sets the named group (`group/<name>`).
    #[inline]
    pub fn with_group_name(mut self, name: impl Into<Arc<str>>) -> Self {
        self.group_name = Some(name.into());
        self
    }

    /// Sets the named peer (`peer/<name>`).
    #[inline]
    pub fn with_peer_name(mut self, name: impl Into<Arc<str>>) -> Self {
        self.peer_name = Some(name.into());
        self
    }

    /// Appends a boolean `data-<key>` attribute.
    #[inline]
    pub fn with_data_flag(mut self, key: impl Into<Arc<str>>) -> Self {
        self.data_attrs.push(AttrMatch::exists(key));
        self
    }

    /// Appends a `data-<key>="<value>"` attribute.
    #[inline]
    pub fn with_data_attr(mut self, key: impl Into<Arc<str>>, value: impl Into<Arc<str>>) -> Self {
        self.data_attrs.push(AttrMatch::equals(key, value));
        self
    }
}

/// Zero-copy borrowed view over flat [`NodeSelectors`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeSelectorsView<'a>(&'a [u32]);

impl<'a> NodeSelectorsView<'a> {
    /// Empty [`NodeSelectorsView`].
    pub const EMPTY: Self = Self(&[0]);

    #[cfg(test)]
    #[inline(always)]
    pub(crate) const fn from_slice(words: &'a [u32]) -> Self {
        Self(words)
    }

    #[inline(always)]
    fn header(self) -> u32 {
        self.0.first().copied().unwrap_or(0)
    }

    /// Returns the `(Key64, &str)` of this node's named group (`group/<name>`), if any.
    #[inline]
    pub fn group_name_entry(self) -> Option<(Key64, &'a str)> {
        if (self.header() & SEL_HAS_GROUP_NAME) == 0 {
            return None;
        }
        let mut pos = 1usize;
        read_keyed_str(self.0, &mut pos)
    }

    /// Returns this node's named group `Key64`, if any (O(1)).
    #[inline]
    pub fn group_name_key(self) -> Option<Key64> {
        self.group_name_entry().map(|(k, _)| k)
    }

    /// Returns this node's named group string (`group/<name>`), if any.
    #[inline]
    pub fn group_name(self) -> Option<&'a str> {
        self.group_name_entry().map(|(_, s)| s)
    }

    #[inline]
    fn peer_offset(self) -> usize {
        let mut pos = 1usize;
        if (self.header() & SEL_HAS_GROUP_NAME) != 0 {
            let _ = read_keyed_str(self.0, &mut pos);
        }
        pos
    }

    /// Returns the `(Key64, &str)` of this node's named peer (`peer/<name>`), if any.
    #[inline]
    pub fn peer_name_entry(self) -> Option<(Key64, &'a str)> {
        if (self.header() & SEL_HAS_PEER_NAME) == 0 {
            return None;
        }
        let mut pos = self.peer_offset();
        read_keyed_str(self.0, &mut pos)
    }

    /// Returns this node's named peer `Key64`, if any.
    #[inline]
    pub fn peer_name_key(self) -> Option<Key64> {
        self.peer_name_entry().map(|(k, _)| k)
    }

    /// Returns this node's named peer string (`peer/<name>`), if any.
    #[inline]
    pub fn peer_name(self) -> Option<&'a str> {
        self.peer_name_entry().map(|(_, s)| s)
    }

    /// Returns the number of `data-*` attributes attached to this node.
    #[inline(always)]
    pub fn attr_count(self) -> usize {
        ((self.header() & SEL_ATTR_COUNT_MASK) >> SEL_ATTR_COUNT_SHIFT) as usize
    }

    /// Iterates every `(key_hash, key, Option<(val_hash, val)>)` zero-copy.
    #[inline]
    pub fn iter_attrs(self) -> NodeSelectorsAttrIter<'a> {
        let remaining = self.attr_count();
        let mut pos = self.peer_offset();
        if (self.header() & SEL_HAS_PEER_NAME) != 0 {
            let _ = read_keyed_str(self.0, &mut pos);
        }
        NodeSelectorsAttrIter {
            words: self.0,
            pos,
            remaining,
        }
    }

    /// Returns `true` when this node carries a `data-*` attribute matching `key_hash` and
    /// optional `val_hash` (O(attrs), zero allocations).
    #[inline]
    pub fn matches_attr(self, key_hash: Key64, val_hash: Option<Key64>) -> bool {
        for attr in self.iter_attrs() {
            if attr.key_hash != key_hash {
                continue;
            }
            match val_hash {
                None => return true,
                Some(want) => {
                    if attr.value.is_some_and(|(vh, _)| vh == want) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Zero-allocation iterator over [`AttrMatchView`] entries in a [`NodeSelectorsView`].
#[derive(Debug, Clone)]
pub struct NodeSelectorsAttrIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for NodeSelectorsAttrIter<'a> {
    type Item = AttrMatchView<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let flags = *self.words.get(self.pos)?;
        self.pos += 1;
        let (key_hash, key) = read_keyed_str(self.words, &mut self.pos)?;
        let value = if (flags & ATTR_FLAG_HAS_VALUE) != 0 {
            Some(read_keyed_str(self.words, &mut self.pos)?)
        } else {
            None
        };
        self.remaining -= 1;
        Some(AttrMatchView {
            key_hash,
            key,
            value,
        })
    }
}

impl FlatResource for NodeSelectors {
    const KIND: Key64 = Key64::of("nv.res.node_selectors");
    type View<'a> = NodeSelectorsView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        // Strict pre-validation BEFORE touching or reserving `out` (zero-reserve-on-invalid).
        if self.data_attrs.len() > MAX_NODE_SELECTOR_ATTRS {
            return false;
        }
        if let Some(ref g) = self.group_name
            && !is_valid_selector_ident(g)
        {
            return false;
        }
        if let Some(ref p) = self.peer_name
            && !is_valid_selector_ident(p)
        {
            return false;
        }
        for attr in &self.data_attrs {
            if !is_valid_data_attr_key(&attr.key) {
                return false;
            }
            if let Some(ref v) = attr.value
                && !is_valid_data_attr_val(v)
            {
                return false;
            }
        }

        let mut hdr = (self.data_attrs.len() as u32) << SEL_ATTR_COUNT_SHIFT;
        if self.group_name.is_some() {
            hdr |= SEL_HAS_GROUP_NAME;
        }
        if self.peer_name.is_some() {
            hdr |= SEL_HAS_PEER_NAME;
        }
        out.push(hdr);
        if let Some(ref g) = self.group_name {
            write_keyed_str(g, out);
        }
        if let Some(ref p) = self.peer_name {
            write_keyed_str(p, out);
        }
        for attr in &self.data_attrs {
            write_attr_match(attr, out);
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&hdr) = words.first() else {
            return false;
        };
        if (hdr & SEL_RESERVED_MASK) != 0 {
            return false;
        }
        let attr_count = ((hdr & SEL_ATTR_COUNT_MASK) >> SEL_ATTR_COUNT_SHIFT) as usize;
        if attr_count > MAX_NODE_SELECTOR_ATTRS {
            return false;
        }
        let mut pos = 1usize;
        if (hdr & SEL_HAS_GROUP_NAME) != 0
            && decode_keyed_str(
                words,
                &mut pos,
                MAX_SELECTOR_IDENT_BYTES,
                false,
                is_valid_selector_ident,
            )
            .is_none()
        {
            return false;
        }
        if (hdr & SEL_HAS_PEER_NAME) != 0
            && decode_keyed_str(
                words,
                &mut pos,
                MAX_SELECTOR_IDENT_BYTES,
                false,
                is_valid_selector_ident,
            )
            .is_none()
        {
            return false;
        }
        for _ in 0..attr_count {
            if decode_attr_match(words, &mut pos).is_none() {
                return false;
            }
        }
        pos == words.len()
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> NodeSelectorsView<'_> {
        NodeSelectorsView(words.as_slice())
    }
}
