//! Specification types, Lottie 2.0 slot compilation, and playback choreography for
//! [`super::AnimatedIcon`].

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, Key64};
use nativeview_animated_icons::detect_animated_icon_flags;
pub use nativeview_animated_icons::{
    AnimatedIconDef, AnimatedIconFlags, AnimatedIconPack, AnimatedIconRegistry,
    OwnedAnimatedIconPack, ResolvedAnimatedIcon, StaticAnimatedIconPack,
};
use nativeview_lottie::{LottieAsset, LottieFit, LottieLoopMode, LottieSlotOverrides, LottieSpec};
use nativeview_reactive::provide_context;
use nativeview_store::Rgba;

use crate::theme::Theme;

/// Source of an [`super::AnimatedIcon`]'s vector animation payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnimatedIconSource {
    /// Compile-time baked [`AnimatedIconDef`] (`Copy`, zero decode, zero allocation).
    Def(AnimatedIconDef),
    /// Direct [`LottieAsset`] with explicit metadata flags.
    Asset {
        /// Compiled flat `nv.res.lottie` (`NVLT` v2) asset.
        asset: LottieAsset,
        /// Per-icon rendering metadata flags (RTL mirroring, multicolor, slots, stateful).
        flags: AnimatedIconFlags,
    },
    /// Dynamic identifier (`"<prefix>:<name>"`) resolved via the scoped or global
    /// [`AnimatedIconRegistry`].
    Named(Cow<'static, str>),
}

impl Default for AnimatedIconSource {
    fn default() -> Self {
        Self::Named(Cow::Borrowed(""))
    }
}
impl From<AnimatedIconDef> for AnimatedIconSource {
    #[inline]
    fn from(def: AnimatedIconDef) -> Self {
        Self::Def(def)
    }
}
impl From<ResolvedAnimatedIcon> for AnimatedIconSource {
    #[inline]
    fn from(r: ResolvedAnimatedIcon) -> Self {
        Self::Asset {
            asset: r.asset,
            flags: r.flags,
        }
    }
}
impl From<LottieAsset> for AnimatedIconSource {
    #[inline]
    fn from(asset: LottieAsset) -> Self {
        let flags = detect_animated_icon_flags("", &asset, false);
        Self::Asset { asset, flags }
    }
}
impl From<&'static str> for AnimatedIconSource {
    #[inline]
    fn from(id: &'static str) -> Self {
        Self::Named(Cow::Borrowed(id))
    }
}
impl From<String> for AnimatedIconSource {
    #[inline]
    fn from(id: String) -> Self {
        Self::Named(Cow::Owned(id))
    }
}

/// Provides a scoped [`AnimatedIconRegistry`] into the current reactive scope for
/// [`AnimatedIconSource::Named`].
#[inline]
pub fn provide_animated_icon_registry(registry: Arc<AnimatedIconRegistry>) {
    provide_context(registry);
}

/// SF Symbols & Telegram palette rendering mode compiled onto Lottie 2.0 `slots`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IconRenderingMode {
    /// Automatically selects [`Self::Multicolor`] when `flags.multicolor() && tint.is_none()`,
    /// or [`Self::Monochrome`] otherwise.
    #[default]
    Auto,
    /// Single-color rendering: `"color.primary"` uses `tint` when set, or inherits
    /// `Typography::color` when `tint` is `None`.
    Monochrome,
    /// Hierarchical opacity ramp derived from primary color (`tint` or `theme.text.primary`):
    /// `"color.primary"` at 100%, `"color.secondary"` at 45% alpha, `"color.accent"` at 22% alpha.
    Hierarchical,
    /// Explicit multi-layer palette bound to `"color.primary"`, `"color.secondary"`,
    /// `"color.accent"`, and `"color.surface"`.
    Palette {
        /// Primary stroke/fill slot color (`"color.primary"`).
        primary: ColorRgba,
        /// Optional secondary layer slot color (`"color.secondary"`).
        secondary: Option<ColorRgba>,
        /// Optional tertiary accent slot color (`"color.accent"`).
        accent: Option<ColorRgba>,
        /// Optional surface knockout / background slot color (`"color.surface"`).
        surface: Option<ColorRgba>,
    },
    /// Preserves authored fixed multicolor layers while allowing `"color.surface"` theme polarity
    /// adaptation.
    Multicolor,
}

