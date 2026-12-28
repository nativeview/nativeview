//! Standalone Lottie-class vector animation player (`nv.lottie` / `nv.res.lottie`) for
//! Native View Engine.
//!
//! Parses standard Lottie JSON into a flat validated [`LottieAsset`] (`FlatResource`, `NVLT` v2)
//! with Lottie 2.0 Property Slots, Named Markers, Stroke Dashes, RTL Mirroring, Linear/Radial
//! Gradients, and Track Mattes, evaluates frames into reusable scratch buffers with **0 heap
//! allocations per frame**, idles at **0 Hz** when paused, scrubbed, finished, or under
//! `prefers-reduced-motion`, and renders natively across Skia, Web Canvas2D, Apple CoreGraphics /
//! SwiftUI, Android Views / Compose, Flutter, Direct2D, GTK4, Qt 6, and TUI.

#![warn(missing_docs)]

pub mod builder;
pub mod direct;
pub mod eval;
pub mod flags;
pub mod format;
pub mod parser;
pub mod policy;
pub mod runtime_service;
#[macro_use]
pub mod spec;
pub mod types;
#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;
#[cfg(feature = "view")]
mod view_ext;

use nativeview_abi::{
    EventBatchBuf, EventFlags, Key64, NodeId, SurfaceId, TimestampUs, ValidatedEvent,
};
pub use nativeview_engine::ext::frame::TickDemand;
use nativeview_store::{NodeStore, NvTable, Res, Rgba};

pub use builder::{
    pack_stroke_style, unpack_stroke_style, BezierPath, BezierVertex, Easing, FlatAssetWriter,
    GradientStopInput, LottieBuilder, LottieDashItem, LottieDashKind, LottieFillRule,
    LottieGradientKind, LottieMatteMode, LottieStrokeCap, LottieStrokeJoin, LottieTrimMode,
    ShapeListBuilder, TransformTracks,
};
pub use direct::DirectLottieEngine;
pub use eval::{
    compute_fit_transform, solve_cubic_bezier_easing, Affine2D, DrawCommand, DrawPaint,
    GradientStop, LottieEvalOptions, LottieEvalScratch, PathCmd,
};
pub use format::{
    compute_lottie_content_hash, compute_lottie_resource_hash, compute_lottie_slots_resource_hash,
    validate_lottie_slot_overrides_words, validate_lottie_words, BakedLottieWords, IntoLottieKey,
    LottieAsset, LottieAssetView, LottieHeader, LottieMarker, LottieSlotDef, LottieSlotOverrides,
    LottieSlotOverridesBuilder, LottieSlotOverridesView, LOTTIE_ASSET_KIND, LOTTIE_SLOTS_KIND,
    MAX_LOTTIE_WORDS,
};
pub use parser::{parse_lottie_json, parse_lottie_json_bytes, LottieParseError};
pub use runtime_service::{
    lottie_runtime_service, register_lottie_direct_service, unregister_lottie_direct_service,
    wire_to_direct_lottie_service, LottieRuntimeServiceHandle, LottieRuntimeServiceOps,
};
pub use types::{
    LottieConfig, LottieEvent, LottieFit, LottieFlags, LottieLoopMode, LottiePlaybackState,
    LottiePlaybackStep, LottieSpec, LOTTIE_INHERIT_TEXT_COLOR_BIT, LOTTIE_MIRROR_DIRECTIONAL_BIT,
    LOTTIE_REDUCED_MOTION_BIT,
};
#[cfg(feature = "view")]
pub use view_ext::{lottie_modifier, LottieModifier, LottieView, NodeLottieExt};

/// Declarative Lottie vector animation node table (`nv.lottie`).
#[derive(NvTable)]
#[nv_table(
    name = "nv.lottie",
    storage = "sparse",
    flags = "publish",
    events = LottieEvent
)]
pub struct Lottie {
    /// Interned compiled flat [`LottieAsset`] (`nv.res.lottie`) resource.
    #[effect(realize, paint)]
    pub asset: Res<LottieAsset>,
    /// Whether free-running playback clock is active (`false` pauses at 0 Hz).
    #[effect(paint)]
    #[default(true)]
    pub playing: bool,
    /// Playback looping mode (`Once`, `Loop`, `PingPong`).
    #[effect(paint)]
    #[default(LottieLoopMode::Loop)]
    pub loop_mode: LottieLoopMode,
    /// Aspect-ratio fit mode mapping composition bounds to node bounds (`Contain`, `Cover`, `Fill`).
    #[effect(paint)]
    #[default(LottieFit::Contain)]
    pub fit: LottieFit,
    /// Bitflags (`LOTTIE_REDUCED_MOTION_BIT`, `LOTTIE_MIRROR_DIRECTIONAL_BIT`,
    /// `LOTTIE_INHERIT_TEXT_COLOR_BIT`).
    #[effect(paint)]
    pub lottie_flags: LottieFlags,
    /// Playback speed multiplier (`< 0.0` plays in reverse; `0.0` pauses).
    #[effect(paint)]
    #[default(1.0)]
    pub speed: f32,
    /// Explicit scrubbed progress in `0.0..=1.0`, or `< 0.0` for free-running clock.
    #[effect(paint)]
    #[default(-1.0)]
    pub progress: f32,
    /// Optional segment start frame (`< 0.0` uses asset `in_frame`).
    #[effect(paint)]
    #[default(-1.0)]
    pub start_frame: f32,
    /// Optional segment end frame (`< 0.0` uses asset `out_frame`).
    #[effect(paint)]
    #[default(-1.0)]
    pub end_frame: f32,
    /// Static frame shown under reduced motion (`< 0.0` uses segment start frame).
    #[effect(paint)]
    #[default(-1.0)]
    pub reduced_motion_frame: f32,
    /// Monotonic restart trigger (`Once` mode restarts whenever incremented).
    #[effect(paint)]
    pub play_seq: u32,
    /// Optional convenience override for the `"color.primary"` property slot.
    #[effect(paint)]
    pub tint: Option<Rgba>,
    /// Optional semantic Lottie 2.0 property slot overrides (`nv.res.lottie_slots`).
    #[effect(paint)]
    pub slots: Res<LottieSlotOverrides>,
}

