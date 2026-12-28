//! Slim presentation-only `#[derive(NvTable)]` schema for [`MediaPicker`]
//! (`"nv.media_picker"`, 0 commands, 0 table events).
//!
//! All picker lifecycle, modal selection, system camera capture, continuous deselection, and
//! push events live on the Direct-FFI control plane (`src/spec.rs`, `0x0022`). This table
//! carries only the presentation binding (`picker_id`, `border_radius_dp`, `interactive`).

use core::fmt;

use nativeview_store::{word_newtype, NvTable};

word_newtype! {
    /// Typed embedded inline media picker session identifier (`0` = unbound/fallback).
    pub struct MediaPickerId(pub u32);
}

impl MediaPickerId {
    /// Unbound / fallback media picker session (`0`).
    pub const NONE: Self = Self(0);

    /// Returns `true` when no embedded picker session is bound (`0`).
    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    /// Returns the raw `u32` picker identifier.
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the raw `u32` picker identifier.
    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Encodes the picker identifier into its `NvTable` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.0
    }
}

impl fmt::Display for MediaPickerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Slim presentation table for an embedded inline photo picker (`"nv.media_picker"`, 0 commands,
/// 0 table events).
#[derive(NvTable)]
#[nv_table(
    name = "nv.media_picker",
    storage = "sparse",
    flags = "publish",
    priority = 120
)]
pub struct MediaPicker {
    /// Non-zero session ID returned by `MediaPickerSpec::open_embedded` (`0` = unbound/fallback).
    #[effect(realize, paint)]
    #[default(MediaPickerId::NONE)]
    pub picker_id: MediaPickerId,
    /// Corner radius in density-independent pixels applied to the hosted picker surface.
    #[effect(paint)]
    #[default(0.0f32)]
    pub border_radius_dp: f32,
    /// Whether the hosted inline picker surface accepts pointer/touch input.
    #[effect(paint)]
    #[default(true)]
    pub interactive: bool,
}

const _: () = assert!(MediaPicker::DESC.words() == 3);
