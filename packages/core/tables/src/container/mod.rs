//! Strictly typed CSS `@container` size queries ([`ContainerQuery`]), live query container
//! dimensions ([`ContainerEnv`]), and the zero-copy [`ContainerRules`] [`nativeview_store::FlatResource`].
//!
//! Zero arbitrary strings and 0% CSS injection surface: [`ContainerQuery`] is a compact 12-byte
//! `#[repr(C)]` `Copy` struct supporting `min-width`, `max-width`, `min-height`, and `max-height`
//! with half-open `min <= v < max + 1` evaluation (CSS range syntax `(width < {max + 1}px)`).

mod name;
mod rules;
pub use name::{
    ContainerNameBuf, MAX_CONTAINER_NAME_BYTES, container_name_key, is_valid_container_name,
};
pub use rules::{
    ContainerRule, ContainerRules, ContainerRulesIter, ContainerRulesView, NamedContainerRule,
    NamedContainerRulesIter,
};

use crate::media::px_range_matches;
use crate::tables::{AnchorFallbackKind, ContainerType, ResolvedAnchorFallback, Side};

/// Bitflag in [`ContainerQuery::flags`] indicating [`ContainerQuery::min_width_px`] is active.
pub const CONTAINER_FLAG_HAS_MIN_WIDTH: u8 = 1 << 0;
/// Bitflag in [`ContainerQuery::flags`] indicating [`ContainerQuery::max_width_px`] is active.
pub const CONTAINER_FLAG_HAS_MAX_WIDTH: u8 = 1 << 1;
/// Bitflag in [`ContainerQuery::flags`] indicating [`ContainerQuery::min_height_px`] is active.
pub const CONTAINER_FLAG_HAS_MIN_HEIGHT: u8 = 1 << 2;
/// Bitflag in [`ContainerQuery::flags`] indicating [`ContainerQuery::max_height_px`] is active.
pub const CONTAINER_FLAG_HAS_MAX_HEIGHT: u8 = 1 << 3;
/// Bitflag in [`ContainerQuery::flags`] indicating this rule targets a named container
/// (`@container <name> (...)`).
pub const CONTAINER_FLAG_HAS_NAME: u8 = 1 << 4;
/// Bitflag in [`ContainerQuery::flags`] indicating [`ContainerQuery::anchored_fallback`] is active
/// (`@container anchored(fallback: ...)`).
pub const CONTAINER_FLAG_HAS_ANCHORED_FALLBACK: u8 = 1 << 5;

const SIZE_CONTAINER_FLAGS: u8 = CONTAINER_FLAG_HAS_MIN_WIDTH
    | CONTAINER_FLAG_HAS_MAX_WIDTH
    | CONTAINER_FLAG_HAS_MIN_HEIGHT
    | CONTAINER_FLAG_HAS_MAX_HEIGHT;

const VALID_CONTAINER_FLAGS: u8 =
    SIZE_CONTAINER_FLAGS | CONTAINER_FLAG_HAS_NAME | CONTAINER_FLAG_HAS_ANCHORED_FALLBACK;

/// Predicate for `@container anchored(fallback: ...)` matching an ancestor anchored element's
/// [`ResolvedAnchorFallback`] (collision-flip tactic or resolved side).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AnchoredFallbackQuery {
    /// No fallback predicate active (`CONTAINER_FLAG_HAS_ANCHORED_FALLBACK` unset).
    #[default]
    Unset = 0,
    /// Matches when preferred placement won (`@container anchored(fallback: none)`).
    None = 1,
    /// Matches when any collision fallback won (`@container anchored(fallback)`).
    Any = 2,
    /// Matches vertical/block flip (`@container anchored(fallback: flip-block)`).
    FlipBlock = 3,
    /// Matches horizontal/inline flip (`@container anchored(fallback: flip-inline)`).
    FlipInline = 4,
    /// Matches dual-axis flip (`@container anchored(fallback: flip-block flip-inline)`).
    FlipBoth = 5,
    /// Matches when the resolved placement side is [`Side::Top`].
    SideTop = 6,
    /// Matches when the resolved placement side is [`Side::Bottom`].
    SideBottom = 7,
    /// Matches when the resolved placement side is [`Side::Left`].
    SideLeft = 8,
    /// Matches when the resolved placement side is [`Side::Right`].
    SideRight = 9,
}

