//! Core DnD value types: typed handles, surface points/rectangles, sorting axes, and directional
//! drop-position zone configuration.

#[cfg(feature = "overlays")]
use crate::positioning::Rect;
use nativeview_abi::Key64;
use nativeview_engine::LayoutRect;

/// Zero-cost `#[repr(transparent)]` identifier for a draggable or sortable item.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct DndItemId(pub Key64);

impl DndItemId {
    /// Null sentinel item identifier.
    pub const NULL: Self = Self(Key64(0));

    /// Deterministically hashes `name` at compile time or runtime via `const fn xxh64`.
    #[inline]
    pub const fn of(name: &str) -> Self {
        Self(Key64::of(name))
    }

    /// Constructs an item identifier from a raw 64-bit key.
    #[inline]
    pub const fn from_raw(raw: u64) -> Self {
        Self(Key64(raw))
    }

    /// Returns the raw 64-bit hash key.
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0.0
    }

    /// Returns `true` when this identifier is the null sentinel.
    #[inline]
    pub const fn is_null(self) -> bool {
        self.0.0 == 0
    }
}

impl From<&str> for DndItemId {
    #[inline]
    fn from(s: &str) -> Self {
        Self::of(s)
    }
}

impl From<Key64> for DndItemId {
    #[inline]
    fn from(k: Key64) -> Self {
        Self(k)
    }
}

/// Zero-cost `#[repr(transparent)]` identifier for a droppable or sortable container.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct DndContainerId(pub Key64);

impl DndContainerId {
    /// Null sentinel container identifier.
    pub const NULL: Self = Self(Key64(0));

    /// Deterministically hashes `name` at compile time or runtime via `const fn xxh64`.
    #[inline]
    pub const fn of(name: &str) -> Self {
        Self(Key64::of(name))
    }

    /// Constructs a container identifier from a raw 64-bit key.
    #[inline]
    pub const fn from_raw(raw: u64) -> Self {
        Self(Key64(raw))
    }

    /// Returns the raw 64-bit hash key.
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0.0
    }

    /// Returns `true` when this identifier is the null sentinel.
    #[inline]
    pub const fn is_null(self) -> bool {
        self.0.0 == 0
    }
}

impl From<&str> for DndContainerId {
    #[inline]
    fn from(s: &str) -> Self {
        Self::of(s)
    }
}

impl From<Key64> for DndContainerId {
    #[inline]
    fn from(k: Key64) -> Self {
        Self(k)
    }
}

/// 2D logical surface point used across drag tracking and collision queries.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DndPoint {
    /// Horizontal coordinate in logical surface pixels.
    pub x: f32,
    /// Vertical coordinate in logical surface pixels.
    pub y: f32,
}

impl DndPoint {
    /// Origin point `(0.0, 0.0)`.
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    /// Constructs a point `(x, y)`.
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Returns `true` when both coordinates are finite.
    #[inline]
    pub const fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    /// Returns `self - other`.
    #[inline]
    pub const fn sub(self, other: Self) -> Self {
        Self {
            x: self.x - other.x,
            y: self.y - other.y,
        }
    }

    /// Returns `self + other`.
    #[inline]
    pub const fn add(self, other: Self) -> Self {
        Self {
            x: self.x + other.x,
            y: self.y + other.y,
        }
    }

    /// Squared Euclidean distance between `self` and `other`.
    #[inline]
    pub fn distance_sq(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        dx * dx + dy * dy
    }

    /// Euclidean distance between `self` and `other`.
    #[inline]
    pub fn distance(self, other: Self) -> f32 {
        self.distance_sq(other).sqrt()
    }
}

/// Axis-aligned bounding rectangle in logical surface coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DndRect {
    /// Left X coordinate.
    pub x: f32,
    /// Top Y coordinate.
    pub y: f32,
    /// Width in logical pixels.
    pub width: f32,
    /// Height in logical pixels.
    pub height: f32,
}

