//! Composable [`RulePredicate`] / [`StatePredicate`] owned builders and zero-copy `Copy`
//! [`RulePredicateView`] with deterministic [`RulePredicateView::layer_rank`].

use std::sync::Arc;

use nativeview_abi::{Key64, define_bitflags};

use crate::container::ContainerQuery;
use crate::interaction::InteractionState;
use crate::media::MediaQuery;

/// Maximum number of `@container` atoms conjoined in a single [`RulePredicate`].
pub const MAX_CONTAINER_ATOMS: usize = 4;

/// Maximum number of `data-*` attribute match atoms conjoined in a single [`StatePredicate`].
pub const MAX_ATTR_ATOMS: usize = 4;

define_bitflags! {
    /// Structural pseudo-class flags on a [`StatePredicate`].
    #[derive(Default)]
    pub struct StructuralFlags(u8) {
        /// Matches every element except the first non-hidden child (`~ .cls`).
        const NOT_FIRST_CHILD = 1 << 0;
        /// Parent-authored child divider (`divide-x` / `divide-y`): applies the patch to every
        /// direct child of this node except its first non-hidden child.
        const CHILDREN_NOT_FIRST = 1 << 1;
    }
}

/// One `data-*` attribute match predicate (`data-<key>` presence or exact `data-<key>="<val>"`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AttrMatch {
    /// Lowercase attribute key without the `data-` prefix (`[a-z0-9_-]`, `1..=64` bytes).
    pub key: Arc<str>,
    /// Optional required exact attribute value (`None` = attribute presence check).
    pub value: Option<Arc<str>>,
}

impl AttrMatch {
    /// Matches presence of `data-<key>`.
    #[inline]
    pub fn exists(key: impl Into<Arc<str>>) -> Self {
        Self {
            key: key.into(),
            value: None,
        }
    }

    /// Matches `data-<key>="<value>"`.
    #[inline]
    pub fn equals(key: impl Into<Arc<str>>, value: impl Into<Arc<str>>) -> Self {
        Self {
            key: key.into(),
            value: Some(value.into()),
        }
    }
}

/// Zero-copy borrowed view of one [`AttrMatch`] decoded from flat `StyleRules` words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttrMatchView<'a> {
    /// Precomputed `Key64::of(key)` for O(1) native matching.
    pub key_hash: Key64,
    /// Validated attribute key (without `data-` prefix).
    pub key: &'a str,
    /// Optional precomputed `(Key64::of(val), val)` for exact value matching.
    pub value: Option<(Key64, &'a str)>,
}

/// One `@container` predicate atom combining an optional container name and [`ContainerQuery`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContainerAtom {
    /// Optional target container name (`@container <name> (...)`).
    pub name: Option<Arc<str>>,
    /// Size or anchored-fallback query predicate.
    pub query: ContainerQuery,
}

impl ContainerAtom {
    /// Creates an unnamed `@container (...)` predicate atom.
    #[inline]
    pub const fn unnamed(query: ContainerQuery) -> Self {
        Self { name: None, query }
    }

    /// Creates a named `@container <name> (...)` predicate atom.
    #[inline]
    pub fn named(name: impl Into<Arc<str>>, mut query: ContainerQuery) -> Self {
        query.flags |= crate::container::CONTAINER_FLAG_HAS_NAME;
        Self {
            name: Some(name.into()),
            query,
        }
    }
}

/// Zero-copy borrowed view of one [`ContainerAtom`] decoded from flat `StyleRules` words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerAtomView<'a> {
    /// `Key64(0)` when unnamed; `Key64::of(name)` when named.
    pub name_key: Key64,
    /// Borrowed container name, if named.
    pub name: Option<&'a str>,
    /// Decoded container query predicate.
    pub query: ContainerQuery,
}

/// Named or unnamed `group` / `peer` state predicate atom.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TargetStateMatch {
    /// Optional target name (`group/<name>` or `peer/<name>`); `None` = unnamed `.group` / `.peer`.
    pub name: Option<Arc<str>>,
    /// Required [`InteractionState`] bits on the matching group ancestor or preceding peer sibling.
    pub state: InteractionState,
}

impl TargetStateMatch {
    /// Creates an unnamed `.group` or `.peer` state predicate.
    #[inline]
    pub const fn unnamed(state: InteractionState) -> Self {
        Self { name: None, state }
    }

