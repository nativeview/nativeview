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
use crate::tables::ContainerType;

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

const SIZE_CONTAINER_FLAGS: u8 = CONTAINER_FLAG_HAS_MIN_WIDTH
    | CONTAINER_FLAG_HAS_MAX_WIDTH
    | CONTAINER_FLAG_HAS_MIN_HEIGHT
    | CONTAINER_FLAG_HAS_MAX_HEIGHT;

const VALID_CONTAINER_FLAGS: u8 = SIZE_CONTAINER_FLAGS | CONTAINER_FLAG_HAS_NAME;

/// The query containers a node's `@container` rules resolve against (CSS Conditional 5 §5.4:
/// each query uses the nearest ancestor that is a valid container for *all* its features).
///
/// Width-only queries use the nearest container of any type (`inline_pt`); any query touching
/// height uses the nearest `size` container (`size_pt`, its width and height), skipping closer
/// `inline-size` containers. `ContainerEnv::NONE` means no ancestor establishes a container.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ContainerEnv {
    /// Content-box inline size of the nearest query container.
    pub inline_pt: Option<f32>,
    /// Content-box `(width, height)` of the nearest `container-type: size` container.
    pub size_pt: Option<(f32, f32)>,
}

impl ContainerEnv {
    /// Empty container environment (no enclosing query container).
    pub const NONE: Self = Self {
        inline_pt: None,
        size_pt: None,
    };

    /// Only an `inline-size` container encloses the node.
    #[inline(always)]
    pub const fn inline_size(width_pt: f32) -> Self {
        Self {
            inline_pt: Some(width_pt),
            size_pt: None,
        }
    }

    /// The nearest container is a `size` container.
    #[inline(always)]
    pub const fn size(width_pt: f32, height_pt: f32) -> Self {
        Self {
            inline_pt: Some(width_pt),
            size_pt: Some((width_pt, height_pt)),
        }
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
            },
            ContainerType::Size => Self::size(width_pt, height_pt),
        }
    }

    /// Returns `true` when no enclosing `inline-size` or `size` container exists.
    #[inline(always)]
    pub const fn is_none(&self) -> bool {
        self.inline_pt.is_none() && self.size_pt.is_none()
    }
}

/// Compact 12-byte `#[repr(C)]` `Copy` CSS `@container` size query predicate.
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
    /// Bitmask of `CONTAINER_FLAG_*` bits selecting active bounds and container-name targeting.
    pub flags: u8,
    /// Explicit zero-initialized ABI padding bytes.
    pub _pad: [u8; 3],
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
        _pad: [0; 3],
    };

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

    /// Returns `true` if no width or height bounds are active.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        (self.flags & SIZE_CONTAINER_FLAGS) == 0
    }

    /// Returns `false` for empty queries, unknown flag bits, non-zero padding, or impossible
    /// ranges (`min_width_px > max_width_px` or `min_height_px > max_height_px`).
    #[inline]
    pub const fn is_valid(&self) -> bool {
        if self._pad[0] != 0 || self._pad[1] != 0 || self._pad[2] != 0 {
            return false;
        }
        if (self.flags & !VALID_CONTAINER_FLAGS) != 0 || self.is_empty() {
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

    /// Evaluates this size query directly against a container's content-box `(width_pt, height_pt)`
    /// (`height_pt` is `Some` iff the container has `ContainerType::Size`).
    #[inline]
    pub fn matches_container(&self, width_pt: f32, height_pt: Option<f32>) -> bool {
        if !self.is_valid() {
            return false;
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

    /// Evaluates this size query natively against `env` with the half-open `min <= v < max + 1`
    /// integer-px ranges shared with `@media` ([`px_range_matches`]); queries touching height
    /// resolve against the nearest `size` container.
    #[inline]
    pub fn matches(&self, env: &ContainerEnv) -> bool {
        if !self.is_valid() {
            return false;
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
