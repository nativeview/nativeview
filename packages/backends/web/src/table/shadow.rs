//! `DomShadow`: what the live DOM sync last wrote onto each element it owns, as seeded `xxh64`
//! keys in a dense slab by node slot index ([INV:web-no-dom-readback]).
//!
//! The backend owns the elements it mounts, so the sync compares the store against this record
//! instead of reading the DOM back: an unchanged value costs no JS call, a changed one exactly
//! one write. Ownership of attribute names is disjoint: a name a plugin wrote (its mirror,
//! [`plugin_owns`]) is the plugin's, and the core neither writes nor removes it until the plugin
//! releases it ([`DomShadow::release_attr`] queues the node for a core re-sync). External
//! mutation of owned elements is outside the contract: it survives until the store changes that
//! value. Elements adopted from SSR start [`UNKNOWN`], so their first sync writes every value
//! once (text keeps its adopted text node). Keys use a per-backend random seed, so text cannot be
//! crafted to collide with the previous value.

use std::collections::HashMap;

use nativeview_store::NodeId;

use crate::aria::ALL_ACCESSIBILITY_ATTRS;

/// The value is not on the element.
const ABSENT: u64 = 0;
/// Never written by this backend: the next sync writes it unconditionally.
const UNKNOWN: u64 = 1;

const ARIA_N: usize = ALL_ACCESSIBILITY_ATTRS.len();
const _: () = assert!(ARIA_N <= 32, "ARIA presence masks are u32");
const NO_ARIA: u32 = u32::MAX;

/// Whether a plugin owns attribute `name` on the element (`setAttribute` lowercases HTML names).
#[inline]
pub(crate) fn plugin_owns(plugin_attrs: &[(String, String)], name: &str) -> bool {
    plugin_attrs.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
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
    Dir,
    AnchorName,
    AnchorScope,
    Theme,
    Hidden,
    Inert,
}

impl CoreAttr {
    pub(crate) const ALL: [CoreAttr; 18] = [
        Self::Style, Self::Overlay, Self::Id, Self::TestId, Self::Slot, Self::Disabled,
        Self::AriaDisabled, Self::TabIndex, Self::Capture, Self::KeepFocus, Self::Autofocus,
        Self::Draggable, Self::Dir, Self::AnchorName, Self::AnchorScope, Self::Theme,
        Self::Hidden, Self::Inert,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Style => "style",
            Self::Overlay => "data-nv-overlay",
            Self::Id => "id",
            Self::TestId => "data-testid",
            Self::Slot => "data-slot",
            Self::Disabled => "disabled",
            Self::AriaDisabled => "aria-disabled",
            Self::TabIndex => "tabindex",
            Self::Capture => "data-nv-capture",
            Self::KeepFocus => "data-nv-keep-focus",
            Self::Autofocus => "autofocus",
            Self::Draggable => "draggable",
            Self::Dir => "dir",
            Self::AnchorName => "data-nv-anchor-name",
            Self::AnchorScope => "data-nv-anchor-scope",
            Self::Theme => "data-nv-theme",
            Self::Hidden => "hidden",
            Self::Inert => "inert",
        }
    }

    fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.name().eq_ignore_ascii_case(name))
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
    /// Set the value of the existing own text node.
    Replace,
    /// Remove the own text node.
    Remove,
    /// State unknown (adopted element): keep the first leading text node, drop stray non-element
    /// nodes, set or insert the text.
    Canonicalize,
}

/// Namespace and tag. Only HTML folds case (`tagName` is upper case for HTML).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TagKey(u64);

const CLASS_KNOWN: u8 = 1;
const CLASS_INLINE: u8 = 2;
const CLASS_PARA: u8 = 4;

#[derive(Clone, Copy)]
struct Row {
    node: NodeId,
    tag: TagKey,
    class: u64,
    attrs: [u64; CoreAttr::ALL.len()],
    text: u64,
    /// Index into `DomShadow::aria` ([`NO_ARIA`]: no ARIA attribute was ever written).
    aria: u32,
    class_flags: u8,
}