impl AnchoredFallbackQuery {
    /// Decodes a raw `u8` wire discriminant into [`AnchoredFallbackQuery`].
    #[inline]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Unset),
            1 => Some(Self::None),
            2 => Some(Self::Any),
            3 => Some(Self::FlipBlock),
            4 => Some(Self::FlipInline),
            5 => Some(Self::FlipBoth),
            6 => Some(Self::SideTop),
            7 => Some(Self::SideBottom),
            8 => Some(Self::SideLeft),
            9 => Some(Self::SideRight),
            _ => Option::None,
        }
    }

    /// Converts an [`AnchorFallbackKind`] into its exact [`AnchoredFallbackQuery`].
    #[inline]
    pub const fn from_kind(kind: AnchorFallbackKind) -> Self {
        match kind {
            AnchorFallbackKind::None => Self::None,
            AnchorFallbackKind::FlipBlock => Self::FlipBlock,
            AnchorFallbackKind::FlipInline => Self::FlipInline,
            AnchorFallbackKind::FlipBoth => Self::FlipBoth,
        }
    }

    /// Converts a resolved [`Side`] into its [`AnchoredFallbackQuery`] predicate.
    #[inline]
    pub const fn from_side(side: Side) -> Self {
        match side {
            Side::Top => Self::SideTop,
            Side::Bottom => Self::SideBottom,
            Side::Left => Self::SideLeft,
            Side::Right => Self::SideRight,
        }
    }

    /// Returns `true` when `resolved` satisfies this predicate.
    #[inline]
    pub const fn matches(self, resolved: ResolvedAnchorFallback) -> bool {
        match self {
            Self::Unset => false,
            Self::None => matches!(resolved.kind, AnchorFallbackKind::None),
            Self::Any => !matches!(resolved.kind, AnchorFallbackKind::None),
            Self::FlipBlock => matches!(resolved.kind, AnchorFallbackKind::FlipBlock),
            Self::FlipInline => matches!(resolved.kind, AnchorFallbackKind::FlipInline),
            Self::FlipBoth => matches!(resolved.kind, AnchorFallbackKind::FlipBoth),
            Self::SideTop => matches!(resolved.side, Side::Top),
            Self::SideBottom => matches!(resolved.side, Side::Bottom),
            Self::SideLeft => matches!(resolved.side, Side::Left),
            Self::SideRight => matches!(resolved.side, Side::Right),
        }
    }

    /// Native CSS `@container anchored(...)` clause when directly representable in CSS Anchor
    /// Positioning Level 2 (`None` for `Side*` predicates, which lower to `[data-nv-anchor-side]`).
    #[inline]
    pub const fn css_anchored_clause(self) -> Option<&'static str> {
        match self {
            Self::None => Some("anchored(fallback: none)"),
            Self::Any => Some("anchored(fallback)"),
            Self::FlipBlock => Some("anchored(fallback: flip-block)"),
            Self::FlipInline => Some("anchored(fallback: flip-inline)"),
            Self::FlipBoth => Some("anchored(fallback: flip-block flip-inline)"),
            Self::Unset | Self::SideTop | Self::SideBottom | Self::SideLeft | Self::SideRight => {
                Option::None
            }
        }
    }

    /// Fallback DOM ancestor attribute selector (`[data-nv-anchor-fallback=...]` or
    /// `[data-nv-anchor-side=...]`) used by the JS fallback path and for `Side*` queries.
    #[inline]
    pub const fn fallback_attr_selector(self) -> Option<&'static str> {
        match self {
            Self::Unset => Option::None,
            Self::None => Some("[data-nv-anchor-fallback=\"none\"]"),
            Self::Any => Some("[data-nv-anchor-fallback]:not([data-nv-anchor-fallback=\"none\"])"),
            Self::FlipBlock => Some("[data-nv-anchor-fallback=\"flip-block\"]"),
            Self::FlipInline => Some("[data-nv-anchor-fallback=\"flip-inline\"]"),
            Self::FlipBoth => Some("[data-nv-anchor-fallback=\"flip-both\"]"),
            Self::SideTop => Some("[data-nv-anchor-side=\"top\"]"),
            Self::SideBottom => Some("[data-nv-anchor-side=\"bottom\"]"),
            Self::SideLeft => Some("[data-nv-anchor-side=\"left\"]"),
            Self::SideRight => Some("[data-nv-anchor-side=\"right\"]"),
        }
    }
}