    /// Creates a named `group/<name>` or `peer/<name>` state predicate.
    #[inline]
    pub fn named(name: impl Into<Arc<str>>, state: InteractionState) -> Self {
        Self {
            name: Some(name.into()),
            state,
        }
    }
}

/// Zero-copy borrowed view of one [`TargetStateMatch`] decoded from flat `StyleRules` words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetStateMatchView<'a> {
    /// `Key64(0)` when unnamed; `Key64::of(name)` when named.
    pub name_key: Key64,
    /// Borrowed target name, if named.
    pub name: Option<&'a str>,
    /// Required [`InteractionState`] bits on the target ancestor/sibling.
    pub state: InteractionState,
}

/// Bounded `:has(...)` child/descendant predicate (`:has(:checked)`, `:has(> [data-active])`, etc.).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct HasChildPredicate {
    /// Required [`InteractionState`] bits on a matching child/descendant (`NONE` = any state).
    pub state: InteractionState,
    /// Optional required `data-*` attribute on the matching child/descendant.
    pub attr: Option<AttrMatch>,
    /// When `true`, matches direct children only (`:has(> ...)`).
    pub direct_only: bool,
}

impl HasChildPredicate {
    /// Creates a `:has(<state>)` descendant predicate.
    #[inline]
    pub const fn state(state: InteractionState, direct_only: bool) -> Self {
        Self {
            state,
            attr: None,
            direct_only,
        }
    }

    /// Creates a `:has([data-...])` attribute predicate.
    #[inline]
    pub const fn attr(attr: AttrMatch, direct_only: bool) -> Self {
        Self {
            state: InteractionState::NONE,
            attr: Some(attr),
            direct_only,
        }
    }

    /// Returns `true` when neither `state` nor `attr` is specified.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.state.is_empty() && self.attr.is_none()
    }
}

/// Zero-copy borrowed view of [`HasChildPredicate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HasChildPredicateView<'a> {
    /// Required [`InteractionState`] bits on a matching child/descendant.
    pub state: InteractionState,
    /// Optional required `data-*` attribute on the matching child/descendant.
    pub attr: Option<AttrMatchView<'a>>,
    /// When `true`, inspects direct children only.
    pub direct_only: bool,
}

/// Interactive, semantic, group, peer, `data-*`, `:has()`, and structural half of [`RulePredicate`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct StatePredicate {
    /// Required state bits on the node itself (also accepts shorthand `InteractionState::GROUP_*` bits).
    pub self_mask: InteractionState,
    /// Optional ancestor `group` / `group/<name>` state predicate.
    pub group: Option<TargetStateMatch>,
    /// Optional preceding-sibling `peer` / `peer/<name>` state predicate.
    pub peer: Option<TargetStateMatch>,
    /// Up to [`MAX_ATTR_ATOMS`] `data-*` attribute match predicates.
    pub attrs: Vec<AttrMatch>,
    /// Optional bounded `:has(...)` child/descendant predicate.
    pub has_child: Option<HasChildPredicate>,
    /// Structural pseudo-classes ([`StructuralFlags::NOT_FIRST_CHILD`]).
    pub structural: StructuralFlags,
}

impl StatePredicate {
    /// Creates a predicate matching only `self_mask`.
    #[inline]
    pub const fn self_state(self_mask: InteractionState) -> Self {
        Self {
            self_mask,
            group: None,
            peer: None,
            attrs: Vec::new(),
            has_child: None,
            structural: StructuralFlags::NONE,
        }
    }

    /// Returns `true` when no state, group, peer, attribute, `:has()`, or structural constraint is set.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.self_mask.is_empty()
            && self.group.is_none()
            && self.peer.is_none()
            && self.attrs.is_empty()
            && self.has_child.is_none()
            && self.structural.is_empty()
    }
}

/// Composable conjunction of optional `@media`, `0..=4` `@container`, and [`StatePredicate`] atoms.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct RulePredicate {
    /// Optional `@media` viewport/environment predicate.
    pub media: Option<MediaQuery>,
    /// `0..=4` `@container` predicate atoms (all must match).
    pub containers: Vec<ContainerAtom>,
    /// State, group, peer, `data-*`, `:has()`, and structural predicates.
    pub state: StatePredicate,
}

