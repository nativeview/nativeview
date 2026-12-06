//! `DomShadow`: what the live DOM sync last wrote onto each element it owns, as `xxh64` keys in a
//! dense slab by node slot index ([INV:web-no-dom-readback]).
//!
//! The backend owns the elements it mounts, so the sync compares the store against this record
//! instead of reading the DOM back: an unchanged value costs no JS call, a changed one exactly
//! one write. External DOM mutation of owned elements is outside the contract: it survives until
//! the store changes that value. Elements adopted from SSR start [`UNKNOWN`], so their first sync
//! writes every value once (text keeps its adopted text node). Plugin writes to a core-owned
//! attribute name invalidate that entry ([`DomShadow::invalidate_attr`]).

use nativeview_store::NodeId;

/// The value is not on the element.
const ABSENT: u64 = 0;
/// Never written by this backend: the next sync writes it unconditionally.
const UNKNOWN: u64 = 1;

/// The key of a present value, never [`ABSENT`] or [`UNKNOWN`].
#[inline]
pub(crate) const fn value_key(value: &str) -> u64 {
    let h = nativeview_abi::xxh64(value.as_bytes(), 0);
    if h <= UNKNOWN { h + 2 } else { h }
}

#[inline]
const fn opt_key(value: Option<&str>) -> u64 {
    match value {
        Some(v) => value_key(v),
        None => ABSENT,
    }
}

/// Folds one `(name, value)` attribute into an attribute-set key (order-sensitive).
#[inline]
pub(crate) const fn fold_attr(acc: u64, name: &str, value: &str) -> u64 {
    (acc ^ value_key(name)).rotate_left(23).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ value_key(value)
}

/// The tag key: ASCII case-insensitive (`tagName` is upper case for HTML elements).
pub(crate) fn tag_key(tag: &str) -> u64 {
    let mut buf = [0u8; 64];
    let mut long = Vec::new();
    let lower: &mut [u8] = if tag.len() > buf.len() {
        long.extend_from_slice(tag.as_bytes());
        &mut long
    } else {
        buf[..tag.len()].copy_from_slice(tag.as_bytes());
        &mut buf[..tag.len()]
    };
    lower.make_ascii_lowercase();
    let h = nativeview_abi::xxh64(lower, 0);
    if h <= UNKNOWN { h + 2 } else { h }
}

/// The core-owned attributes `sync_full_element` writes (besides `class`, ARIA and text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum CoreAttr {
    Style,
    Overlay,
    Id,
    TestId,
    Slot,
    Disabled,
    AriaDisabled,
    TabIndex,
    Capture,
    KeepFocus,
    Autofocus,
    Draggable,
}

impl CoreAttr {
    pub(crate) const ALL: [CoreAttr; 12] = [
        Self::Style, Self::Overlay, Self::Id, Self::TestId, Self::Slot, Self::Disabled,
        Self::AriaDisabled, Self::TabIndex, Self::Capture, Self::KeepFocus, Self::Autofocus,
        Self::Draggable,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Style => "style",
            Self::Overlay => "data-nv-overlay",
            Self::Id => "id",
            Self::TestId => "data-testid",
            Self::Slot => "slot",
            Self::Disabled => "disabled",
            Self::AriaDisabled => "aria-disabled",
            Self::TabIndex => "tabindex",
            Self::Capture => "data-nv-capture",
            Self::KeepFocus => "data-nv-keep-focus",
            Self::Autofocus => "autofocus",
            Self::Draggable => "draggable",
        }
    }
}

/// What the caller must do to the DOM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttrWrite {
    Keep,
    Set,
    Remove,
}

/// How the element's own text node (the leading text node before the first element child, the
/// only child node of a leaf) must change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextWrite {
    Keep,
    /// No own text node yet: insert one before the first element child.
    Insert,
    /// Set the value of the existing own text node (the element's first child).
    Replace,
    /// Remove the own text node (the element's first child).
    Remove,
    /// State unknown (adopted element): keep the first leading text node, drop stray non-element
    /// nodes, set or insert the text.
    Canonicalize,
}