impl IconRenderingMode {
    /// Resolves [`Self::Auto`] against `flags` and `tint` into a concrete rendering mode.
    #[inline]
    #[must_use]
    pub const fn resolve(self, flags: AnimatedIconFlags, tint: Option<ColorRgba>) -> Self {
        match self {
            Self::Auto if flags.multicolor() && tint.is_none() => Self::Multicolor,
            Self::Auto => Self::Monochrome,
            other => other,
        }
    }
}

/// Visual style variant mapped to Lottie 2.0 `generative-icons` style slots (`style.outline`,
/// `style.solid`, `style.tint`, and `style.outline.light/regular/bold`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IconStyleVariant {
    /// Outlined strokes (`style.outline = 100`, `style.solid = 0`, `style.tint = 0`).
    #[default]
    Outline,
    /// Filled solid glyph (`style.solid = 100`, `style.outline = 0`, `style.tint = 0`).
    Solid,
    /// Outlined glyph with tinted secondary fill (`style.outline = 100`, `style.tint = 100`,
    /// `style.solid = 0`).
    Duotone,
}

/// Interaction and lifecycle playback choreography for [`super::AnimatedIcon`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AnimatedIconTrigger {
    /// Caller controls `playing`, `progress`, `play_seq`, `speed`, and `loop_mode` directly.
    #[default]
    Manual,
    /// Plays one-shot `"action"` marker (or full clip) on pointer press; optional subtle haptic
    /// when `feature = "haptics"` is enabled.
    OnPress,
    /// Plays one-shot `"action"` marker (or full clip) on pointer enter.
    OnHover,
    /// Dual-state toggle choreography: plays `"select"`/`"action"` forward on `false -> true`,
    /// plays `"deselect"`/`"reverse"` or reversed playback on `true -> false`, and snaps cleanly
    /// to `"active"` or `"rest"` at 0 Hz under `prefers-reduced-motion` and on initial mount.
    Active(bool),
    /// Continuous looping playback, still snapping to `"rest"` poster frame at 0 Hz under
    /// `prefers-reduced-motion`.
    Loop,
}

#[inline]
fn scale_alpha(c: ColorRgba, factor: f32) -> ColorRgba {
    let a = (f32::from(c.a) * factor).round().clamp(0.0, 255.0) as u8;
    c.with_alpha(a)
}

#[inline]
fn clamp_weight(w: f32) -> f32 {
    if w.is_finite() {
        w.clamp(1.0, 3.0)
    } else {
        2.0
    }
}

const KEY_STYLE_OUTLINE: Key64 = Key64::of("style.outline");
const KEY_STYLE_SOLID: Key64 = Key64::of("style.solid");
const KEY_STYLE_TINT: Key64 = Key64::of("style.tint");
const KEY_STYLE_OUTLINE_WIDTH: Key64 = Key64::of("style.outline.width");
const KEY_STYLE_OUTLINE_REGULAR: Key64 = Key64::of("style.outline.regular");

#[inline]
fn asset_has_style_slots(asset: &LottieAsset) -> bool {
    let view = asset.view();
    view.slot_count() > 0
        && (view.slot_by_key(KEY_STYLE_OUTLINE_WIDTH).is_some()
            || view.slot_by_key(KEY_STYLE_OUTLINE_REGULAR).is_some()
            || view.slot_by_key(KEY_STYLE_OUTLINE).is_some()
            || view.slot_by_key(KEY_STYLE_SOLID).is_some()
            || view.slot_by_key(KEY_STYLE_TINT).is_some())
}

