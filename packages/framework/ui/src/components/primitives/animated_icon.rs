//! Animated vector icon primitive ([`AnimatedIcon`]) built directly on `nv.lottie` (`NVLT` v2)
//! and `nativeview-animated-icons` (`NVAP` v1).
//!
//! - Compile-time icons (`AnimatedIconSource::Def(animated_icon!("signature:heart"))`) borrow
//!   pre-validated `&'static [u32]` `NVLT` v2 words with zero runtime JSON parsing or heap
//!   allocation.
//! - Dynamic icons (`AnimatedIconSource::Named("generative-icons:heart".into())`) resolve through
//!   a scoped [`provide_animated_icon_registry`] context or [`AnimatedIconRegistry::global()`].
//! - SF Symbols + Telegram palette factorization ([`IconRenderingMode`]) and style/weight controls
//!   ([`IconStyleVariant`], `weight: 1.0..=3.0`) compile cleanly to Lottie 2.0 `slots`.
//! - Trigger choreography ([`AnimatedIconTrigger`]) supports `Manual`, `OnPress`, `OnHover`,
//!   dual-state `Active(bool)` transitions, and `Loop`, honoring `prefers-reduced-motion` (0 Hz
//!   poster snap), automatic RTL mirroring, Dynamic Type sizing, and accessible defaults.

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, InteractionEvent, Key64};
pub use nativeview_animated_icons::{
    AnimatedIconDef, AnimatedIconFlags, AnimatedIconPack, AnimatedIconRegistry,
    OwnedAnimatedIconPack, ResolvedAnimatedIcon, StaticAnimatedIconPack,
};
use nativeview_animated_icons::detect_animated_icon_flags;
use nativeview_interop::traits::{use_trait, ReducedMotion};
use nativeview_lottie::{
    lottie_modifier, Lottie, LottieAsset, LottieEvent, LottieFit, LottieLoopMode,
    LottieSlotOverrides, LottieSpec,
};
use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, LocalSignal};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    component, AriaProps, LeafNode, ModifierList, OptProp, OptTextProp, Prop, View,
};

#[cfg(feature = "icons")]
pub use crate::components::primitives::icon::IconSize;
use crate::theme::{use_theme, Theme};

/// Semantic size scale for [`AnimatedIcon`].
#[cfg(not(feature = "icons"))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum IconSize {
    /// 12px base.
    Xs,
    /// 16px base.
    Sm,
    /// 20px base (default).
    #[default]
    Md,
    /// 24px base.
    Lg,
    /// 32px base.
    Xl,
    /// Explicit base pixel dimension.
    Px(f32),
}

#[cfg(not(feature = "icons"))]
impl IconSize {
    /// Base logical pixel dimension before Dynamic Type scaling.
    #[inline]
    #[must_use]
    pub const fn base_px(self) -> f32 {
        match self { Self::Xs => 12.0, Self::Sm => 16.0, Self::Md => 20.0, Self::Lg => 24.0, Self::Xl => 32.0, Self::Px(px) => px }
    }
}

#[inline]
fn resolve_icon_px(size: IconSize, theme: &Theme) -> f32 {
    let base = size.base_px();
    theme.scaled_control_px(if base.is_finite() && base > 0.0 { base } else { 20.0 })
}

/// Source of an [`AnimatedIcon`]'s vector animation payload.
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
    fn default() -> Self { Self::Named(Cow::Borrowed("")) }
}
impl From<AnimatedIconDef> for AnimatedIconSource {
    #[inline] fn from(def: AnimatedIconDef) -> Self { Self::Def(def) }
}
impl From<ResolvedAnimatedIcon> for AnimatedIconSource {
    #[inline] fn from(r: ResolvedAnimatedIcon) -> Self { Self::Asset { asset: r.asset, flags: r.flags } }
}
impl From<LottieAsset> for AnimatedIconSource {
    #[inline]
    fn from(asset: LottieAsset) -> Self {
        let flags = detect_animated_icon_flags("", &asset, false);
        Self::Asset { asset, flags }
    }
}
impl From<&'static str> for AnimatedIconSource {
    #[inline] fn from(id: &'static str) -> Self { Self::Named(Cow::Borrowed(id)) }
}
impl From<String> for AnimatedIconSource {
    #[inline] fn from(id: String) -> Self { Self::Named(Cow::Owned(id)) }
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

/// Interaction and lifecycle playback choreography for [`AnimatedIcon`].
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
    ColorRgba::rgba(c.r, c.g, c.b, a)
}

