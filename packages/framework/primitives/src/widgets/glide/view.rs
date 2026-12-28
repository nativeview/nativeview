//! Compound reactive primitives (`glide::{Scope, Target, Indicator}`) backed by engine
//! `anchor-fill` geometry glides.

use std::borrow::Cow;
use std::cell::Cell;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Callback, LocalSignal, create_effect, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::Isolation;
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View, component,
    use_controlled_signal, use_style_env,
};

use super::context::{GlideGroupContext, glide_target_mod};
use super::state::{
    DEFAULT_GLIDE_FADE_MS, DEFAULT_GLIDE_LEAVE_GRACE_MS, DEFAULT_GLIDE_WARM_WINDOW_MS, GlideFit,
    GlideMotion, GlidePhase, GlideSource, GlideTrackState, GlideTransitionKind,
};

#[inline]
fn slot_or_default(slot: OptTextProp, fallback: &'static str) -> OptTextProp {
    match slot {
        OptTextProp::Static(None) => OptTextProp::Static(Some(Cow::Borrowed(fallback))),
        other => other,
    }
}

/// Isolated anchor coordinate scope (`anchor-scope: all`, `position: relative`,
/// `isolation: isolate`) coordinating [`Target`]s and [`Indicator`]s.
///
/// Works identically for vertical sidebars, horizontal or vertical tab bars, menus, segmented
/// controls, toolbars, nested collapsible trees, and 2D grids.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Scope(
    #[prop(default)] active: OptTextProp,
    #[prop(optional, strip_option, into)] default_active: Option<String>,
    #[prop(optional, strip_option, into)] on_active_change: Option<Callback<Option<String>>>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = DEFAULT_GLIDE_WARM_WINDOW_MS)] warm_window_ms: u32,
    #[prop(default = DEFAULT_GLIDE_LEAVE_GRACE_MS)] leave_grace_ms: u32,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let controlled = match active {
        OptTextProp::Static(None) => OptProp::Static(None),
        OptTextProp::Static(Some(s)) => {
            let owned = s.into_owned();
            OptProp::Static(Some((!owned.is_empty()).then_some(owned)))
        }
        reactive => {
            let copy = reactive.into_copy();
            OptProp::Derived(Box::new(move || {
                Some(copy.get().map(Cow::into_owned).filter(|s| !s.is_empty()))
            }))
        }
    };
    let active_sig = use_controlled_signal(controlled, default_active, on_active_change);
    let ctx = GlideGroupContext::provide(
        active_sig,
        direction.into_copy(),
        warm_window_ms,
        leave_grace_ms,
    );
    let nv_copy = nv_style.into_copy();

    let ctx_leave = ctx;
    Node::new()
        .debug_id(id)
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "glide-scope"))
        .anchor_scope_all()
        .class(class)
        .style(move || {
            TypedStyle::new()
                .position_relative()
                .isolation(Isolation::Isolate)
                .merge_opt(nv_copy.get().as_ref())
        })
        .on_pointer(InteractionEvent::PointerLeave, move |cx| {
            ctx_leave.leave_scope(cx.event().pointer_type());
        })
        .with(with)
        .child(children)
}

/// Wrapper component registering its node as a named anchor target inside the enclosing [`Scope`].
///
/// For zero extra wrapper nodes on existing components (`Pressable`, `TabTrigger`, `SidebarItem`),
/// attach [`super::glide_target_mod`] directly via `.with(...)`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Target(
    #[prop(into)] value: String,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut mods = glide_target_mod(value, disabled);
    mods.extend_list(with);

    Node::new()
        .debug_id(id)
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "glide-target"))
        .class(class)
        .style(move || {
            TypedStyle::new()
                .position_relative()
                .z_index(1)
                .merge_opt(nv_copy.get().as_ref())
        })
        .with(mods)
        .child(children)
}

fn apply_glide_motion(style: TypedStyle, motion: GlideMotion) -> TypedStyle {
    match motion {
        GlideMotion::Snappy => style.transition_all().spring_snappy(),
        GlideMotion::Gentle => style.transition_all().spring_gentle(),
        GlideMotion::Bouncy => style.transition_all().spring_bouncy(),
        GlideMotion::EaseOut { duration_ms } => {
            style.transition_all().duration_ms(duration_ms).ease_out()
        }
        GlideMotion::Linear { duration_ms } => style
            .transition_all()
            .duration_ms(duration_ms)
            .ease_linear(),
        GlideMotion::Instant => style.transition_none(),
    }
}