impl DndRect {
    /// Empty rectangle at the origin.
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    };

    /// Constructs a rectangle `(x, y, width, height)`.
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Right edge `x + width`.
    #[inline]
    pub const fn right(self) -> f32 {
        self.x + self.width
    }

    /// Bottom edge `y + height`.
    #[inline]
    pub const fn bottom(self) -> f32 {
        self.y + self.height
    }

    /// Geometric center point.
    #[inline]
    pub const fn center(self) -> DndPoint {
        DndPoint::new(self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    /// The point in it that is closest to `p`.
    #[inline]
    pub fn closest_to(self, p: DndPoint) -> DndPoint {
        DndPoint::new(p.x.max(self.x).min(self.right()), p.y.max(self.y).min(self.bottom()))
    }

    /// Rectangle area (`0.0` when degenerate).
    #[inline]
    pub fn area(self) -> f32 {
        if self.is_valid() {
            self.width * self.height
        } else {
            0.0
        }
    }

    /// Returns `true` when all coordinates are finite and both extents are strictly positive.
    #[inline]
    pub const fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
    }

    /// Returns `true` when `p` lies inside `[x, right] × [y, bottom]`.
    #[inline]
    pub fn contains(self, p: DndPoint) -> bool {
        self.is_valid()
            && p.is_finite()
            && p.x >= self.x
            && p.x <= self.right()
            && p.y >= self.y
            && p.y <= self.bottom()
    }

    /// Returns a rectangle shifted by `(dx, dy)`.
    #[inline]
    pub const fn translated(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            width: self.width,
            height: self.height,
        }
    }

    /// Returns the four corners `[top_left, top_right, bottom_left, bottom_right]`.
    #[inline]
    pub const fn corners(self) -> [DndPoint; 4] {
        [
            DndPoint::new(self.x, self.y),
            DndPoint::new(self.right(), self.y),
            DndPoint::new(self.x, self.bottom()),
            DndPoint::new(self.right(), self.bottom()),
        ]
    }

    /// What `self` and `other` have in common ([`Self::ZERO`] if disjoint or invalid).
    #[inline]
    #[must_use]
    pub fn intersection(self, other: Self) -> Self {
        if !self.is_valid() || !other.is_valid() {
            return Self::ZERO;
        }
        let (left, top) = (self.x.max(other.x), self.y.max(other.y));
        let (right, bottom) = (self.right().min(other.right()), self.bottom().min(other.bottom()));
        if right > left && bottom > top {
            Self::new(left, top, right - left, bottom - top)
        } else {
            Self::ZERO
        }
    }

    /// Overlapping area between `self` and `other` (`0.0` if disjoint or invalid).
    #[inline]
    pub fn intersection_area(self, other: Self) -> f32 {
        self.intersection(other).area()
    }
}

impl From<LayoutRect> for DndRect {
    #[inline]
    fn from(r: LayoutRect) -> Self {
        Self::new(r.x, r.y, r.width, r.height)
    }
}

impl From<DndRect> for LayoutRect {
    #[inline]
    fn from(r: DndRect) -> Self {
        LayoutRect {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

#[cfg(feature = "overlays")]
impl From<Rect> for DndRect {
    #[inline]
    fn from(r: Rect) -> Self {
        Self::new(r.x, r.y, r.width, r.height)
    }
}

#[cfg(feature = "overlays")]
impl From<DndRect> for Rect {
    #[inline]
    fn from(r: DndRect) -> Self {
        Rect::new(r.x, r.y, r.width, r.height)
    }
}

/// Sorting and layout axis of a droppable container.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DndAxis {
    /// Items stacked vertically (Kanban lanes, lists, table rows).
    #[default]
    Vertical = 0,
    /// Items arranged horizontally (column headers, horizontal strips, Kanban lane order).
    Horizontal = 1,
    /// Multi-column 2D widget grid (reading-order sorting with 2D keyboard movement).
    Grid = 2,
}

/// Directional insertion zone relative to a target item or container.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DropPosition {
    /// Insert before the target item (top edge in vertical, inline-start edge in horizontal/grid).
    #[default]
    Before = 0,
    /// Drop directly onto the target (into an empty container, collapsed folder/lane, or nested node).
    On = 1,
    /// Insert after the target item (bottom edge in vertical, inline-end edge in horizontal/grid).
    After = 2,
}

impl DropPosition {
    /// Canonical lowercase identifier (`"before"`, `"on"`, `"after"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Before => "before",
            Self::On => "on",
            Self::After => "after",
        }
    }
}

/// Configures how a target rectangle splits into [`DropPosition::{Before, On, After}`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropZoneConfig {
    /// Whether the center band resolves to [`DropPosition::On`] (e.g. folders, nested trees,
    /// or sidebar targets). When `false`, the target splits cleanly into `Before` / `After`.
    pub allow_on: bool,
    /// Fraction of the target extent reserved for the center [`DropPosition::On`] band (`0.0..=1.0`).
    pub on_ratio: f32,
}

impl DropZoneConfig {
    /// Pure sortable midpoint split (`Before` / `After`, no `On` band).
    pub const SORTABLE: Self = Self {
        allow_on: false,
        on_ratio: 0.0,
    };

    /// Three-zone split (`30% Before / 40% On / 30% After`) for folders, trees, and nesting.
    pub const NESTED: Self = Self {
        allow_on: true,
        on_ratio: 0.4,
    };

    /// Always resolves to [`DropPosition::On`] (e.g. an empty container or sidebar drop bucket).
    pub const CONTAINER_ONLY: Self = Self {
        allow_on: true,
        on_ratio: 1.0,
    };

    /// Clamps `on_ratio` to a finite `[0.0, 1.0]` band.
    #[inline]
    pub fn sanitized_on_ratio(self) -> f32 {
        if self.on_ratio.is_finite() {
            self.on_ratio.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

impl Default for DropZoneConfig {
    fn default() -> Self {
        Self::SORTABLE
    }
}