/// `class` token flags kept for the inline-context checks.
const CLASS_KNOWN: u8 = 1;
const CLASS_INLINE: u8 = 2;
const CLASS_PARA: u8 = 4;

#[derive(Clone, Copy)]
struct Row {
    node: NodeId,
    tag: u64,
    class: u64,
    class_flags: u8,
    attrs: [u64; CoreAttr::ALL.len()],
    /// Present `ALL_ACCESSIBILITY_ATTRS` bits ([`u32::MAX`] when unknown) and their set key.
    aria_mask: u32,
    aria: u64,
    text: u64,
    /// `data-nv-html-hash` of adopted SSR plugin inner HTML no plugin has claimed yet.
    ssr_inner_hash: Option<u64>,
}

impl Row {
    const fn unknown(node: NodeId) -> Self {
        Self {
            node,
            tag: UNKNOWN,
            class: UNKNOWN,
            class_flags: 0,
            attrs: [UNKNOWN; CoreAttr::ALL.len()],
            aria_mask: u32::MAX,
            aria: UNKNOWN,
            text: UNKNOWN,
            ssr_inner_hash: None,
        }
    }

    const fn created(node: NodeId, tag: u64) -> Self {
        Self {
            node,
            tag,
            class: ABSENT,
            class_flags: CLASS_KNOWN,
            attrs: [ABSENT; CoreAttr::ALL.len()],
            aria_mask: 0,
            aria: ABSENT,
            text: ABSENT,
            ssr_inner_hash: None,
        }
    }
}

#[derive(Default)]
pub(crate) struct DomShadow {
    rows: Vec<Row>,
}

impl DomShadow {
    fn get(&self, id: NodeId) -> Option<&Row> {
        self.rows.get(id.index()).filter(|r| r.node == id)
    }

    /// `id`'s row; a missing or stale (other generation) row starts [`UNKNOWN`].
    fn row(&mut self, id: NodeId) -> &mut Row {
        let idx = id.index();
        if idx >= self.rows.len() {
            self.rows.resize(idx + 1, Row::unknown(NodeId::NULL));
        }
        let row = &mut self.rows[idx];
        if row.node != id {
            *row = Row::unknown(id);
        }
        row
    }

    /// `id` got a fresh element `<tag>` carrying only `data-nv-id`.
    pub(crate) fn created(&mut self, id: NodeId, tag: &str) {
        *self.row(id) = Row::created(id, tag_key(tag));
    }

    /// `id`'s element was swapped for a fresh `<tag>` that took over its child nodes (own text).
    pub(crate) fn retagged(&mut self, id: NodeId, tag: &str) {
        let text = self.row(id).text;
        *self.row(id) = Row { text, ..Row::created(id, tag_key(tag)) };
    }

    /// `id` adopted an SSR element `<tag>`: values are unknown; `ssr_inner_hash` marks plugin
    /// inner HTML the own-text sync must leave alone until a plugin claims it.
    #[cfg(any(feature = "hydrate", test))]
    pub(crate) fn adopted(&mut self, id: NodeId, tag: &str, ssr_inner_hash: Option<u64>) {
        *self.row(id) = Row { tag: tag_key(tag), ssr_inner_hash, ..Row::unknown(id) };
    }

    pub(crate) fn removed(&mut self, id: NodeId) {
        if let Some(row) = self.rows.get_mut(id.index()).filter(|r| r.node == id) {
            *row = Row::unknown(NodeId::NULL);
        }
    }

    /// Whether `id`'s element is known to be a `<tag>`.
    pub(crate) fn tag_is(&self, id: NodeId, tag: &str) -> bool {
        self.get(id).is_some_and(|r| r.tag == tag_key(tag))
    }

    /// Records `class` (`None` = absent); `true` when it must be written.
    pub(crate) fn class(&mut self, id: NodeId, classes: &str) -> bool {
        let key = if classes.is_empty() { ABSENT } else { value_key(classes) };
        let row = self.row(id);
        if row.class == key {
            return false;
        }
        row.class = key;
        let has = |t: &str| classes.split_ascii_whitespace().any(|c| c == t);
        row.class_flags = CLASS_KNOWN
            | if has("nv-i") { CLASS_INLINE } else { 0 }
            | if has("nv-p") { CLASS_PARA } else { 0 };
        true
    }