/// Reads and sanitizes a [`LottieConfig`] directly from a [`NodeStore`] [`Lottie`] row.
#[inline]
#[must_use]
pub fn read_lottie_config(store: &NodeStore, node: NodeId) -> Option<LottieConfig> {
    let row = store.try_row::<Lottie>(node)?;
    Some(LottieConfig::sanitize(
        row.playing(),
        row.loop_mode(),
        row.fit(),
        row.lottie_flags().bits(),
        row.speed(),
        row.progress(),
        row.start_frame(),
        row.end_frame(),
        row.reduced_motion_frame(),
        row.play_seq(),
        row.tint(),
    ))
}

/// Reads the optional zero-copy [`LottieSlotOverridesView`] attached to `node`, if present.
#[inline]
#[must_use]
pub fn read_lottie_slots<'a>(
    store: &'a NodeStore,
    node: NodeId,
) -> Option<LottieSlotOverridesView<'a>> {
    let row = store.try_row::<Lottie>(node)?;
    let slots_id = row.slots();
    if slots_id.is_none() {
        return None;
    }
    store.resources().get::<LottieSlotOverrides>(slots_id)
}

/// Reads both the sanitized [`LottieConfig`] and zero-copy [`LottieAssetView`] for `node`.
#[inline]
#[must_use]
pub fn read_lottie_node<'a>(
    store: &'a NodeStore,
    node: NodeId,
) -> Option<(LottieConfig, LottieAssetView<'a>)> {
    let row = store.try_row::<Lottie>(node)?;
    let res_id = row.asset();
    let asset = store.resources().get::<LottieAsset>(res_id)?;
    let cfg = LottieConfig::sanitize(
        row.playing(),
        row.loop_mode(),
        row.fit(),
        row.lottie_flags().bits(),
        row.speed(),
        row.progress(),
        row.start_frame(),
        row.end_frame(),
        row.reduced_motion_frame(),
        row.play_seq(),
        row.tint(),
    );
    Some((cfg, asset))
}

/// Reads the sanitized [`LottieConfig`], zero-copy [`LottieAssetView`], and optional
/// [`LottieSlotOverridesView`] for `node` in one row lookup.
#[inline]
#[must_use]
pub fn read_lottie_node_with_slots<'a>(
    store: &'a NodeStore,
    node: NodeId,
) -> Option<(
    LottieConfig,
    LottieAssetView<'a>,
    Option<LottieSlotOverridesView<'a>>,
)> {
    let row = store.try_row::<Lottie>(node)?;
    let res_id = row.asset();
    let asset = store.resources().get::<LottieAsset>(res_id)?;
    let slots_id = row.slots();
    let slots = if slots_id.is_none() {
        None
    } else {
        store.resources().get::<LottieSlotOverrides>(slots_id)
    };
    let cfg = LottieConfig::sanitize(
        row.playing(),
        row.loop_mode(),
        row.fit(),
        row.lottie_flags().bits(),
        row.speed(),
        row.progress(),
        row.start_frame(),
        row.end_frame(),
        row.reduced_motion_frame(),
        row.play_seq(),
        row.tint(),
    );
    Some((cfg, asset, slots))
}

/// Decodes a [`ValidatedEvent`] targeting [`Lottie::KEY`] as `Some(LottieEvent)`.
#[inline]
#[must_use]
pub fn lottie_event(ev: &ValidatedEvent<'_>) -> Option<LottieEvent> {
    ev.as_event::<LottieEvent>(Lottie::KEY)
}

/// Extension helper for emitting [`LottieEvent`] records into an [`EventBatchBuf`].
pub trait LottieEventBufExt {
    /// Appends a [`LottieEvent::Complete`] event for `node`.
    fn push_lottie_complete(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    );
}

impl LottieEventBufExt for EventBatchBuf {
    #[inline]
    fn push_lottie_complete(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    ) {
        self.push_event(
            nativeview_abi::TableEventInput {
                table: Lottie::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [0; 6],
            },
            LottieEvent::Complete,
            &[],
        );
    }
}

const _: () = assert!(Lottie::DESC.key.0 == Key64::of("nv.lottie").0);
const _: () = assert!(core::mem::size_of::<LottieEvent>() == 1);

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}
}