impl RulePredicate {
    /// Creates a pure `@media` predicate.
    #[inline]
    pub const fn media(query: MediaQuery) -> Self {
        Self {
            media: Some(query),
            containers: Vec::new(),
            state: StatePredicate::self_state(InteractionState::NONE),
        }
    }

    /// Creates a pure unnamed `@container` predicate.
    #[inline]
    pub fn container(query: ContainerQuery) -> Self {
        Self {
            media: None,
            containers: vec![ContainerAtom::unnamed(query)],
            state: StatePredicate::default(),
        }
    }

    /// Creates a pure named `@container <name>` predicate.
    #[inline]
    pub fn named_container(name: impl Into<Arc<str>>, query: ContainerQuery) -> Self {
        Self {
            media: None,
            containers: vec![ContainerAtom::named(name, query)],
            state: StatePredicate::default(),
        }
    }

    /// Creates a pure [`InteractionState`] predicate.
    #[inline]
    pub const fn state(mask: InteractionState) -> Self {
        Self {
            media: None,
            containers: Vec::new(),
            state: StatePredicate::self_state(mask),
        }
    }

    /// Creates a predicate from a full [`StatePredicate`].
    #[inline]
    pub const fn from_state_predicate(state: StatePredicate) -> Self {
        Self {
            media: None,
            containers: Vec::new(),
            state,
        }
    }

    /// Returns `true` when no media, container, or state predicate atom is present.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.media.is_none() && self.containers.is_empty() && self.state.is_empty()
    }

    /// Adds or replaces the `@media` predicate atom.
    #[inline]
    pub fn with_media(mut self, query: MediaQuery) -> Self {
        self.media = Some(query);
        self
    }

    /// Appends a `@container` predicate atom.
    #[inline]
    pub fn with_container(mut self, atom: ContainerAtom) -> Self {
        self.containers.push(atom);
        self
    }

    /// Combines `mask` into `self.state.self_mask`.
    #[inline]
    pub fn with_self_state(mut self, mask: InteractionState) -> Self {
        self.state.self_mask |= mask;
        self
    }

    /// Sets the `group` / `group/<name>` state predicate.
    #[inline]
    pub fn with_group(mut self, group: TargetStateMatch) -> Self {
        self.state.group = Some(group);
        self
    }

    /// Sets the `peer` / `peer/<name>` state predicate.
    #[inline]
    pub fn with_peer(mut self, peer: TargetStateMatch) -> Self {
        self.state.peer = Some(peer);
        self
    }

    /// Appends a `data-*` attribute match predicate.
    #[inline]
    pub fn with_attr(mut self, attr: AttrMatch) -> Self {
        self.state.attrs.push(attr);
        self
    }

    /// Sets the bounded `:has(...)` child/descendant predicate.
    #[inline]
    pub fn with_has_child(mut self, has_child: HasChildPredicate) -> Self {
        self.state.has_child = Some(has_child);
        self
    }

    /// Sets structural pseudo-class flags (e.g. [`StructuralFlags::NOT_FIRST_CHILD`]).
    #[inline]
    pub fn with_structural(mut self, flags: StructuralFlags) -> Self {
        self.state.structural |= flags;
        self
    }
}