    /// `(nv-i, nv-p)` class flags as last written, `None` while unknown.
    pub(crate) fn inline_flags(&self, id: NodeId) -> Option<(bool, bool)> {
        let f = self.get(id)?.class_flags;
        (f & CLASS_KNOWN != 0).then_some((f & CLASS_INLINE != 0, f & CLASS_PARA != 0))
    }

    /// Records `attr` = `value` (`None` = absent) and returns the DOM write it needs.
    pub(crate) fn attr(&mut self, id: NodeId, attr: CoreAttr, value: Option<&str>) -> AttrWrite {
        let key = opt_key(value);
        let slot = &mut self.row(id).attrs[attr as usize];
        if *slot == key {
            return AttrWrite::Keep;
        }
        *slot = key;
        if value.is_some() { AttrWrite::Set } else { AttrWrite::Remove }
    }

    /// Whether `attr` is known to hold `value` (`None` = known absent).
    pub(crate) fn attr_is(&self, id: NodeId, attr: CoreAttr, value: Option<&str>) -> bool {
        self.get(id).is_some_and(|r| r.attrs[attr as usize] == opt_key(value))
    }

    /// Records the ARIA attribute set (`mask` of present `ALL_ACCESSIBILITY_ATTRS`, `key` from
    /// [`fold_attr`]); `None` when unchanged, else the mask of previously present attributes.
    pub(crate) fn aria(&mut self, id: NodeId, mask: u32, key: u64) -> Option<u32> {
        let row = self.row(id);
        if row.aria == key && row.aria_mask == mask {
            return None;
        }
        let prev = row.aria_mask;
        (row.aria_mask, row.aria) = (mask, key);
        Some(prev)
    }

    /// A plugin wrote or removed `name` on `id`'s element: forget a core value of that name.
    pub(crate) fn invalidate_attr(&mut self, id: NodeId, name: &str) {
        let Some(row) = self.rows.get_mut(id.index()).filter(|r| r.node == id) else {
            return;
        };
        if name == "class" {
            (row.class, row.class_flags) = (UNKNOWN, 0);
        } else if let Some(attr) = CoreAttr::ALL.iter().find(|a| a.name() == name) {
            row.attrs[*attr as usize] = UNKNOWN;
        } else if let Some(bit) = crate::aria::ALL_ACCESSIBILITY_ATTRS.iter().position(|&a| a == name) {
            (row.aria, row.aria_mask) = (UNKNOWN, row.aria_mask | 1 << bit);
        }
    }

    /// Something other than the text sync replaced `id`'s child nodes (plugin inner HTML).
    pub(crate) fn invalidate_text(&mut self, id: NodeId) {
        if let Some(row) = self.rows.get_mut(id.index()).filter(|r| r.node == id) {
            row.text = UNKNOWN;
        }
    }

    /// Records own `text` and returns the DOM change it needs.
    pub(crate) fn text(&mut self, id: NodeId, text: &str) -> TextWrite {
        let key = if text.is_empty() { ABSENT } else { value_key(text) };
        let row = self.row(id);
        let prev = std::mem::replace(&mut row.text, key);
        match (prev, key) {
            (UNKNOWN, _) => TextWrite::Canonicalize,
            (p, k) if p == k => TextWrite::Keep,
            (ABSENT, _) => TextWrite::Insert,
            (_, ABSENT) => TextWrite::Remove,
            _ => TextWrite::Replace,
        }
    }

    /// The SSR `data-nv-html-hash` of `id`'s adopted element, while unclaimed.
    pub(crate) fn ssr_inner_hash(&self, id: NodeId) -> Option<u64> {
        self.get(id)?.ssr_inner_hash
    }

    /// A plugin claimed (wrote or cleared) `id`'s inner HTML; the SSR hash attribute is gone.
    pub(crate) fn claim_ssr_inner(&mut self, id: NodeId) {
        if let Some(row) = self.rows.get_mut(id.index()).filter(|r| r.node == id) {
            row.ssr_inner_hash = None;
        }
    }
}

#[cfg(test)]
#[path = "shadow_tests.rs"]
mod tests;