/// The query containers a node's `@container` rules resolve against (CSS Conditional 5 §5.4:
/// each query uses the nearest ancestor that is a valid container for *all* its features).
///
/// Width-only queries use the nearest container of any type (`inline_pt`); any query touching
/// height uses the nearest `size` container (`size_pt`, its width and height), skipping closer
/// `inline-size` containers; `@container anchored(fallback: ...)` queries use the nearest
/// anchored element's [`ResolvedAnchorFallback`] (`anchored_fallback`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ContainerEnv {
    /// Content-box inline size of the nearest query container.
    pub inline_pt: Option<f32>,
    /// Content-box `(width, height)` of the nearest `container-type: size` container.
    pub size_pt: Option<(f32, f32)>,
    /// Resolved collision fallback of the nearest ancestor anchored element, if any.
    pub anchored_fallback: Option<ResolvedAnchorFallback>,
}

impl ContainerEnv {
    /// Empty container environment (no enclosing query container or anchored ancestor).
    pub const NONE: Self = Self {
        inline_pt: None,
        size_pt: None,
        anchored_fallback: None,
    };

    /// Only an `inline-size` container encloses the node.
    #[inline(always)]
    pub const fn inline_size(width_pt: f32) -> Self {
        Self {
            inline_pt: Some(width_pt),
            size_pt: None,
            anchored_fallback: None,
        }
    }

    /// The nearest container is a `size` container.
    #[inline(always)]
    pub const fn size(width_pt: f32, height_pt: f32) -> Self {
        Self {
            inline_pt: Some(width_pt),
            size_pt: Some((width_pt, height_pt)),
            anchored_fallback: None,
        }
    }

    /// Only an anchored element with `fallback` encloses the node.
    #[inline(always)]
    pub const fn anchored(fallback: ResolvedAnchorFallback) -> Self {
        Self {
            inline_pt: None,
            size_pt: None,
            anchored_fallback: Some(fallback),
        }
    }

    /// Returns `self` with its nearest ancestor [`ResolvedAnchorFallback`] replaced by `fallback`.
    #[inline(always)]
    pub const fn with_anchored_fallback(mut self, fallback: ResolvedAnchorFallback) -> Self {
        self.anchored_fallback = Some(fallback);
        self
    }

    /// The env descendants of a `ct` container with content box `(width_pt, height_pt)` see,
    /// when the container itself sits in `self`.
    #[inline]
    pub const fn nested(self, ct: ContainerType, width_pt: f32, height_pt: f32) -> Self {
        match ct {
            ContainerType::Normal => self,
            ContainerType::InlineSize => Self {
                inline_pt: Some(width_pt),
                size_pt: self.size_pt,
                anchored_fallback: self.anchored_fallback,
            },
            ContainerType::Size => Self {
                inline_pt: Some(width_pt),
                size_pt: Some((width_pt, height_pt)),
                anchored_fallback: self.anchored_fallback,
            },
        }
    }

    /// Returns `true` when no enclosing size container or anchored ancestor exists.
    #[inline(always)]
    pub const fn is_none(&self) -> bool {
        self.inline_pt.is_none() && self.size_pt.is_none() && self.anchored_fallback.is_none()
    }
}