/// Compiles [`IconRenderingMode`], [`IconStyleVariant`], `weight`, `tint`, and active [`Theme`]
/// into a canonical [`LottieSlotOverrides`] resource (`None` when default `Monochrome`, `Outline`,
/// and `2.0` weight need no `LottieSlotOverrides` `Arc`, avoiding allocation on icons without
/// `style.*` slots).
#[must_use]
pub fn compile_icon_slots(
    mode: IconRenderingMode,
    variant: IconStyleVariant,
    weight: f32,
    tint: Option<ColorRgba>,
    theme: &Theme,
    has_style_slots: bool,
) -> Option<LottieSlotOverrides> {
    let w = clamp_weight(weight);
    let default_style = variant == IconStyleVariant::Outline && (w - 2.0).abs() < 1e-4;
    let emit_style = has_style_slots || !default_style;

    let mut b = LottieSlotOverrides::new();
    let mut has_color = false;
    match mode {
        IconRenderingMode::Auto | IconRenderingMode::Monochrome => {
            if emit_style && let Some(c) = tint {
                b = b.with_color("color.primary", c);
                has_color = true;
            }
        }
        IconRenderingMode::Hierarchical => {
            let primary = tint.unwrap_or(theme.text.primary);
            b = b
                .with_color("color.primary", primary)
                .with_color("color.secondary", scale_alpha(primary, 0.45))
                .with_color("color.accent", scale_alpha(primary, 0.22));
            has_color = true;
        }
        IconRenderingMode::Palette {
            primary,
            secondary,
            accent,
            surface,
        } => {
            b = b.with_color("color.primary", primary);
            if let Some(c) = secondary {
                b = b.with_color("color.secondary", c);
            }
            if let Some(c) = accent {
                b = b.with_color("color.accent", c);
            }
            if let Some(c) = surface {
                b = b.with_color("color.surface", c);
            }
            has_color = true;
        }
        IconRenderingMode::Multicolor => {
            b = b.with_color("color.surface", theme.surface.base);
            has_color = true;
        }
    }
    if !has_color && !emit_style {
        return None;
    }
    if emit_style {
        let (outline_op, solid_op, tint_op) = match variant {
            IconStyleVariant::Outline => (100.0, 0.0, 0.0),
            IconStyleVariant::Solid => (0.0, 100.0, 0.0),
            IconStyleVariant::Duotone => (100.0, 0.0, 100.0),
        };
        let (light_op, regular_op, bold_op) = match (variant == IconStyleVariant::Solid, w) {
            (true, _) => (0.0, 0.0, 0.0),
            (false, x) if x < 1.5 => (100.0, 0.0, 0.0),
            (false, x) if x <= 2.5 => (0.0, 100.0, 0.0),
            (false, _) => (0.0, 0.0, 100.0),
        };
        b = b
            .with_scalar("style.outline", outline_op)
            .with_scalar("style.solid", solid_op)
            .with_scalar("style.tint", tint_op)
            .with_scalar("style.outline.width", w)
            .with_scalar("style.outline.light", light_op)
            .with_scalar("style.outline.regular", regular_op)
            .with_scalar("style.outline.bold", bold_op);
    }
    Some(b.build())
}

#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTransition {
    ToActive,
    ToRest,
}

#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ActiveTracker {
    key: Option<(u64, core::mem::Discriminant<AnimatedIconTrigger>)>,
    last_active: Option<bool>,
    transition: Option<ActiveTransition>,
    seq: u32,
}

impl ActiveTracker {
    pub fn sync_non_active(&mut self, asset_hash: u64, trigger: AnimatedIconTrigger) {
        let k = (asset_hash, core::mem::discriminant(&trigger));
        if self.key != Some(k) {
            *self = Self {
                key: Some(k),
                last_active: None,
                transition: None,
                seq: self.seq,
            };
        }
    }