#[inline]
fn clamp_weight(w: f32) -> f32 {
    if w.is_finite() { w.clamp(1.0, 3.0) } else { 2.0 }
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
/// into a canonical [`LottieSlotOverrides`] resource (`None` when default `Monochrome` + `Outline`
/// + `2.0` weight needs no `LottieSlotOverrides` `Arc`, avoiding allocation on icons without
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
        IconRenderingMode::Palette { primary, secondary, accent, surface } => {
            b = b.with_color("color.primary", primary);
            if let Some(c) = secondary { b = b.with_color("color.secondary", c); }
            if let Some(c) = accent { b = b.with_color("color.accent", c); }
            if let Some(c) = surface { b = b.with_color("color.surface", c); }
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

#[inline]
const fn trigger_discriminant(trigger: AnimatedIconTrigger) -> u8 {
    match trigger {
        AnimatedIconTrigger::Manual => 0,
        AnimatedIconTrigger::OnPress => 1,
        AnimatedIconTrigger::OnHover => 2,
        AnimatedIconTrigger::Active(_) => 3,
        AnimatedIconTrigger::Loop => 4,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTransition { ToActive, ToRest }

#[derive(Debug, Clone, Copy, Default)]
struct ActiveTracker {
    key: Option<(u64, u8)>,
    last_active: Option<bool>,
    transition: Option<ActiveTransition>,
    seq: u32,
}

impl ActiveTracker {
    fn sync_non_active(&mut self, asset_hash: u64, trigger: AnimatedIconTrigger) {
        let k = (asset_hash, trigger_discriminant(trigger));
        if self.key != Some(k) {
            *self = Self { key: Some(k), last_active: None, transition: None, seq: self.seq };
        }
    }

    fn observe(&mut self, asset_hash: u64, active: bool) -> (Option<ActiveTransition>, u32) {
        let k = (asset_hash, trigger_discriminant(AnimatedIconTrigger::Active(active)));
        if self.key != Some(k) {
            *self = Self { key: Some(k), last_active: Some(active), transition: None, seq: self.seq };
            return (None, self.seq);
        }
        if let Some(prev) = self.last_active
            && prev != active
        {
            self.last_active = Some(active);
            self.seq = self.seq.wrapping_add(1);
            self.transition = Some(if active { ActiveTransition::ToActive } else { ActiveTransition::ToRest });
        } else if self.last_active.is_none() {
            self.last_active = Some(active);
            self.transition = None;
        }
        (self.transition, self.seq)
    }
}

#[inline]
fn rest_poster_frame(asset: &LottieAsset) -> f32 {
    asset.marker("rest").or_else(|| asset.marker("idle"))
        .or_else(|| asset.marker("select")).or_else(|| asset.marker("action"))
        .map_or_else(|| asset.header().in_frame, |m| m.time)
}

#[inline]
fn active_poster_frame(asset: &LottieAsset) -> f32 {
    asset.marker("active").map(|m| m.time)
        .or_else(|| asset.marker("select").or_else(|| asset.marker("action")).map(|m| m.end_frame()))
        .unwrap_or_else(|| asset.header().out_frame)
}

#[inline]
fn frame_to_progress(asset: &LottieAsset, frame: f32) -> f32 {
    let h = asset.header();
    let span = h.out_frame - h.in_frame;
    if span > 1e-5 { ((frame - h.in_frame) / span).clamp(0.0, 1.0) } else { 0.0 }
}

#[inline]
fn marker_or_full(asset: &LottieAsset, primary: &str, fallback: Option<&str>) -> (f32, f32) {
    asset.marker(primary)
        .or_else(|| fallback.and_then(|f| asset.marker(f)))
        .map_or_else(|| { let h = asset.header(); (h.in_frame, h.out_frame) }, |m| (m.time, m.end_frame()))
}

struct SpecInputs<'a> {
    asset: LottieAsset,
    flags: AnimatedIconFlags,
    trigger: AnimatedIconTrigger,
    rendering_mode: IconRenderingMode,
    style_variant: IconStyleVariant,
    weight: f32,
    tint: Option<ColorRgba>,
    mirror_override: Option<bool>,
    reduced_motion: bool,
    manual_playing: bool,
    manual_loop_mode: LottieLoopMode,
    manual_progress: Option<f32>,
    manual_play_seq: u32,
    speed: f32,
    interactive_seq: u32,
    theme: &'a Theme,
}

fn build_lottie_spec(inp: SpecInputs<'_>, active_tracker: &mut ActiveTracker) -> LottieSpec {
    let safe_speed = if inp.speed.is_finite() && inp.speed != 0.0 { inp.speed } else { 1.0 };
    let abs_speed = safe_speed.abs();
    let rest_frame = rest_poster_frame(&inp.asset);
    let active_frame = active_poster_frame(&inp.asset);
    let resolved_mode = inp.rendering_mode.resolve(inp.flags, inp.tint);
    let slots = compile_icon_slots(
        resolved_mode, inp.style_variant, inp.weight, inp.tint, inp.theme,
        asset_has_style_slots(&inp.asset),
    );
    let mirror = inp.mirror_override.unwrap_or_else(|| inp.flags.mirror_rtl());
    let (effective_tint, inherit_text_color) = match resolved_mode {
        IconRenderingMode::Auto | IconRenderingMode::Monochrome => (inp.tint.map(Rgba::from), inp.tint.is_none()),
        IconRenderingMode::Hierarchical => (Some(Rgba::from(inp.tint.unwrap_or(inp.theme.text.primary))), false),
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
            spec.playing(inp.manual_playing).loop_mode(inp.manual_loop_mode)
                .speed(safe_speed).progress(inp.manual_progress)
                .play_seq(inp.manual_play_seq).reduced_motion_frame(rest_frame)
        }
        AnimatedIconTrigger::Loop => {
            active_tracker.sync_non_active(asset_hash, inp.trigger);
            spec.playing(true).loop_mode(LottieLoopMode::Loop)
                .speed(safe_speed).progress(None).reduced_motion_frame(rest_frame)
        }
        AnimatedIconTrigger::OnPress | AnimatedIconTrigger::OnHover => {
            active_tracker.sync_non_active(asset_hash, inp.trigger);
            let (seg_s, seg_e) = marker_or_full(&inp.asset, "action", None);
            let spec = spec.loop_mode(LottieLoopMode::Once).reduced_motion_frame(rest_frame);
            if inp.interactive_seq == 0 {
                spec.playing(false).progress(Some(frame_to_progress(&inp.asset, rest_frame))).play_seq(0)
            } else {
                spec.playing(true).speed(abs_speed).progress(None)
                    .segment(seg_s, seg_e).play_seq(inp.interactive_seq)
            }
        }
        AnimatedIconTrigger::Active(is_active) => {
            let (transition, seq) = active_tracker.observe(asset_hash, is_active);
            let poster = if is_active { active_frame } else { rest_frame };
            let base = spec.loop_mode(LottieLoopMode::Once).play_seq(seq).reduced_motion_frame(poster);
            if inp.reduced_motion || transition.is_none() {
                return base.playing(false).progress(Some(frame_to_progress(&inp.asset, poster)));
            }
            let (seg_s, seg_e, play_speed) = match transition {
                Some(ActiveTransition::ToActive) => {
                    let (s, e) = marker_or_full(&inp.asset, "select", Some("action"));
                    (s, e, abs_speed)
                }
                Some(ActiveTransition::ToRest) => {
                    if let Some(m) = inp.asset.marker("deselect").or_else(|| inp.asset.marker("reverse")) {
                        (m.time, m.end_frame(), abs_speed)
                    } else {
                        let (s, e) = marker_or_full(&inp.asset, "select", Some("action"));
                        (s, e, -abs_speed)
                    }
                }
                None => (poster, poster, abs_speed),
            };
            base.playing(true).speed(play_speed).progress(None).segment(seg_s, seg_e)
        }
    }
}

fn resolve_source(
    source: &AnimatedIconSource,
    scoped: Option<&Arc<AnimatedIconRegistry>>,
) -> Option<(LottieAsset, AnimatedIconFlags)> {
    match source {
        AnimatedIconSource::Def(def) => Some((def.to_asset(), def.flags())),
        AnimatedIconSource::Asset { asset, flags } => Some((asset.clone(), *flags)),
        AnimatedIconSource::Named(id) if !id.is_empty() => {
            let r = scoped.and_then(|reg| reg.resolve(id))
                .or_else(|| AnimatedIconRegistry::global().resolve(id))?;
            Some((r.asset, r.flags))
        }
        AnimatedIconSource::Named(_) => None,
    }
}

/// Cross-platform animated vector icon (`nv.lottie`) backed by compile-time [`AnimatedIconDef`]s
/// or binary `.nvapack` collections.
///
/// Renders onto a single [`LeafNode`] with zero wrapper nodes. Decorative by default
/// (`aria-hidden` when `label` is `None`); exposes `role="img"` + accessible label when `label`
/// is set.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn AnimatedIcon(
    icon: Prop<AnimatedIconSource>,
    #[prop(default)] size: Prop<IconSize>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default)] rendering_mode: Prop<IconRenderingMode>,
    #[prop(default)] style_variant: Prop<IconStyleVariant>,
    #[prop(default = 2.0f32)] weight: Prop<f32>,
    #[prop(default)] trigger: Prop<AnimatedIconTrigger>,
    #[prop(default = true)] playing: Prop<bool>,
    #[prop(default = LottieLoopMode::Once)] loop_mode: Prop<LottieLoopMode>,
    #[prop(default)] progress: OptProp<f32>,
    #[prop(default = 0u32)] play_seq: Prop<u32>,
    #[prop(default = 1.0f32)] speed: Prop<f32>,
    #[prop(default)] mirror_rtl: OptProp<bool>,
    #[prop(default)] reduced_motion: OptProp<bool>,
    #[prop(optional, strip_option, into)] on_complete: Option<Callback<()>>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let scoped_registry = try_use_context::<Arc<AnimatedIconRegistry>>();
    let icon_copy = icon.into_copy();
    let size_copy = size.into_copy();
    let tint_copy = tint.into_copy();
    let mode_copy = rendering_mode.into_copy();
    let variant_copy = style_variant.into_copy();
    let weight_copy = weight.into_copy();
    let trigger_copy = trigger.into_copy();
    let playing_copy = playing.into_copy();
    let loop_mode_copy = loop_mode.into_copy();
    let progress_copy = progress.into_copy();
    let play_seq_copy = play_seq.into_copy();
    let speed_copy = speed.into_copy();
    let mirror_copy = mirror_rtl.into_copy();
    let reduced_copy = reduced_motion.into_copy();
    let label_copy = label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let interactive_seq = LocalSignal::new(0u32);
    let active_tracker = Rc::new(Cell::new(ActiveTracker::default()));
    let active_for_spec = Rc::clone(&active_tracker);

    let spec_prop = Prop::Derived(Box::new(move || {
        let (asset, flags) = resolve_source(&icon_copy.get(), scoped_registry.as_ref())?;
        let theme = use_theme();
        let reduced = reduced_copy.get().unwrap_or_else(use_trait::<ReducedMotion>);
        let mut tracker = active_for_spec.get();
        let spec = build_lottie_spec(
            SpecInputs {
                asset, flags, trigger: trigger_copy.get(), rendering_mode: mode_copy.get(),
                style_variant: variant_copy.get(), weight: weight_copy.get(), tint: tint_copy.get(),
                mirror_override: mirror_copy.get(), reduced_motion: reduced,
                manual_playing: playing_copy.get(), manual_loop_mode: loop_mode_copy.get(),
                manual_progress: progress_copy.get(), manual_play_seq: play_seq_copy.get(),
                speed: speed_copy.get(), interactive_seq: interactive_seq.get(), theme: &theme,
            },
            &mut tracker,
        );
        active_for_spec.set(tracker);
        Some(spec)
    }));

    let aria = AriaProps::new()
        .role(AriaRole::Image)
        .hidden(Prop::Derived(Box::new(move || label_copy.get().is_none())))
        .label(OptTextProp::Derived(Box::new(move || label_copy.get())));

    let initial_trigger = untrack(|| trigger_copy.get());
    let mut node = LeafNode::new()
        .test_id(test_id)
        .aria(aria)
        .with(lottie_modifier(spec_prop))
        .style(move || {
            let dim = resolve_icon_px(size_copy.get(), &use_theme());
            TypedStyle::new().width_px(dim).height_px(dim).flex_shrink(0.0)
                .merge_opt(nv_style_copy.get().as_ref())
        });

    if matches!(initial_trigger, AnimatedIconTrigger::OnPress) {
        node = node.on_press(move |_| {
            if matches!(trigger_copy.get(), AnimatedIconTrigger::OnPress) {
                let _ = interactive_seq.try_set(interactive_seq.peek().wrapping_add(1).max(1));
            }
        });
        #[cfg(feature = "haptics")]
        if let Some(m) = nativeview_haptics::opt_press_haptic_modifier(move || {
            matches!(trigger_copy.get(), AnimatedIconTrigger::OnPress)
                .then_some(nativeview_haptics::PressHaptic::Selection)
        }) {
            node = node.with(m);
        }
    }

    if matches!(initial_trigger, AnimatedIconTrigger::OnHover) {
        node = node.on_pointer(InteractionEvent::PointerEnter, move |_| {
            if matches!(trigger_copy.get(), AnimatedIconTrigger::OnHover) {
                let _ = interactive_seq.try_set(interactive_seq.peek().wrapping_add(1).max(1));
            }
        });
    }

    if let Some(cb) = on_complete {
        node = node.on_event::<Lottie>(LottieEvent::Complete, move |_| { let _ = cb.try_call(()); });
    }

    node.with(with)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_tracker_rests_on_mount_and_asset_swap() {
        let mut tracker = ActiveTracker::default();
        assert_eq!(tracker.observe(11, false), (None, 0));
        assert_eq!(tracker.observe(11, false), (None, 0));
        assert_eq!(tracker.observe(11, true), (Some(ActiveTransition::ToActive), 1));
        assert_eq!(tracker.observe(11, true), (Some(ActiveTransition::ToActive), 1));
        assert_eq!(tracker.observe(22, true), (None, 1));
        assert_eq!(tracker.observe(22, false), (Some(ActiveTransition::ToRest), 2));
        assert_eq!(tracker.observe(22, true), (Some(ActiveTransition::ToActive), 3));
    }
}
