//! Slim presentation-only `#[derive(NvTable)]` schema for [`MediaPicker`]
//! (`"nv.media_picker"`, 0 commands, 0 table events).
//!
//! All picker lifecycle, modal selection, system camera capture, continuous deselection, and
//! push events live on the Direct-FFI control plane (`src/spec.rs`, `0x0022`). This table
//! carries only the presentation binding (`picker_id`, `border_radius_dp`, `interactive`).

use nativeview_store::NvTable;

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
    #[default(0u32)]
    pub picker_id: u32,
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