/// Compact 12-byte `#[repr(C)]` `Copy` CSS `@container` size & anchored-fallback query predicate.
///
/// Width and height bounds use inclusive integer CSS-pixel endpoints (`min..=max`) mapped to
/// half-open `< (max + 1.0)` native evaluation and CSS range syntax `({feature} < {max + 1}px)`
/// so adjacent breakpoints (`max_width(479)` / `min_width(480)`) never overlap or gap.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ContainerQuery {
    /// Inclusive lower width bound in CSS pixels (active when [`CONTAINER_FLAG_HAS_MIN_WIDTH`] is set).
    pub min_width_px: u16,
    /// Inclusive upper width bound in CSS pixels (active when [`CONTAINER_FLAG_HAS_MAX_WIDTH`] is set).
    pub max_width_px: u16,
    /// Inclusive lower height bound in CSS pixels (active when [`CONTAINER_FLAG_HAS_MIN_HEIGHT`] is set).
    pub min_height_px: u16,
    /// Inclusive upper height bound in CSS pixels (active when [`CONTAINER_FLAG_HAS_MAX_HEIGHT`] is set).
    pub max_height_px: u16,
    /// Bitmask of `CONTAINER_FLAG_*` bits selecting active bounds, container-name targeting, and
    /// anchored-fallback queries.
    pub flags: u8,
    /// Encoded [`AnchoredFallbackQuery`] discriminant (active when
    /// [`CONTAINER_FLAG_HAS_ANCHORED_FALLBACK`] is set; must be `0` otherwise).
    pub anchored_fallback: u8,
    /// Explicit zero-initialized ABI padding bytes.
    pub _pad: [u8; 2],
}

const _: () = {
    assert!(std::mem::size_of::<ContainerQuery>() == 12);
    assert!(std::mem::align_of::<ContainerQuery>() == 2);
};

impl ContainerQuery {
    /// Empty query with no active bounds (`is_valid() == false`).
    pub const EMPTY: Self = Self {
        min_width_px: 0,
        max_width_px: 0,
        min_height_px: 0,
        max_height_px: 0,
        flags: 0,
        anchored_fallback: 0,
        _pad: [0; 2],
    };

    /// Creates an `@container anchored(fallback: ...)` predicate for `query`.
    #[inline]
    pub const fn anchored_fallback(query: AnchoredFallbackQuery) -> Self {
        Self {
            flags: CONTAINER_FLAG_HAS_ANCHORED_FALLBACK,
            anchored_fallback: query as u8,
            ..Self::EMPTY
        }
    }

    /// Creates an `@container anchored(fallback: ...)` predicate matching `kind`.
    #[inline]
    pub const fn anchored_fallback_kind(kind: AnchorFallbackKind) -> Self {
        Self::anchored_fallback(AnchoredFallbackQuery::from_kind(kind))
    }

    /// Creates an anchored-fallback query matching resolved placement [`Side`].
    #[inline]
    pub const fn anchored_side(side: Side) -> Self {
        Self::anchored_fallback(AnchoredFallbackQuery::from_side(side))
    }

    /// Creates a `(min-width: px)` container query.
    #[inline]
    pub const fn min_width(px: u16) -> Self {
        Self {
            min_width_px: px,
            flags: CONTAINER_FLAG_HAS_MIN_WIDTH,
            ..Self::EMPTY
        }
    }

    /// Creates a `(max-width: px)` container query.
    #[inline]
    pub const fn max_width(px: u16) -> Self {
        Self {
            max_width_px: px,
            flags: CONTAINER_FLAG_HAS_MAX_WIDTH,
            ..Self::EMPTY
        }
    }

    /// Creates a `(min_px <= width <= max_px)` container query.
    #[inline]
    pub const fn width_range(min_px: u16, max_px: u16) -> Self {
        Self {
            min_width_px: min_px,
            max_width_px: max_px,
            flags: CONTAINER_FLAG_HAS_MIN_WIDTH | CONTAINER_FLAG_HAS_MAX_WIDTH,
            ..Self::EMPTY
        }
    }

    /// Creates a `(min-height: px)` container query.
    #[inline]
    pub const fn min_height(px: u16) -> Self {
        Self {
            min_height_px: px,
            flags: CONTAINER_FLAG_HAS_MIN_HEIGHT,
            ..Self::EMPTY
        }
    }

    /// Creates a `(max-height: px)` container query.
    #[inline]
    pub const fn max_height(px: u16) -> Self {
        Self {
            max_height_px: px,
            flags: CONTAINER_FLAG_HAS_MAX_HEIGHT,
            ..Self::EMPTY
        }
    }

    /// Creates a `(min_px <= height <= max_px)` container query.
    #[inline]
    pub const fn height_range(min_px: u16, max_px: u16) -> Self {
        Self {
            min_height_px: min_px,
            max_height_px: max_px,
            flags: CONTAINER_FLAG_HAS_MIN_HEIGHT | CONTAINER_FLAG_HAS_MAX_HEIGHT,
            ..Self::EMPTY
        }
    }

