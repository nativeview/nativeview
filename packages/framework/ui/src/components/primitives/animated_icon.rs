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

use nativeview_abi::{ColorRgba, InteractionEvent};
pub use nativeview_animated_icons::{
    AnimatedIconDef, AnimatedIconFlags, AnimatedIconPack, AnimatedIconRegistry,
    OwnedAnimatedIconPack, ResolvedAnimatedIcon, StaticAnimatedIconPack,
};
use nativeview_interop::traits::{use_trait, ReducedMotion};
use nativeview_lottie::{
    lottie_modifier, Lottie, LottieAsset, LottieEvent, LottieFit, LottieLoopMode,
    LottieSlotOverrides, LottieSpec,
};
use nativeview_reactive::{provide_context, try_use_context, Callback, LocalSignal};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    component, AriaProps, LeafNode, ModifierList, OptProp, OptTextProp, Prop, View,
};

#[cfg(feature = "icons")]
pub use super::icon::IconSize;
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
        match self {
            Self::Xs => 12.0, Self::Sm => 16.0, Self::Md => 20.0,
            Self::Lg => 24.0, Self::Xl => 32.0, Self::Px(px) => px,
        }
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
    #[inline]
    fn from(def: AnimatedIconDef) -> Self { Self::Def(def) }
}
impl From<ResolvedAnimatedIcon> for AnimatedIconSource {
    #[inline]
    fn from(r: ResolvedAnimatedIcon) -> Self { Self::Asset { asset: r.asset, flags: r.flags } }
}
impl From<LottieAsset> for AnimatedIconSource {
    #[inline]
    fn from(asset: LottieAsset) -> Self {
        let flags = if asset.header().slot_count > 0 { AnimatedIconFlags::HAS_SLOTS } else { AnimatedIconFlags::NONE };
        Self::Asset { asset, flags }
    }
}
impl From<&'static str> for AnimatedIconSource {
    #[inline]
    fn from(id: &'static str) -> Self { Self::Named(Cow::Borrowed(id)) }
}
impl From<String> for AnimatedIconSource {
    #[inline]
    fn from(id: String) -> Self { Self::Named(Cow::Owned(id)) }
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
    /// Single-color rendering: `"color.primary"` uses `tint` when set, or inherits
    /// `Typography::color` when `tint` is `None`.
    #[default]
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

/// Compiles [`IconRenderingMode`], [`IconStyleVariant`], `weight`, `tint`, and active [`Theme`]
/// into a canonical [`LottieSlotOverrides`] resource (`None` only when no overrides are needed
/// for a slot-free asset in default `Monochrome` + `Outline` + `2.0` weight).
#[must_use]
pub fn compile_icon_slots(
    mode: IconRenderingMode,
    variant: IconStyleVariant,
    weight: f32,
    tint: Option<ColorRgba>,
    theme: &Theme,
    has_slots: bool,
) -> Option<LottieSlotOverrides> {
    let w = clamp_weight(weight);
    let default_style = variant == IconStyleVariant::Outline && (w - 2.0).abs() < 1e-4;
    if !has_slots && mode == IconRenderingMode::Monochrome && tint.is_none() && default_style {
        return None;
    }

    let mut b = LottieSlotOverrides::new();
    match mode {
        IconRenderingMode::Monochrome => {
            if let Some(c) = tint {
                b = b.with_color("color.primary", c);
            }
        }
        IconRenderingMode::Hierarchical => {
            let primary = tint.unwrap_or(theme.text.primary);
            b = b
                .with_color("color.primary", primary)
                .with_color("color.secondary", scale_alpha(primary, 0.45))
                .with_color("color.accent", scale_alpha(primary, 0.22));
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
        }
        IconRenderingMode::Multicolor => {
            b = b.with_color("color.surface", theme.surface.base);
        }
    }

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

    Some(
        b.with_scalar("style.outline", outline_op)
            .with_scalar("style.solid", solid_op)
            .with_scalar("style.tint", tint_op)
            .with_scalar("style.outline.width", w)
            .with_scalar("style.outline.light", light_op)
            .with_scalar("style.outline.regular", regular_op)
            .with_scalar("style.outline.bold", bold_op)
            .build(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTransition {
    ToActive,
    ToRest,
}

#[derive(Debug, Clone, Copy, Default)]
struct ActiveTracker {
    last_active: Option<bool>,
    transition: Option<ActiveTransition>,
    seq: u32,
}

impl ActiveTracker {
    fn observe(&mut self, active: bool) -> (Option<ActiveTransition>, u32) {
        match self.last_active {
            None => {
                self.last_active = Some(active);
                self.transition = None;
            }
            Some(prev) if prev != active => {
                self.last_active = Some(active);
                self.seq = self.seq.wrapping_add(1);
                self.transition = Some(if active {
                    ActiveTransition::ToActive
                } else {
                    ActiveTransition::ToRest
                });
            }
            Some(_) => {}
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
    if let Some(m) = asset.marker("active") {
        m.time
    } else if let Some(m) = asset.marker("select").or_else(|| asset.marker("action")) {
        m.end_frame()
    } else {
        asset.header().out_frame
    }
}

#[inline]
fn frame_to_progress(asset: &LottieAsset, frame: f32) -> f32 {
    let h = asset.header();
    let span = h.out_frame - h.in_frame;
    if span > 1e-5 { ((frame - h.in_frame) / span).clamp(0.0, 1.0) } else { 0.0 }
}

#[inline]
fn action_segment(asset: &LottieAsset) -> (f32, f32) {
    asset.marker("action").map_or_else(
        || { let h = asset.header(); (h.in_frame, h.out_frame) },
        |m| (m.time, m.end_frame()),
    )
}

#[inline]
fn select_segment(asset: &LottieAsset) -> (f32, f32) {
    asset.marker("select").or_else(|| asset.marker("action")).map_or_else(
        || { let h = asset.header(); (h.in_frame, h.out_frame) },
        |m| (m.time, m.end_frame()),
    )
}

#[allow(clippy::too_many_arguments)]
fn build_lottie_spec(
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
    active_tracker: &mut ActiveTracker,
    theme: &Theme,
) -> LottieSpec {
    let safe_speed = if speed.is_finite() && speed != 0.0 {
        speed
    } else {
        1.0
    };
    let abs_speed = safe_speed.abs();
    let rest_frame = rest_poster_frame(&asset);
    let active_frame = active_poster_frame(&asset);
    let has_slots = flags.has_slots() || asset.header().slot_count > 0;
    let slots = compile_icon_slots(
        rendering_mode,
        style_variant,
        weight,
        tint,
        theme,
        has_slots,
    );
    let mirror = mirror_override.unwrap_or_else(|| flags.mirror_rtl());

    let (effective_tint, inherit_text_color) = match rendering_mode {
        IconRenderingMode::Monochrome => (tint.map(Rgba::from), tint.is_none()),
        IconRenderingMode::Hierarchical => (Some(Rgba::from(tint.unwrap_or(theme.text.primary))), false),
        IconRenderingMode::Palette { primary, .. } => (Some(Rgba::from(primary)), false),
        IconRenderingMode::Multicolor => (None, false),
    };

    let spec = LottieSpec::new(asset.clone())
        .fit(LottieFit::Contain)
        .mirror_directional(mirror)
        .inherit_text_color(inherit_text_color)
        .tint(effective_tint)
        .slots(slots)
        .reduced_motion(reduced_motion);

    match trigger {
        AnimatedIconTrigger::Manual => spec
            .playing(manual_playing)
            .loop_mode(manual_loop_mode)
            .speed(safe_speed)
            .progress(manual_progress)
            .play_seq(manual_play_seq)
            .reduced_motion_frame(rest_frame),
        AnimatedIconTrigger::Loop => spec
            .playing(true)
            .loop_mode(LottieLoopMode::Loop)
            .speed(safe_speed)
            .progress(None)
            .reduced_motion_frame(rest_frame),
        AnimatedIconTrigger::OnPress | AnimatedIconTrigger::OnHover => {
            let (seg_s, seg_e) = action_segment(&asset);
            let spec = spec.loop_mode(LottieLoopMode::Once).reduced_motion_frame(rest_frame);
            if interactive_seq == 0 {
                spec.playing(false)
                    .progress(Some(frame_to_progress(&asset, rest_frame)))
                    .play_seq(0)
            } else {
                spec.playing(true)
                    .speed(abs_speed)
                    .progress(None)
                    .segment(seg_s, seg_e)
                    .play_seq(interactive_seq)
            }
        }
        AnimatedIconTrigger::Active(is_active) => {
            let (transition, seq) = active_tracker.observe(is_active);
            let poster = if is_active { active_frame } else { rest_frame };
            let base = spec
                .loop_mode(LottieLoopMode::Once)
                .play_seq(seq)
                .reduced_motion_frame(poster);
            if reduced_motion || transition.is_none() {
                return base
                    .playing(false)
                    .progress(Some(frame_to_progress(&asset, poster)));
            }
            let (seg_s, seg_e, play_speed) = match transition {
                Some(ActiveTransition::ToActive) => {
                    let (s, e) = select_segment(&asset);
                    (s, e, abs_speed)
                }
                Some(ActiveTransition::ToRest) => {
                    if let Some(m) = asset.marker("deselect").or_else(|| asset.marker("reverse")) {
                        (m.time, m.end_frame(), abs_speed)
                    } else {
                        let (s, e) = select_segment(&asset);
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

fn resolve_source(
    source: &AnimatedIconSource,
    scoped: Option<&Arc<AnimatedIconRegistry>>,
) -> Option<(LottieAsset, AnimatedIconFlags)> {
    match source {
        AnimatedIconSource::Def(def) => Some((def.to_asset(), def.flags())),
        AnimatedIconSource::Asset { asset, flags } => Some((asset.clone(), *flags)),
        AnimatedIconSource::Named(id) => {
            if id.is_empty() {
                return None;
            }
            let resolved = scoped
                .and_then(|reg| reg.resolve(id))
                .or_else(|| AnimatedIconRegistry::global().resolve(id))?;
            Some((resolved.asset, resolved.flags))
        }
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
        let src = icon_copy.get();
        let (asset, flags) = resolve_source(&src, scoped_registry.as_ref())?;
        let theme = use_theme();
        let reduced = reduced_copy.get().unwrap_or_else(use_trait::<ReducedMotion>);
        let mut tracker = active_for_spec.get();
        let spec = build_lottie_spec(
            asset,
            flags,
            trigger_copy.get(),
            mode_copy.get(),
            variant_copy.get(),
            weight_copy.get(),
            tint_copy.get(),
            mirror_copy.get(),
            reduced,
            playing_copy.get(),
            loop_mode_copy.get(),
            progress_copy.get(),
            play_seq_copy.get(),
            speed_copy.get(),
            interactive_seq.get(),
            &mut tracker,
            &theme,
        );
        active_for_spec.set(tracker);
        Some(spec)
    }));

    let label_for_hidden = label_copy;
    let aria = AriaProps::new()
        .role(AriaRole::Image)
        .hidden(Prop::Derived(Box::new(move || {
            label_for_hidden.get().is_none()
        })))
        .label(OptTextProp::Derived(Box::new(move || label_copy.get())));

    let trigger_for_press = trigger_copy;
    let trigger_for_hover = trigger_copy;

    let mut node = LeafNode::new()
        .test_id(test_id)
        .aria(aria)
        .with(lottie_modifier(spec_prop))
        .on_press(move |_| {
            if matches!(trigger_for_press.get(), AnimatedIconTrigger::OnPress) {
                let _ = interactive_seq.try_set(interactive_seq.peek().wrapping_add(1).max(1));
            }
        })
        .on_pointer(InteractionEvent::PointerEnter, move |_| {
            if matches!(trigger_for_hover.get(), AnimatedIconTrigger::OnHover) {
                let _ = interactive_seq.try_set(interactive_seq.peek().wrapping_add(1).max(1));
            }
        })
        .style(move || {
            let theme = use_theme();
            let dim = resolve_icon_px(size_copy.get(), &theme);
            TypedStyle::new()
                .width_px(dim)
                .height_px(dim)
                .flex_shrink(0.0)
                .merge_opt(nv_style_copy.get().as_ref())
        });

    #[cfg(feature = "haptics")]
    {
        let trigger_for_haptic = trigger_copy;
        if let Some(m) = nativeview_haptics::opt_press_haptic_modifier(move || {
            matches!(trigger_for_haptic.get(), AnimatedIconTrigger::OnPress)
                .then_some(nativeview_haptics::PressHaptic::Selection)
        }) {
            node = node.with(m);
        }
    }

    if let Some(cb) = on_complete {
        node = node.on_event::<Lottie>(LottieEvent::Complete, move |_| {
            let _ = cb.try_call(());
        });
    }

    node.with(with)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_tracker_rests_on_mount_and_increments_only_on_flip() {
        let mut tracker = ActiveTracker::default();
        assert_eq!(tracker.observe(false), (None, 0));
        assert_eq!(tracker.observe(false), (None, 0));
        assert_eq!(tracker.observe(true), (Some(ActiveTransition::ToActive), 1));
        assert_eq!(tracker.observe(true), (Some(ActiveTransition::ToActive), 1));
        assert_eq!(tracker.observe(false), (Some(ActiveTransition::ToRest), 2));
        assert_eq!(tracker.observe(true), (Some(ActiveTransition::ToActive), 3));
    }
}
