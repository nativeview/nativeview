//! Core geometric and color value types shared across NV crates (`ColorRgba`, `Dimension`,
//! `EdgeInsets`, `FlexDirection`, `FlexJustify`, `FlexAlign`).

use crate::table::ValueSetDesc;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// CSS dimension value used in layout specs and cross-crate style bridges.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum Dimension {
    /// Automatic intrinsic or constraint-derived size (`auto`).
    #[default]
    Auto,
    /// Absolute logical pixel/point length (`px`).
    Points(f32),
    /// Percentage of the parent container's corresponding axis (`%`).
    Percent(f32),
    /// Percentage of the query container's width (`1cqw` = 1%).
    Cqw(f32),
    /// Percentage of the query container's height (`1cqh` = 1%).
    Cqh(f32),
    /// Percentage of the query container's inline size (`1cqi` = 1%).
    Cqi(f32),
    /// Percentage of the query container's block size (`1cqb` = 1%).
    Cqb(f32),
}

/// Main-axis direction of a Flexbox container (CSS `flex-direction`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum FlexDirection {
    /// Top-to-bottom column layout (`column`).
    #[default]
    Column = 0,
    /// Inline-start-to-end row layout (`row`).
    Row = 1,
    /// Bottom-to-top reversed column layout (`column-reverse`).
    ColumnReverse = 2,
    /// Inline-end-to-start reversed row layout (`row-reverse`).
    RowReverse = 3,
}

impl FlexDirection {
    /// Total number of [`FlexDirection`] variants.
    pub const COUNT: usize = 4;
    /// Minimum bit width required to pack a [`FlexDirection`] discriminant.
    pub const BITS: u8 = 2;
    /// Slice of all [`FlexDirection`] variants in discriminant order.
    pub const ALL: &'static [Self] = &[
        Self::Column,
        Self::Row,
        Self::ColumnReverse,
        Self::RowReverse,
    ];
    /// Named variants mirrored to hosts as `NV_FLEX_DIRECTION_<VARIANT>`.
    pub const VALUE_SET: ValueSetDesc = ValueSetDesc {
        name: "FlexDirection",
        flags: false,
        values: &[
            ("Column", 0),
            ("Row", 1),
            ("ColumnReverse", 2),
            ("RowReverse", 3),
        ],
    };

    /// Encodes this variant into its `u32` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self as u32
    }

    /// Decodes a `u32` word back into a [`FlexDirection`], returning `None` if out of range.
    #[inline(always)]
    pub const fn try_from_word(bits: u32) -> Option<Self> {
        let idx = bits as usize;
        if idx < Self::ALL.len() {
            Some(Self::ALL[idx])
        } else {
            None
        }
    }

    /// Encodes an optional [`FlexDirection`] into a 1-based `u32` word (`0` = `None`).
    #[inline(always)]
    pub const fn opt_to_word(v: Option<Self>) -> u32 {
        match v {
            None => 0,
            Some(x) => (x as u32) + 1,
        }
    }
}

/// Main-axis item distribution in Flexbox containers (CSS `justify-content`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum FlexJustify {
    /// Pack items toward the main-axis start edge.
    #[default]
    FlexStart = 0,
    /// Center items along the main axis.
    Center = 1,
    /// Pack items toward the main-axis end edge.
    FlexEnd = 2,
    /// Distribute items evenly with first at start and last at end.
    SpaceBetween = 3,
    /// Distribute items with equal half-size outer spacing.
    SpaceAround = 4,
    /// Distribute items with equal spacing everywhere.
    SpaceEvenly = 5,
}

impl FlexJustify {
    /// Total number of [`FlexJustify`] variants.
    pub const COUNT: usize = 6;
    /// Minimum bit width required to pack a [`FlexJustify`] discriminant.
    pub const BITS: u8 = 3;
    /// Slice of all [`FlexJustify`] variants in discriminant order.
    pub const ALL: &'static [Self] = &[
        Self::FlexStart,
        Self::Center,
        Self::FlexEnd,
        Self::SpaceBetween,
        Self::SpaceAround,
        Self::SpaceEvenly,
    ];
    /// Named variants mirrored to hosts as `NV_JUSTIFY_CONTENT_<VARIANT>`.
    pub const VALUE_SET: ValueSetDesc = ValueSetDesc {
        name: "JustifyContent",
        flags: false,
        values: &[
            ("FlexStart", 0),
            ("Center", 1),
            ("FlexEnd", 2),
            ("SpaceBetween", 3),
            ("SpaceAround", 4),
            ("SpaceEvenly", 5),
        ],
    };

    /// Encodes this variant into its `u32` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self as u32
    }

    /// Decodes a `u32` word back into a [`FlexJustify`], returning `None` if out of range.
    #[inline(always)]
    pub const fn try_from_word(bits: u32) -> Option<Self> {
        let idx = bits as usize;
        if idx < Self::ALL.len() {
            Some(Self::ALL[idx])
        } else {
            None
        }
    }

    /// Encodes an optional [`FlexJustify`] into a 1-based `u32` word (`0` = `None`).
    #[inline(always)]
    pub const fn opt_to_word(v: Option<Self>) -> u32 {
        match v {
            None => 0,
            Some(x) => (x as u32) + 1,
        }
    }
}