impl Row {
    const fn unknown(node: NodeId) -> Self {
        Self {
            node,
            tag: TagKey(UNKNOWN),
            class: UNKNOWN,
            attrs: [UNKNOWN; CoreAttr::ALL.len()],
            text: UNKNOWN,
            aria: NO_ARIA,
            class_flags: 0,
        }
    }
}

/// One row's per-attribute ARIA keys and the mask of those that may be on the element.
#[derive(Clone, Copy)]
struct AriaKeys {
    present: u32,
    keys: [u64; ARIA_N],
}

impl AriaKeys {
    const fn filled(key: u64) -> Self {
        Self { present: if key == ABSENT { 0 } else { ((1u64 << ARIA_N) - 1) as u32 }, keys: [key; ARIA_N] }
    }

    /// Stores `key` for attribute `idx`; the previous key.
    fn set(&mut self, idx: usize, key: u64) -> u64 {
        if key == ABSENT { self.present &= !(1 << idx) } else { self.present |= 1 << idx }
        std::mem::replace(&mut self.keys[idx], key)
    }
}

#[derive(Default)]
pub(crate) struct DomShadow {
    seed: u64,
    #[cfg(target_arch = "wasm32")]
    pub(super) fragments: super::fragments::Fragments,
    /// Parents whose plugin cleared the DOM even though the store's child list may be unchanged.
    #[cfg(target_arch = "wasm32")]
    pub(crate) released_children: Vec<NodeId>,
    rows: Vec<Row>,
    /// Per-attribute ARIA keys of the rows that ever had ARIA, reused through `aria_free`.
    aria: Vec<AriaKeys>,
    aria_free: Vec<u32>,
    /// `data-nv-html-hash` of adopted SSR plugin inner HTML no plugin has claimed yet.
    ssr_inner: HashMap<NodeId, u64>,
    /// Attributes present on an adopted SSR element (one-shot match in `write_dom_attr` during
    /// the first hydrated commit so plugins skip redundant `setAttribute` writes).
    #[cfg(any(feature = "hydrate", test))]
    ssr_attrs: HashMap<NodeId, Vec<(String, u64)>>,
    /// The class list last written onto custom elements (their own code adds tokens of its own,
    /// so the core applies token diffs there instead of replacing the attribute).
    class_text: HashMap<NodeId, String>,
    /// Custom `NodeSelectors` `data-*` attributes last written per node (sparse: 0 bytes for nodes
    /// without custom `data-*` attributes).
    data_attrs: HashMap<NodeId, Vec<(String, u64)>>,
    /// Nodes whose plugin released a core-owned attribute name: the core writes it again.
    resync: Vec<NodeId>,
}

impl DomShadow {
    /// A shadow whose keys use `seed` (random per backend in the browser).
    pub(crate) fn new(seed: u64) -> Self {
        Self { seed, ..Self::default() }
    }