    /// Adds or replaces the `min-width` bound on `self`.
    #[inline]
    pub const fn and_min_width(mut self, px: u16) -> Self {
        self.min_width_px = px;
        self.flags |= CONTAINER_FLAG_HAS_MIN_WIDTH;
        self
    }

    /// Adds or replaces the `max-width` bound on `self`.
    #[inline]
    pub const fn and_max_width(mut self, px: u16) -> Self {
        self.max_width_px = px;
        self.flags |= CONTAINER_FLAG_HAS_MAX_WIDTH;
        self
    }

    /// Adds or replaces the `min-height` bound on `self`.
    #[inline]
    pub const fn and_min_height(mut self, px: u16) -> Self {
        self.min_height_px = px;
        self.flags |= CONTAINER_FLAG_HAS_MIN_HEIGHT;
        self
    }

    /// Adds or replaces the `max-height` bound on `self`.
    #[inline]
    pub const fn and_max_height(mut self, px: u16) -> Self {
        self.max_height_px = px;
        self.flags |= CONTAINER_FLAG_HAS_MAX_HEIGHT;
        self
    }

    /// Adds or replaces the `@container anchored(fallback: ...)` predicate on `self`.
    #[inline]
    pub const fn and_anchored_fallback(mut self, query: AnchoredFallbackQuery) -> Self {
        self.anchored_fallback = query as u8;
        self.flags |= CONTAINER_FLAG_HAS_ANCHORED_FALLBACK;
        self
    }

    /// Returns the active [`AnchoredFallbackQuery`], if set and valid.
    #[inline]
    pub const fn anchored_fallback_opt(&self) -> Option<AnchoredFallbackQuery> {
        if (self.flags & CONTAINER_FLAG_HAS_ANCHORED_FALLBACK) != 0 {
            match AnchoredFallbackQuery::from_u8(self.anchored_fallback) {
                Some(AnchoredFallbackQuery::Unset) | None => None,
                some => some,
            }
        } else {
            None
        }
    }

    /// Returns `true` if [`CONTAINER_FLAG_HAS_ANCHORED_FALLBACK`] is set on this query.
    #[inline]
    pub const fn has_anchored_fallback(&self) -> bool {
        (self.flags & CONTAINER_FLAG_HAS_ANCHORED_FALLBACK) != 0
    }

    /// Returns `true` if any width or height size bound is active.
    #[inline]
    pub const fn queries_size(&self) -> bool {
        (self.flags & SIZE_CONTAINER_FLAGS) != 0
    }

    /// Returns the active `min-width` bound in CSS pixels, if set.
    #[inline]
    pub const fn min_width_opt(&self) -> Option<u16> {
        if (self.flags & CONTAINER_FLAG_HAS_MIN_WIDTH) != 0 {
            Some(self.min_width_px)
        } else {
            None
        }
    }

    /// Returns the active `max-width` bound in CSS pixels, if set.
    #[inline]
    pub const fn max_width_opt(&self) -> Option<u16> {
        if (self.flags & CONTAINER_FLAG_HAS_MAX_WIDTH) != 0 {
            Some(self.max_width_px)
        } else {
            None
        }
    }

    /// Returns the active `min-height` bound in CSS pixels, if set.
    #[inline]
    pub const fn min_height_opt(&self) -> Option<u16> {
        if (self.flags & CONTAINER_FLAG_HAS_MIN_HEIGHT) != 0 {
            Some(self.min_height_px)
        } else {
            None
        }
    }

    /// Returns the active `max-height` bound in CSS pixels, if set.
    #[inline]
    pub const fn max_height_opt(&self) -> Option<u16> {
        if (self.flags & CONTAINER_FLAG_HAS_MAX_HEIGHT) != 0 {
            Some(self.max_height_px)
        } else {
            None
        }
    }

    /// Returns `true` if this query inspects container height (`min-height` or `max-height`).
    #[inline]
    pub const fn queries_height(&self) -> bool {
        (self.flags & (CONTAINER_FLAG_HAS_MIN_HEIGHT | CONTAINER_FLAG_HAS_MAX_HEIGHT)) != 0
    }