/// Cross-axis item alignment in Flexbox containers (CSS `align-items`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum FlexAlign {
    /// Stretch items to fill the cross axis.
    #[default]
    Stretch = 0,
    /// Align items to the cross-axis start edge.
    FlexStart = 1,
    /// Center items along the cross axis.
    Center = 2,
    /// Align items to the cross-axis end edge.
    FlexEnd = 3,
    /// Align items along their text baseline.
    Baseline = 4,
}

impl FlexAlign {
    /// Total number of [`FlexAlign`] variants.
    pub const COUNT: usize = 5;
    /// Minimum bit width required to pack a [`FlexAlign`] discriminant.
    pub const BITS: u8 = 3;
    /// Slice of all [`FlexAlign`] variants in discriminant order.
    pub const ALL: &'static [Self] = &[
        Self::Stretch,
        Self::FlexStart,
        Self::Center,
        Self::FlexEnd,
        Self::Baseline,
    ];
    /// Named variants mirrored to hosts as `NV_ALIGN_ITEMS_<VARIANT>`.
    pub const VALUE_SET: ValueSetDesc = ValueSetDesc {
        name: "AlignItems",
        flags: false,
        values: &[
            ("Stretch", 0),
            ("FlexStart", 1),
            ("Center", 2),
            ("FlexEnd", 3),
            ("Baseline", 4),
        ],
    };

    /// Encodes this variant into its `u32` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self as u32
    }

    /// Decodes a `u32` word back into a [`FlexAlign`], returning `None` if out of range.
    #[inline(always)]
    pub const fn try_from_word(bits: u32) -> Option<Self> {
        let idx = bits as usize;
        if idx < Self::ALL.len() {
            Some(Self::ALL[idx])
        } else {
            None
        }
    }

    /// Encodes an optional [`FlexAlign`] into a 1-based `u32` word (`0` = `None`).
    #[inline(always)]
    pub const fn opt_to_word(v: Option<Self>) -> u32 {
        match v {
            None => 0,
            Some(x) => (x as u32) + 1,
        }
    }
}

/// Four-sided scalar edge insets in logical pixels (`top`, `right`, `bottom`, `left`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct EdgeInsets {
    /// Top edge inset.
    pub top: f32,
    /// Right edge inset.
    pub right: f32,
    /// Bottom edge inset.
    pub bottom: f32,
    /// Left edge inset.
    pub left: f32,
}

impl EdgeInsets {
    /// Constructs uniform insets with `v` on all four edges.
    pub const fn all(v: f32) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }

    /// Constructs symmetric insets (`top = bottom = vertical`, `left = right = horizontal`).
    pub const fn symmetric(vertical: f32, horizontal: f32) -> Self {
        Self {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        }
    }
}

/// Straight (non-premultiplied) 8-bit sRGBA color (`r`, `g`, `b`, `a`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct ColorRgba {
    /// Red channel (`0..=255`).
    pub r: u8,
    /// Green channel (`0..=255`).
    pub g: u8,
    /// Blue channel (`0..=255`).
    pub b: u8,
    /// Alpha opacity channel (`0` = transparent, `255` = opaque).
    pub a: u8,
}

impl ColorRgba {
    /// Fully transparent black (`rgba(0, 0, 0, 0)`).
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);
    /// Opaque white (`rgb(255, 255, 255)`).
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    /// Opaque black (`rgb(0, 0, 0)`).
    pub const BLACK: Self = Self::rgb(0, 0, 0);

    /// Constructs an opaque sRGB color (`a = 255`).
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Constructs an sRGBA color with explicit alpha.
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Returns a copy of this color with its alpha channel replaced by `a`.
    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// Packs `[r, g, b, a]` into a little-endian `u32`.
    pub const fn to_u32(self) -> u32 {
        u32::from_le_bytes([self.r, self.g, self.b, self.a])
    }

    /// Unpacks a little-endian `u32` created by [`Self::to_u32`] back into a [`ColorRgba`].
    pub const fn from_u32(v: u32) -> Self {
        let [r, g, b, a] = v.to_le_bytes();
        Self { r, g, b, a }
    }
}