    pub fn observe(&mut self, asset_hash: u64, active: bool) -> (Option<ActiveTransition>, u32) {
        let k = (
            asset_hash,
            core::mem::discriminant(&AnimatedIconTrigger::Active(active)),
        );
        if self.key != Some(k) {
            *self = Self {
                key: Some(k),
                last_active: Some(active),
                transition: None,
                seq: self.seq,
            };
            return (None, self.seq);
        }
        if let Some(prev) = self.last_active
            && prev != active
        {
            self.last_active = Some(active);
            self.seq = self.seq.wrapping_add(1);
            self.transition = Some(if active {
                ActiveTransition::ToActive
            } else {
                ActiveTransition::ToRest
            });
        } else if self.last_active.is_none() {
            self.last_active = Some(active);
            self.transition = None;
        }
        (self.transition, self.seq)
    }
}

#[inline]
fn rest_poster_frame(asset: &LottieAsset) -> f32 {
    asset
        .marker("rest")
        .or_else(|| asset.marker("idle"))
        .or_else(|| asset.marker("select"))
        .or_else(|| asset.marker("action"))
        .map_or_else(|| asset.header().in_frame, |m| m.time)
}

#[inline]
fn active_poster_frame(asset: &LottieAsset) -> f32 {
    asset
        .marker("active")
        .map(|m| m.time)
        .or_else(|| {
            asset
                .marker("select")
                .or_else(|| asset.marker("action"))
                .map(|m| m.end_frame())
        })
        .unwrap_or_else(|| asset.header().out_frame)
}