/// Single-node anchored gliding indicator (`position: absolute; pointer-events: none`) tracking
/// either a [`GlideSource`] channel from the enclosing [`Scope`] or an explicit `target` key.
///
/// Paints its background, border, radius, and shadow directly on the anchored node so size morphs
/// (`width` / `height` across variable-size items, indented nested children, or 2D grid tiles)
/// interpolate smoothly on Web, Skia, Apple, Android, Flutter, C++, and TUI with zero relayout.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Indicator(
    #[prop(default)] source: GlideSource,
    #[prop(default)] target: OptTextProp,
    #[prop(default)] fit: Prop<GlideFit>,
    #[prop(default)] motion: Prop<GlideMotion>,
    #[prop(default = DEFAULT_GLIDE_FADE_MS)] fade_ms: u32,
    #[prop(optional, strip_option)] warm_window_ms: Option<u32>,
    #[prop(default = 0)] z_index: i32,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let ctx = GlideGroupContext::try_use();
    let has_explicit_target = !matches!(target, OptTextProp::Static(None));
    let target_copy = target.into_copy();
    let fit_copy = fit.into_copy();
    let motion_copy = motion.into_copy();
    let nv_copy = nv_style.into_copy();
    let resolved_warm = warm_window_ms
        .or_else(|| ctx.as_ref().map(GlideGroupContext::warm_window_ms))
        .unwrap_or(DEFAULT_GLIDE_WARM_WINDOW_MS);

    let resolve_desired = {
        let ctx = ctx.clone();
        move || -> Option<String> {
            if has_explicit_target {
                target_copy
                    .get()
                    .map(Cow::into_owned)
                    .filter(|s| !s.is_empty())
            } else {
                ctx.as_ref().and_then(|g| g.resolve_source(source))
            }
        }
    };

    let initial_target = untrack(&resolve_desired);
    let track = LocalSignal::new(
        GlideTrackState::new()
            .with_warm_window_ms(resolved_warm)
            .with_initial(initial_target.as_deref()),
    );

    let last_mount_rev = Cell::new(ctx.as_ref().map_or(0, |g| untrack(|| g.mount_rev.get())));
    let ctx_eff = ctx.clone();
    create_effect(move || {
        let desired = resolve_desired();
        let reduced = use_style_env().reduced_motion;
        let mount_bumped = if let Some(ref g) = ctx_eff {
            let rev = g.mount_rev.get();
            let prev = last_mount_rev.replace(rev);
            rev != prev
        } else {
            false
        };

        if mount_bumped && let Some(ref g) = ctx_eff {
            let must_hide = match desired.as_deref() {
                None => track
                    .with_untracked(|st| st.anchor_key().is_some_and(|k| !g.is_target_mounted(k))),
                Some(key) => !g.is_target_mounted(key),
            };
            if must_hide {
                let already_hidden = track.with_untracked(|st| {
                    st.phase() == GlidePhase::Hidden && st.anchor_key().is_none()
                });
                if !already_hidden {
                    track.with_mut(GlideTrackState::force_hide);
                }
                return;
            }
        }

        if track.with_untracked(|st| st.is_noop_update(desired.as_deref())) {
            return;
        }
        let now = nativeview_timer::now_ms();
        track.with_mut(|st| {
            let _ = st.update(desired.as_deref(), now, reduced);
        });
    });

    let anchor_target = OptTextProp::Derived(Box::new(move || {
        track.with(|st| st.anchor_name().map(|s| Cow::Owned(s.to_owned())))
    }));

    let is_rtl_fn = {
        let ctx = ctx.clone();
        move || {
            ctx.as_ref()
                .map_or_else(|| use_style_env().is_rtl, GlideGroupContext::is_rtl)
        }
    };

    let anchor_placement = Prop::Derived(Box::new({
        let is_rtl_fn = is_rtl_fn.clone();
        move || fit_copy.get().anchor_placement(is_rtl_fn())
    }));

    let anchor_offset = Prop::Derived(Box::new({
        let is_rtl_fn = is_rtl_fn.clone();
        move || fit_copy.get().anchor_offset_px(is_rtl_fn())
    }));

    let anchor_fill = Prop::Derived(Box::new(move || fit_copy.get().size_match()));

    Node::new()
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "glide-indicator"))
        .aria(AriaProps::new().hidden(true))
        .anchor_target(anchor_target)
        .anchor_placement(anchor_placement)
        .anchor_offset(anchor_offset)
        .anchor_fill(anchor_fill)
        .class(class)
        .style(move || {
            let env = use_style_env();
            let rtl = is_rtl_fn();
            let cur_fit = fit_copy.get();
            let cur_motion = motion_copy.get();
            let (visible, transition) = track.with(|st| {
                let snap = st.snapshot(env.reduced_motion);
                (snap.visible, snap.transition)
            });

            let mut s = TypedStyle::new()
                .position_absolute()
                .pointer_events_none()
                .z_index(z_index)
                .opacity(if visible { 1.0 } else { 0.0 });

            if let Some(w) = cur_fit.fixed_width_px() {
                s = s.width_px(w);
            }
            if let Some(h) = cur_fit.fixed_height_px() {
                s = s.height_px(h);
            }

            s = if cur_motion == GlideMotion::Instant {
                s.transition_none()
            } else {
                match transition {
                    GlideTransitionKind::None => s.transition_none(),
                    GlideTransitionKind::FadeOnly => {
                        // Adjacent edge-bar fits (`BottomBar`, `TrailingBar` LTR, `LeadingBar` RTL)
                        // include `Inset` via `transition_all` during `FadeOnly` (`Snapped` cold
                        // appear and `Exiting` in-place fade-out, where the anchor stays unchanged)
                        // so Web `MotionWebSystem` keeps explicit `anchor()` inset coordinates
                        // active across Click 1 and warm re-entry without ever jumping from `auto`.
                        if cur_fit.uses_adjacent_placement(rtl) {
                            s.transition_all().duration_ms(fade_ms).ease_out()
                        } else {
                            s.transition_opacity().duration_ms(fade_ms).ease_out()
                        }
                    }
                    GlideTransitionKind::GlideAndFade => apply_glide_motion(s, cur_motion),
                }
            };

            s.merge_opt(nv_copy.get().as_ref())
        })
        .with(with)
}
