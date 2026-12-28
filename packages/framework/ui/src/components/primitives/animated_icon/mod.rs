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

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_interop::traits::{ReducedMotion, use_trait};
use nativeview_lottie::{Lottie, LottieEvent, LottieLoopMode, lottie_modifier};
use nativeview_reactive::{Callback, LocalSignal, try_use_context, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    AriaProps, LeafNode, ModifierList, OptProp, OptTextProp, Prop, View, component,
};

#[doc(hidden)]
pub mod spec;

pub use self::spec::{
    AnimatedIconDef, AnimatedIconFlags, AnimatedIconPack, AnimatedIconRegistry, AnimatedIconSource,
    AnimatedIconTrigger, IconRenderingMode, IconStyleVariant, OwnedAnimatedIconPack,
    ResolvedAnimatedIcon, StaticAnimatedIconPack, compile_icon_slots,
    provide_animated_icon_registry,
};
use self::spec::{ActiveTracker, SpecInputs, build_lottie_spec, resolve_source};
pub use crate::IconSize;
use crate::theme::{Theme, use_theme};

#[inline]
fn resolve_icon_px(size: IconSize, theme: &Theme) -> f32 {
    size.resolved_px(theme)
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
        let reduced = reduced_copy
            .get()
            .unwrap_or_else(use_trait::<ReducedMotion>);
        let mut tracker = active_for_spec.get();
        let spec = build_lottie_spec(
            SpecInputs {
                asset,
                flags,
                trigger: trigger_copy.get(),
                rendering_mode: mode_copy.get(),
                style_variant: variant_copy.get(),
                weight: weight_copy.get(),
                tint: tint_copy.get(),
                mirror_override: mirror_copy.get(),
                reduced_motion: reduced,
                manual_playing: playing_copy.get(),
                manual_loop_mode: loop_mode_copy.get(),
                manual_progress: progress_copy.get(),
                manual_play_seq: play_seq_copy.get(),
                speed: speed_copy.get(),
                interactive_seq: interactive_seq.get(),
                theme: &theme,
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
            TypedStyle::new()
                .width_px(dim)
                .min_height_px(dim)
                .aspect_ratio(1.0)
                .flex_shrink(0.0)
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
        node = node.on_event::<Lottie>(LottieEvent::Complete, move |_| {
            let _ = cb.try_call(());
        });
    }

    node.with(with)
}

#[cfg(test)]
mod tests;