#[inline]
fn frame_to_progress(asset: &LottieAsset, frame: f32) -> f32 {
    let h = asset.header();
    let span = h.out_frame - h.in_frame;
    if span > 1e-5 {
        ((frame - h.in_frame) / span).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[inline]
fn marker_or_full(asset: &LottieAsset, primary: &str, fallback: Option<&str>) -> (f32, f32) {
    asset
        .marker(primary)
        .or_else(|| fallback.and_then(|f| asset.marker(f)))
        .map_or_else(
            || {
                let h = asset.header();
                (h.in_frame, h.out_frame)
            },
            |m| (m.time, m.end_frame()),
        )
}

#[doc(hidden)]
pub struct SpecInputs<'a> {
    pub asset: LottieAsset,
    pub flags: AnimatedIconFlags,
    pub trigger: AnimatedIconTrigger,
    pub rendering_mode: IconRenderingMode,
    pub style_variant: IconStyleVariant,
    pub weight: f32,
    pub tint: Option<ColorRgba>,
    pub mirror_override: Option<bool>,
    pub reduced_motion: bool,
    pub manual_playing: bool,
    pub manual_loop_mode: LottieLoopMode,
    pub manual_progress: Option<f32>,
    pub manual_play_seq: u32,
    pub speed: f32,
    pub interactive_seq: u32,
    pub theme: &'a Theme,
}

#[doc(hidden)]
pub fn build_lottie_spec(inp: SpecInputs<'_>, active_tracker: &mut ActiveTracker) -> LottieSpec {
    let safe_speed = if inp.speed.is_finite() && inp.speed != 0.0 {
        inp.speed
    } else {
        1.0
    };
    let abs_speed = safe_speed.abs();
    let rest_frame = rest_poster_frame(&inp.asset);
    let active_frame = active_poster_frame(&inp.asset);
    let resolved_mode = inp.rendering_mode.resolve(inp.flags, inp.tint);
    let slots = compile_icon_slots(
        resolved_mode,
        inp.style_variant,
        inp.weight,
        inp.tint,
        inp.theme,
        asset_has_style_slots(&inp.asset),
    );
    let mirror = inp
        .mirror_override
        .unwrap_or_else(|| inp.flags.mirror_rtl());
    let (effective_tint, inherit_text_color) = match resolved_mode {
        IconRenderingMode::Auto | IconRenderingMode::Monochrome => {
            (inp.tint.map(Rgba::from), inp.tint.is_none())
        }
        IconRenderingMode::Hierarchical => (
            Some(Rgba::from(inp.tint.unwrap_or(inp.theme.text.primary))),
            false,
        ),
        IconRenderingMode::Palette { primary, .. } => (Some(Rgba::from(primary)), false),
        IconRenderingMode::Multicolor => (None, false),
    };
    let asset_hash = inp.asset.content_hash();

    let spec = LottieSpec::new(inp.asset.clone())
        .fit(LottieFit::Contain)
        .mirror_directional(mirror)
        .inherit_text_color(inherit_text_color)
        .tint(effective_tint)
        .slots(slots)
        .reduced_motion(inp.reduced_motion);

    match inp.trigger {
        AnimatedIconTrigger::Manual => {
            active_tracker.sync_non_active(asset_hash, inp.trigger);
            spec.playing(inp.manual_playing)
                .loop_mode(inp.manual_loop_mode)
                .speed(safe_speed)
                .progress(inp.manual_progress)
                .play_seq(inp.manual_play_seq)
                .reduced_motion_frame(rest_frame)
        }
        AnimatedIconTrigger::Loop => {
            active_tracker.sync_non_active(asset_hash, inp.trigger);
            spec.playing(true)
                .loop_mode(LottieLoopMode::Loop)
                .speed(safe_speed)
                .progress(None)
                .reduced_motion_frame(rest_frame)
        }
        AnimatedIconTrigger::OnPress | AnimatedIconTrigger::OnHover => {
            active_tracker.sync_non_active(asset_hash, inp.trigger);
            let (seg_s, seg_e) = marker_or_full(&inp.asset, "action", None);
            let spec = spec
                .loop_mode(LottieLoopMode::Once)
                .reduced_motion_frame(rest_frame);
            if inp.interactive_seq == 0 {
                spec.playing(false)
                    .progress(Some(frame_to_progress(&inp.asset, rest_frame)))
                    .play_seq(0)
            } else {
                spec.playing(true)
                    .speed(abs_speed)
                    .progress(None)
                    .segment(seg_s, seg_e)
                    .play_seq(inp.interactive_seq)
            }
        }
        AnimatedIconTrigger::Active(is_active) => {
            let (transition, seq) = active_tracker.observe(asset_hash, is_active);
            let poster = if is_active { active_frame } else { rest_frame };
            let base = spec
                .loop_mode(LottieLoopMode::Once)
                .play_seq(seq)
                .reduced_motion_frame(poster);
            if inp.reduced_motion || transition.is_none() {
                return base
                    .playing(false)
                    .progress(Some(frame_to_progress(&inp.asset, poster)));
            }
            let (seg_s, seg_e, play_speed) = match transition {
                Some(ActiveTransition::ToActive) => {
                    let (s, e) = marker_or_full(&inp.asset, "select", Some("action"));
                    (s, e, abs_speed)
                }
                Some(ActiveTransition::ToRest) => {
                    if let Some(m) = inp
                        .asset
                        .marker("deselect")
                        .or_else(|| inp.asset.marker("reverse"))
                    {
                        (m.time, m.end_frame(), abs_speed)
                    } else {
                        let (s, e) = marker_or_full(&inp.asset, "select", Some("action"));
                        (s, e, -abs_speed)
                    }
                }
                None => (poster, poster, abs_speed),
            };
            base.playing(true)
                .speed(play_speed)
                .progress(None)
                .segment(seg_s, seg_e)
        }
    }
}

#[doc(hidden)]
pub fn resolve_source(
    source: &AnimatedIconSource,
    scoped: Option<&Arc<AnimatedIconRegistry>>,
) -> Option<(LottieAsset, AnimatedIconFlags)> {
    match source {
        AnimatedIconSource::Def(def) => Some((def.to_asset(), def.flags())),
        AnimatedIconSource::Asset { asset, flags } => Some((asset.clone(), *flags)),
        AnimatedIconSource::Named(id) if !id.is_empty() => {
            let r = scoped
                .and_then(|reg| reg.resolve(id))
                .or_else(|| AnimatedIconRegistry::global().resolve(id))?;
            Some((r.asset, r.flags))
        }
        AnimatedIconSource::Named(_) => None,
    }
}