/// Zero-copy, stack-resident (`Copy`) borrowed view of a decoded [`RulePredicate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RulePredicateView<'a> {
    /// Optional `@media` predicate.
    pub media: Option<MediaQuery>,
    /// Number of active entries in [`Self::containers`] (`0..=4`).
    pub container_count: u8,
    /// Stack-resident `@container` atoms (`containers[..container_count]`).
    pub containers: [Option<ContainerAtomView<'a>>; MAX_CONTAINER_ATOMS],
    /// Self `InteractionState` bitmask (may include shorthand `GROUP_*` bits).
    pub self_mask: InteractionState,
    /// Optional ancestor `group` / `group/<name>` state predicate.
    pub group: Option<TargetStateMatchView<'a>>,
    /// Optional preceding-sibling `peer` / `peer/<name>` state predicate.
    pub peer: Option<TargetStateMatchView<'a>>,
    /// Number of active entries in [`Self::attrs`] (`0..=4`).
    pub attr_count: u8,
    /// Stack-resident `data-*` attribute atoms (`attrs[..attr_count]`).
    pub attrs: [Option<AttrMatchView<'a>>; MAX_ATTR_ATOMS],
    /// Optional bounded `:has(...)` child/descendant predicate.
    pub has_child: Option<HasChildPredicateView<'a>>,
    /// Structural pseudo-class flags.
    pub structural: StructuralFlags,
}

impl<'a> RulePredicateView<'a> {
    /// Empty predicate matching unconditionally.
    pub const EMPTY: Self = Self {
        media: None,
        container_count: 0,
        containers: [None; MAX_CONTAINER_ATOMS],
        self_mask: InteractionState::NONE,
        group: None,
        peer: None,
        attr_count: 0,
        attrs: [None; MAX_ATTR_ATOMS],
        has_child: None,
        structural: StructuralFlags::NONE,
    };

    /// Iterates active [`ContainerAtomView`] entries (`0..=4`).
    #[inline]
    pub fn containers_iter(&self) -> impl Iterator<Item = ContainerAtomView<'a>> + '_ {
        self.containers[..self.container_count as usize]
            .iter()
            .filter_map(|c| *c)
    }

    /// Iterates active [`AttrMatchView`] entries (`0..=4`).
    #[inline]
    pub fn attrs_iter(&self) -> impl Iterator<Item = AttrMatchView<'a>> + '_ {
        self.attrs[..self.attr_count as usize]
            .iter()
            .filter_map(|a| *a)
    }

    /// Returns `true` when this predicate carries at least one `@container` atom.
    #[inline]
    pub const fn has_containers(&self) -> bool {
        self.container_count > 0
    }

    /// Returns `true` when this predicate carries any state, group, peer, attribute, `:has()`,
    /// or structural constraint.
    #[inline]
    pub const fn has_state(&self) -> bool {
        !self.self_mask.is_empty()
            || self.group.is_some()
            || self.peer.is_some()
            || self.attr_count > 0
            || self.has_child.is_some()
            || !self.structural.is_empty()
    }

    /// The states of the node itself that this predicate asks for, if it asks for nothing else (a
    /// `@media` or `@container` query, a group, a peer, an attribute, a child or a position). The
    /// rule then holds whenever the node is in them.
    #[inline]
    #[must_use]
    pub const fn only_self_states(&self) -> Option<InteractionState> {
        if self.media.is_some()
            || self.container_count > 0
            || self.group.is_some()
            || self.peer.is_some()
            || self.attr_count > 0
            || self.has_child.is_some()
            || !self.structural.is_empty()
        {
            return None;
        }
        Some(self.self_mask)
    }

    /// Returns `true` when this predicate references hover (`:hover`, `group-hover`, `peer-hover`,
    /// or `:has(:hover)`) and therefore needs `@media (hover:hover)` guarding on touch devices.
    #[inline]
    pub const fn has_hover(&self) -> bool {
        if self
            .self_mask
            .intersects(InteractionState::from_bits_truncate(
                InteractionState::HOVER.bits() | InteractionState::GROUP_HOVER.bits(),
            ))
        {
            return true;
        }
        if let Some(g) = self.group
            && g.state.contains(InteractionState::HOVER)
        {
            return true;
        }
        if let Some(p) = self.peer
            && p.state.contains(InteractionState::HOVER)
        {
            return true;
        }
        if let Some(h) = self.has_child
            && h.state.contains(InteractionState::HOVER)
        {
            return true;
        }
        false
    }

    /// Media/container axis rank (`0` = none, `1` = `@media`, `2` = `@container`, `3` = both).
    #[inline]
    pub const fn axis_rank(&self) -> u8 {
        (self.media.is_some() as u8) | ((self.container_count > 0) as u8 * 2)
    }

    /// Highest-priority state cascade tier (`0..=8`), or `None` when no state/selector atom is set.
    #[inline]
    pub const fn state_tier(&self) -> Option<u8> {
        let mut tier: Option<u8> = match self.self_mask.cascade_tier() {
            Some(t) => Some(t as u8),
            None => None,
        };
        if self.group.is_some() || self.peer.is_some() || !self.structural.is_empty() {
            tier = match tier {
                Some(t) => Some(t),
                None => Some(0),
            };
        }
        if self.attr_count > 0 || self.has_child.is_some() {
            tier = match tier {
                Some(t) if t >= 1 => Some(t),
                _ => Some(1),
            };
        }
        tier
    }

    /// Deterministic total cascade layer rank (`0..LAYER_COUNT`) matching Web CSS `@layer` order.
    #[inline]
    pub const fn layer_rank(&self) -> u8 {
        let axis = self.axis_rank();
        match self.state_tier() {
            None => axis,
            Some(st) => 4 + st * 4 + axis,
        }
    }

    /// Within-layer tie-break sort key (55 bits, strictly monotone in ascending tier priority)
    /// placing compound selectors strictly above subsets while preserving declaration order for
    /// equal predicates. Normalizes unnamed `pred.group` states into the same `GROUP_*` bit
    /// positions as `self_mask`, so `InteractionState::GROUP_HOVER` and
    /// `TargetStateMatch::unnamed(InteractionState::HOVER)` sort identically.
    #[inline]
    pub const fn cascade_sub_order(&self) -> u64 {
        const MAPPED_GROUP_SOURCES: u32 = InteractionState::OPEN.bits()
            | InteractionState::HOVER.bits()
            | InteractionState::FOCUS_WITHIN.bits()
            | InteractionState::FOCUS.bits()
            | InteractionState::FOCUS_VISIBLE.bits()
            | InteractionState::ACTIVE.bits()
            | InteractionState::DISABLED.bits();

        // Bits 39..=45: self LIVE_MASK (FOCUS_WITHIN..=DISABLED)
        let live = ((self.self_mask.bits() & InteractionState::LIVE_MASK.bits()) >> 20) as u64;
        // Bits 28..=38: self SEMANTIC_MASK (READ_ONLY..=INVALID)
        let semantic = ((self.self_mask.bits() & InteractionState::SEMANTIC_MASK.bits()) >> 8) as u64;
        // Bits 23..=27: bounded `:has(...)` child predicate (presence + 4-bit tier 0..=8)
        let has_child = match self.has_child {
            None => 0u64,
            Some(h) => {
                let tier = match h.state.cascade_tier() {
                    Some(t) => (t as u64) & 0xF,
                    None => 0,
                };
                0x10 | tier
            }
        };
        // Bits 20..=22: custom `data-*` attribute match count (0..=4)
        let attrs = (self.attr_count as u64) & 0x7;
        // Bits 10..=19: `peer` preceding-sibling predicate
        let peer = match self.peer {
            None => 0u64,
            Some(p) => {
                let tier = match p.state.cascade_tier() {
                    Some(t) => (t as u64) & 0xF,
                    None => 0,
                };
                let ones = p.state.bits().count_ones() as u64;
                let ones_clamped = if ones > 0x7 { 0x7 } else { ones };
                let named = p.name.is_some() as u64;
                (1u64 << 9) | (tier << 5) | (ones_clamped << 2) | (named << 1) | 1
            }
        };
        // Bits 1..=9: normalized ancestor `group` predicate (`GROUP_HOVER` == `group(unnamed, HOVER)`)
        let mut group_bits = (self.self_mask.bits() & InteractionState::GROUP_MASK.bits()) as u64;
        let mut group_extra = 0u64;
        if let Some(g) = self.group {
            group_bits |= InteractionState::from_group_ancestor(g.state).bits() as u64;
            if (g.state.bits() & !MAPPED_GROUP_SOURCES) != 0 {
                group_extra |= 1 << 1;
            }
            if g.name.is_some() {
                group_extra |= 1;
            }
        }
        // Bit 0: structural (`NOT_FIRST_CHILD` / `CHILDREN_NOT_FIRST`)
        let structural = if !self.structural.is_empty() { 1u64 } else { 0u64 };

        (live << 39)
            | (semantic << 28)
            | (has_child << 23)
            | (attrs << 20)
            | (peer << 10)
            | (group_bits << 3)
            | (group_extra << 1)
            | structural
    }

    /// Packed 64-bit `(layer_rank, cascade_sub_order)` sort key for zero-allocation sorting.
    #[inline]
    pub const fn cascade_sort_key(&self) -> u64 {
        (self.layer_rank() as u64) << 56 | self.cascade_sub_order()
    }
}