    /// Forgets every element (the live DOM was cleared); keeps the seed.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn clear(&mut self) {
        *self = Self::new(self.seed);
    }

    #[inline]
    fn key(&self, bytes: &[u8]) -> u64 {
        let h = nativeview_abi::xxh64(bytes, self.seed);
        if h <= UNKNOWN { h + 2 } else { h }
    }

    #[inline]
    fn opt_key(&self, value: Option<&str>) -> u64 {
        value.map_or(ABSENT, |v| self.key(v.as_bytes()))
    }

    /// The key of `<tag>` in namespace `ns` (`None` = HTML).
    pub(crate) fn tag_key(&self, ns: Option<&str>, tag: &str) -> TagKey {
        if let Some(ns) = ns {
            return TagKey(self.key(tag.as_bytes()) ^ self.key(ns.as_bytes()).rotate_left(1));
        }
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
        TagKey(self.key(lower))
    }

    fn get(&self, id: NodeId) -> Option<&Row> {
        self.rows.get(id.index()).filter(|r| r.node == id)
    }

    fn existing_mut(&mut self, id: NodeId) -> Option<&mut Row> {
        self.rows.get_mut(id.index()).filter(|r| r.node == id)
    }

    /// `id`'s row; a missing or stale (other generation) row starts [`UNKNOWN`].
    fn row(&mut self, id: NodeId) -> &mut Row {
        let idx = id.index();
        if idx >= self.rows.len() {
            self.rows.resize(idx + 1, Row::unknown(NodeId::NULL));
        }
        if self.rows[idx].node != id {
            self.free_aria(idx);
            self.rows[idx] = Row::unknown(id);
        }
        &mut self.rows[idx]
    }

    fn free_aria(&mut self, idx: usize) {
        let slot = std::mem::replace(&mut self.rows[idx].aria, NO_ARIA);
        if slot != NO_ARIA {
            self.aria_free.push(slot);
        }
    }

    /// `id` got a fresh element (`tag`) carrying only `data-nv-id`.
    pub(crate) fn created(&mut self, id: NodeId, tag: TagKey) {
        let aria = self.row(id).aria;
        self.class_text.remove(&id);
        self.data_attrs.remove(&id);
        let row = self.row(id);
        *row = Row {
            tag,
            class: ABSENT,
            attrs: [ABSENT; CoreAttr::ALL.len()],
            text: ABSENT,
            class_flags: CLASS_KNOWN,
            ..Row::unknown(id)
        };
        row.aria = aria;
        self.reset_aria(id, ABSENT);
    }

    /// `id`'s element was swapped for a fresh `tag` element that took over its child nodes.
    pub(crate) fn retagged(&mut self, id: NodeId, tag: TagKey) {
        let text = self.row(id).text;
        self.created(id, tag);
        self.row(id).text = text;
        #[cfg(any(feature = "hydrate", test))]
        self.ssr_attrs.remove(&id);
    }

    /// `id` adopted an SSR element (`tag`): values are unknown; `ssr_inner_hash` marks plugin
    /// inner HTML the own-text sync must leave alone until a plugin claims it.
    #[cfg(test)]
    pub(crate) fn adopted(&mut self, id: NodeId, tag: TagKey, ssr_inner_hash: Option<u64>) {
        *self.row(id) = Row { tag, ..Row::unknown(id) };
        self.class_text.remove(&id);
        self.data_attrs.remove(&id);
        self.ssr_attrs.remove(&id);
        self.reset_aria(id, UNKNOWN);
        match ssr_inner_hash {
            Some(h) => self.ssr_inner.insert(id, h),
            None => self.ssr_inner.remove(&id),
        };
    }

    /// `id` adopted an SSR element (`tag`) whose live attributes are seeded via
    /// [`Self::seed_adopted_attr`] immediately after: core and ARIA attributes start `ABSENT`
    /// (only attributes actually present on the SSR element are seeded), avoiding redundant
    /// `setAttribute` / `removeAttribute` mutations on the first hydrated commit. Own text stays
    /// `UNKNOWN` so `canonicalize_own_text` still binds the adopted text node once.
    #[cfg(any(all(target_arch = "wasm32", feature = "hydrate"), test))]
    pub(crate) fn adopted_seeded(&mut self, id: NodeId, tag: TagKey, ssr_inner_hash: Option<u64>) {
        self.created(id, tag);
        self.row(id).text = UNKNOWN;
        // Presence of the key also identifies adopted nodes with no plugin attributes.
        self.ssr_attrs.insert(id, Vec::new());
        match ssr_inner_hash {
            Some(h) => self.ssr_inner.insert(id, h),
            None => self.ssr_inner.remove(&id),
        };
    }

    /// Seeds one attribute read from an adopted SSR element during `pair_pending_hydration`.
    /// Core and ARIA attributes populate `DomShadow` directly; all non-internal, non-`class`,
    /// non-`open` attributes are also recorded in `ssr_attrs` so plugin `set_attr` calls skip
    /// no-op DOM writes on the first hydrated commit.
    #[cfg(any(all(target_arch = "wasm32", feature = "hydrate"), test))]
    pub(crate) fn seed_adopted_attr(&mut self, id: NodeId, name: &str, value: &str, skip_class: bool) {
        if name.eq_ignore_ascii_case("data-nv-id")
            || name.eq_ignore_ascii_case("data-nv-ssr-hash")
            || name.eq_ignore_ascii_case(crate::table_system::INNER_HTML_HASH_ATTR)
            || name.eq_ignore_ascii_case(crate::html::CUSTOM_CLASS_HASH_ATTR)
            || name.eq_ignore_ascii_case(crate::document_host::MOUNT_ROOT_ATTR)
            || name.eq_ignore_ascii_case(crate::document_host::MOUNT_ROOT_SCOPE_ATTR)
        {
            return;
        }
        if name.eq_ignore_ascii_case("class") {
            if !skip_class {
                let _ = self.class(id, value);
            }
            return;
        }
        if let Some(core_attr) = CoreAttr::of(name) {
            let _ = self.attr(id, core_attr, Some(value));
        } else if let Some(aria_idx) = ALL_ACCESSIBILITY_ATTRS
            .iter()
            .position(|a| a.eq_ignore_ascii_case(name))
        {
            let _ = self.aria_attr(id, aria_idx, Some(value));
        } else if name.starts_with("data-") && !name.starts_with("data-nv") {
            let key = self.key(value.as_bytes());
            self.data_attrs.entry(id).or_default().push((name.to_owned(), key));
        }
        // Browser-mutable `open` (`<details>` / `<dialog>`) must always be reasserted.
        if !name.eq_ignore_ascii_case("open") {
            let key = self.key(value.as_bytes());
            self.ssr_attrs.entry(id).or_default().push((name.to_owned(), key));
        }
    }

    /// One-shot check for plugin `write_dom_attr`: consumes any adopted SSR attribute `name` on
    /// `id` and returns `true` iff its SSR value matched `value`.
    #[cfg(any(all(target_arch = "wasm32", feature = "hydrate"), test))]
    pub(crate) fn take_matching_ssr_attr(&mut self, id: NodeId, name: &str, value: &str) -> bool {
        let wanted = self.key(value.as_bytes());
        let Some(attrs) = self.ssr_attrs.get_mut(&id) else {
            return false;
        };
        let Some(pos) = attrs.iter().position(|(k, _)| k == name) else {
            return false;
        };
        let (_, stored) = attrs.swap_remove(pos);
        stored == wanted
    }

    /// Drops any unconsumed adopted SSR attribute `name` for `id` (e.g. when a plugin removes it).
    #[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
    pub(crate) fn clear_ssr_attr(&mut self, id: NodeId, name: &str) {
        if let Some(attrs) = self.ssr_attrs.get_mut(&id) {
            if let Some(pos) = attrs.iter().position(|(k, _)| k == name) {
                attrs.swap_remove(pos);
            }
        }
    }

    #[cfg(any(all(target_arch = "wasm32", feature = "hydrate"), test))]
    pub(crate) fn is_hydrating(&self, node: NodeId) -> bool {
        self.ssr_attrs.contains_key(&node)
    }

    /// Frees all remaining adopted SSR attribute records once the first hydrated commit finishes.
    #[cfg(any(all(target_arch = "wasm32", feature = "hydrate"), test))]
    pub(crate) fn clear_ssr_attrs(&mut self) {
        self.ssr_attrs.clear();
    }

    /// Owned tokens on a custom element. An unknown baseline needs a first write.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn class_text(&self, id: NodeId) -> Option<&str> {
        self.class_text.get(&id).map(String::as_str)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn set_class_text(&mut self, id: NodeId, classes: String) {
        self.class_text.insert(id, classes);
    }

    pub(crate) fn removed(&mut self, id: NodeId) {
        self.class_text.remove(&id);
        self.data_attrs.remove(&id);
        if self.get(id).is_some() {
            let idx = id.index();
            self.free_aria(idx);
            self.rows[idx] = Row::unknown(NodeId::NULL);
        }
        self.ssr_inner.remove(&id);
        #[cfg(any(feature = "hydrate", test))]
        self.ssr_attrs.remove(&id);
    }

    /// Sets every ARIA key of `id` to `key` (allocating keys only for unknown state).
    fn reset_aria(&mut self, id: NodeId, key: u64) {
        let slot = self.row(id).aria;
        if slot != NO_ARIA {
            self.aria[slot as usize] = AriaKeys::filled(key);
        } else if key != ABSENT {
            let slot = self.alloc_aria(key);
            self.row(id).aria = slot;
        }
    }

    fn alloc_aria(&mut self, fill: u64) -> u32 {
        if let Some(slot) = self.aria_free.pop() {
            self.aria[slot as usize] = AriaKeys::filled(fill);
            slot
        } else {
            self.aria.push(AriaKeys::filled(fill));
            (self.aria.len() - 1) as u32
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn write_inner_html(&self, id: NodeId, el: &web_sys::Element, html: &str) {
        self.fragments.write(self.get(id).map(|row| row.tag), el, html);
    }

    /// Whether `id`'s element is known to be `tag`.
    pub(crate) fn tag_is(&self, id: NodeId, tag: TagKey) -> bool {
        self.get(id).is_some_and(|r| r.tag == tag)
    }

    /// Records `class`; the DOM write it needs (`Remove` for no classes).
    pub(crate) fn class(&mut self, id: NodeId, classes: &str) -> AttrWrite {
        let key = if classes.is_empty() { ABSENT } else { self.key(classes.as_bytes()) };
        let row = self.row(id);
        if row.class == key {
            return AttrWrite::Keep;
        }
        row.class = key;
        let has = |t: &str| classes.split_ascii_whitespace().any(|c| c == t);
        row.class_flags = CLASS_KNOWN
            | if has("nv-i") { CLASS_INLINE } else { 0 }
            | if has("nv-p") { CLASS_PARA } else { 0 };
        if key == ABSENT { AttrWrite::Remove } else { AttrWrite::Set }
    }

    /// `(nv-i, nv-p)` class flags as last written, `None` while unknown.
    pub(crate) fn inline_flags(&self, id: NodeId) -> Option<(bool, bool)> {
        let f = self.get(id)?.class_flags;
        (f & CLASS_KNOWN != 0).then_some((f & CLASS_INLINE != 0, f & CLASS_PARA != 0))
    }

    /// Records `attr` = `value` (`None` = absent) and returns the DOM write it needs.
    pub(crate) fn attr(&mut self, id: NodeId, attr: CoreAttr, value: Option<&str>) -> AttrWrite {
        let key = self.opt_key(value);
        let slot = &mut self.row(id).attrs[attr as usize];
        if *slot == key {
            return AttrWrite::Keep;
        }
        *slot = key;
        if value.is_some() { AttrWrite::Set } else { AttrWrite::Remove }
    }

    /// Whether `attr` is known to hold `value` (`None` = known absent).
    pub(crate) fn attr_is(&self, id: NodeId, attr: CoreAttr, value: Option<&str>) -> bool {
        self.get(id).is_some_and(|r| r.attrs[attr as usize] == self.opt_key(value))
    }

    /// Records ARIA attribute `idx` (of `ALL_ACCESSIBILITY_ATTRS`) = `value` (`None` = absent);
    /// `true` when the DOM needs the write.
    pub(crate) fn aria_attr(&mut self, id: NodeId, idx: usize, value: Option<&str>) -> bool {
        let key = self.opt_key(value);
        let mut slot = self.row(id).aria;
        if slot == NO_ARIA {
            if key == ABSENT {
                return false;
            }
            slot = self.alloc_aria(ABSENT);
            self.row(id).aria = slot;
        }
        self.aria[slot as usize].set(idx, key) != key
    }

    /// The ARIA attributes of `id` that may be on the element (known present or unknown).
    pub(crate) fn aria_present(&self, id: NodeId) -> u32 {
        let Some(row) = self.get(id).filter(|r| r.aria != NO_ARIA) else {
            return 0;
        };
        self.aria[row.aria as usize].present
    }

    /// A plugin wrote `name` on `id`'s element: forget a core value of that name.
    pub(crate) fn invalidate_attr(&mut self, id: NodeId, name: &str) {
        let aria_idx = ALL_ACCESSIBILITY_ATTRS.iter().position(|a| a.eq_ignore_ascii_case(name));
        let Some(row) = self.existing_mut(id) else {
            return;
        };
        if name.eq_ignore_ascii_case("class") {
            (row.class, row.class_flags) = (UNKNOWN, 0);
            return;
        }
        if let Some(attr) = CoreAttr::of(name) {
            row.attrs[attr as usize] = UNKNOWN;
            return;
        }
        let Some(idx) = aria_idx else {
            return;
        };
        let mut slot = row.aria;
        if slot == NO_ARIA {
            slot = self.alloc_aria(ABSENT);
            self.rows[id.index()].aria = slot;
        }
        self.aria[slot as usize].set(idx, UNKNOWN);
    }

    /// A plugin removed `name` from `id`'s element: forget the core value and, for a core-owned
    /// name, queue `id` so the core writes its own value again.
    pub(crate) fn release_attr(&mut self, id: NodeId, name: &str) {
        self.invalidate_attr(id, name);
        let core = name.eq_ignore_ascii_case("class")
            || CoreAttr::of(name).is_some()
            || ALL_ACCESSIBILITY_ATTRS.iter().any(|a| a.eq_ignore_ascii_case(name));
        if core && self.get(id).is_some() && !self.resync.contains(&id) {
            self.resync.push(id);
        }
    }

    /// Nodes queued by [`Self::release_attr`].
    pub(crate) fn take_resync(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.resync)
    }

    /// Something other than the text sync replaced `id`'s child nodes (plugin inner HTML).
    pub(crate) fn invalidate_text(&mut self, id: NodeId) {
        if let Some(row) = self.existing_mut(id) {
            row.text = UNKNOWN;
        }
    }

    /// Records own `text` and returns the DOM change it needs.
    pub(crate) fn text(&mut self, id: NodeId, text: &str) -> TextWrite {
        let key = if text.is_empty() { ABSENT } else { self.key(text.as_bytes()) };
        let prev = std::mem::replace(&mut self.row(id).text, key);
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
        self.ssr_inner.get(&id).copied()
    }

    /// Diffs custom `NodeSelectors` `data-*` attributes for `id`, invoking `on_set` only for new
    /// or changed values and `on_remove` for any previously applied key absent from `desired`.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn sync_data_attrs<'a, I>(
        &mut self,
        id: NodeId,
        desired: I,
        mut on_set: impl FnMut(&str, &str),
        mut on_remove: impl FnMut(&str),
    ) where
        I: Iterator<Item = (&'a str, &'a str)>,
    {
        let mut iter = desired.peekable();
        if iter.peek().is_none() {
            if let Some(prev) = self.data_attrs.remove(&id) {
                for (name, _) in prev {
                    on_remove(&name);
                }
            }
            return;
        }
        let mut prev = self.data_attrs.remove(&id).unwrap_or_default();
        let mut next = Vec::with_capacity(prev.len().max(2));
        for (key, val) in iter {
            let val_key = self.key(val.as_bytes());
            if let Some(pos) = prev.iter().position(|(n, _)| n.strip_prefix("data-") == Some(key)) {
                let (name, old_key) = prev.swap_remove(pos);
                if old_key != val_key {
                    on_set(&name, val);
                }
                next.push((name, val_key));
            } else {
                let mut name = String::with_capacity(5 + key.len());
                name.push_str("data-");
                name.push_str(key);
                on_set(&name, val);
                next.push((name, val_key));
            }
        }
        for (stale_name, _) in prev {
            on_remove(&stale_name);
        }
        self.data_attrs.insert(id, next);
    }

    /// A plugin claimed (wrote or cleared) `id`'s inner HTML; the SSR hash attribute is gone.
    pub(crate) fn claim_ssr_inner(&mut self, id: NodeId) {
        self.ssr_inner.remove(&id);
        #[cfg(any(feature = "hydrate", test))]
        self.ssr_attrs.remove(&id);
    }
}

#[cfg(test)]
#[path = "shadow_tests.rs"]
mod tests;