    /// Returns `true` if [`CONTAINER_FLAG_HAS_NAME`] is set on this query.
    #[inline]
    pub const fn has_name(&self) -> bool {
        (self.flags & CONTAINER_FLAG_HAS_NAME) != 0
    }

    /// Returns `true` if no width, height, or anchored-fallback predicate is active.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        (self.flags & (SIZE_CONTAINER_FLAGS | CONTAINER_FLAG_HAS_ANCHORED_FALLBACK)) == 0
    }

    /// Returns `false` for empty queries, unknown flag bits, invalid anchored-fallback codes,
    /// non-zero padding, or impossible ranges (`min_width_px > max_width_px` or
    /// `min_height_px > max_height_px`).
    #[inline]
    pub const fn is_valid(&self) -> bool {
        if self._pad[0] != 0 || self._pad[1] != 0 {
            return false;
        }
        if (self.flags & !VALID_CONTAINER_FLAGS) != 0 || self.is_empty() {
            return false;
        }
        if self.has_anchored_fallback() {
            if self.anchored_fallback_opt().is_none() {
                return false;
            }
        } else if self.anchored_fallback != 0 {
            return false;
        }
        if let (Some(min), Some(max)) = (self.min_width_opt(), self.max_width_opt())
            && min > max
        {
            return false;
        }
        if let (Some(min), Some(max)) = (self.min_height_opt(), self.max_height_opt())
            && min > max
        {
            return false;
        }
        true
    }

    /// Evaluates this query directly against a container's content-box `(width_pt, height_pt)`
    /// (`height_pt` is `Some` iff the container has `ContainerType::Size`). Queries with an
    /// active anchored-fallback predicate return `false` here; use [`Self::matches`] or
    /// [`Self::matches_container_with_fallback`] when evaluating anchored fallback state.
    #[inline]
    pub fn matches_container(&self, width_pt: f32, height_pt: Option<f32>) -> bool {
        self.matches_container_with_fallback(width_pt, height_pt, None)
    }

    /// Evaluates this query against a named container's `(width_pt, height_pt)` and optional
    /// [`ResolvedAnchorFallback`].
    #[inline]
    pub fn matches_container_with_fallback(
        &self,
        width_pt: f32,
        height_pt: Option<f32>,
        fallback: Option<ResolvedAnchorFallback>,
    ) -> bool {
        if !self.is_valid() {
            return false;
        }
        if let Some(fbq) = self.anchored_fallback_opt() {
            let Some(fb) = fallback else {
                return false;
            };
            if !fbq.matches(fb) {
                return false;
            }
            if !self.queries_size() {
                return true;
            }
        }
        if self.queries_height() {
            let Some(h) = height_pt else {
                return false;
            };
            return px_range_matches(width_pt, self.min_width_opt(), self.max_width_opt())
                && px_range_matches(h, self.min_height_opt(), self.max_height_opt());
        }
        px_range_matches(width_pt, self.min_width_opt(), self.max_width_opt())
    }

    /// Evaluates this query natively against `env` with the half-open `min <= v < max + 1`
    /// integer-px ranges shared with `@media` ([`px_range_matches`]); queries touching height
    /// resolve against the nearest `size` container, and anchored-fallback queries resolve against
    /// the nearest ancestor anchored element's [`ResolvedAnchorFallback`].
    #[inline]
    pub fn matches(&self, env: &ContainerEnv) -> bool {
        if !self.is_valid() {
            return false;
        }
        if let Some(fbq) = self.anchored_fallback_opt() {
            let Some(fb) = env.anchored_fallback else {
                return false;
            };
            if !fbq.matches(fb) {
                return false;
            }
            if !self.queries_size() {
                return true;
            }
        }
        if self.queries_height() {
            let Some((w, h)) = env.size_pt else {
                return false;
            };
            return px_range_matches(w, self.min_width_opt(), self.max_width_opt())
                && px_range_matches(h, self.min_height_opt(), self.max_height_opt());
        }
        env.inline_pt
            .is_some_and(|w| px_range_matches(w, self.min_width_opt(), self.max_width_opt()))
    }
}

#[cfg(test)]
mod tests;
