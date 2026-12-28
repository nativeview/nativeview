//! High-craft blur & morph UI components:
//! - [`BlurSwap`] & [`blur_swap_keyed`]: unified 2px blur bridge on hard state swaps (skipped
//!   under reduced motion; overlays departing snapshots out of layout flow via
//!   `nativeview_motion::PresenceMode::PopLayout` when `feature = "motion"` is enabled, and falls
//!   back to immediate [`KeyedRemount`] when `motion` is disabled).
//! - [`ProgressiveBlurEdge`]: stacked masked backdrop-blur bands at sticky edges separating static
//!   band geometry/mask stops from dynamic fast-lane `.opacity(...)` velocity attenuation (strictly
//!   0 allocations on steady-state velocity ticks, no double-halving under reduced motion).
//! - [`ButtonToInputMorph`], [`use_morph_input_focus`], & [`use_morph_input_inert`]: morphing
//!   trigger button → inline input with editable-child focus transfer, immediate closing
//!   inertness, trigger focus restoration on close, `Escape` collapse, and complete reduced-motion
//!   pose snapping even without an explicit `config` prop.

use std::borrow::Cow;
use std::cell::RefCell;
use std::hash::Hash;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_interop::traits::{ReducedMotion, use_trait};
use nativeview_primitives::craft::{
    BlurEdgeSide, BlurSwapSample, ButtonToInputConfig, ControlCursorRole,
    MAX_PROGRESSIVE_BLUR_BANDS, MorphFrame, MorphPhase, ProgressiveBlurConfig,
    ProgressiveBlurLayout, compute_progressive_blur_bands, progressive_blur_velocity_scale,
    use_cursor_policy,
};
use nativeview_primitives::{is_activation_key, use_instance_id};
use nativeview_reactive::{
    Callback, CopyProp, LocalSignal, create_effect, provide_context, try_use_context, untrack,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::StylePatchExt;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{AriaRole, AriaTriState, Display};
#[cfg(not(feature = "motion"))]
use nativeview_view::KeyedRemount;
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, IntoProp, ModifierFn, ModifierList, Node, OptProp, OptTextProp,
    Prop, Show, Text, TextProp, View, component,
};

use crate::components::interactive::InteractionProps;
use crate::theme::use_theme;

/// Typed keyed blur-swap container: retains each departing snapshot bound to its key while
/// overlaying it out of flow (`PresenceMode::PopLayout`) with a 2px blur crossfade under
/// `feature = "motion"`, and performs immediate keyed replacement via [`KeyedRemount`] when
/// `motion` is disabled.
pub fn blur_swap_keyed<K, M, S, V>(
    key: impl IntoProp<K, M>,
    sample: impl IntoProp<BlurSwapSample, S>,
    render: impl Fn(&K) -> V + 'static,
) -> impl View
where
    K: Eq + Hash + Clone + 'static,
    V: View + 'static,
{
    let key = key.into_prop().into_copy();
    let sample = sample.into_prop().into_copy();

    let wrap_layer = move |k: &K| {
        Node::new()
            .data_slot("blur-swap-layer")
            .style(move || {
                let reduced = use_trait::<ReducedMotion>();
                let s = if reduced {
                    BlurSwapSample::REST
                } else {
                    sample.get()
                };
                let mut st = TypedStyle::new().opacity(s.opacity).scale(s.scale);
                if s.blur_px > 0.01 {
                    st = st.blur(s.blur_px);
                }
                st
            })
            .child(render(k))
    };

    #[cfg(feature = "motion")]
    {
        use nativeview_motion::presence::{
            FadeIn, FadeOut, Presence, PresenceMode, entering_modifier, exiting_modifier,
        };
        let inner = Presence::match_key(PresenceMode::PopLayout, key, move |k| {
            let reduced = untrack(use_trait::<ReducedMotion>);
            let enter = if reduced {
                FadeIn::new().duration_ms(0).reduced_motion_instant(true)
            } else {
                FadeIn::new()
                    .blur(2.0)
                    .duration_ms(140)
                    .reduced_motion_instant(true)
            };
            let exit = if reduced {
                FadeOut::new().duration_ms(0).reduced_motion_instant(true)
            } else {
                FadeOut::new()
                    .blur(2.0)
                    .duration_ms(140)
                    .reduced_motion_instant(true)
            };
            wrap_layer(k)
                .with(entering_modifier(enter))
                .with(exiting_modifier(exit))
        });
        AnyView::new(
            Node::new()
                .data_slot("blur-swap")
                .style(TypedStyle::new().position_relative())
                .child(inner),
        )
    }

    #[cfg(not(feature = "motion"))]
    AnyView::new(
        Node::new()
            .data_slot("blur-swap")
            .style(TypedStyle::new().position_relative())
            .child(KeyedRemount::new(key, wrap_layer)),
    )
}

/// Wraps unkeyed `children` in a 2px blur-bridge container driven by [`BlurSwapSample`],
/// automatically suppressing blur and scale dips whenever OS `ReducedMotion` is active.
///
/// For keyed snapshot transitions with overlapping out-of-flow exits, use [`blur_swap_keyed`]
/// directly so every departing layer binds immutably to its key-bound renderer (never discarding
/// children or mutating an exiting snapshot from an incoming signal).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn BlurSwap(
    /// Current blur-bridge sample (from [`nativeview_primitives::craft::BlurSwapState`]).
    #[prop(default = BlurSwapSample::REST)]
    sample: Prop<BlurSwapSample>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
    /// Unkeyed content receiving the blur-bridge pulse.
    children: ChildrenFn,
) -> impl View {
    let sample = sample.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .data_slot("blur-swap")
        .with(with.call())
        .class(class)
        .style(move || {
            TypedStyle::new()
                .position_relative()
                .merge_opt(nv_style.get().as_ref())
        })
        .child(
            Node::new()
                .data_slot("blur-swap-layer")
                .style(move || {
                    let reduced = use_trait::<ReducedMotion>();
                    let s = if reduced {
                        BlurSwapSample::REST
                    } else {
                        sample.get()
                    };
                    let mut st = TypedStyle::new().opacity(s.opacity).scale(s.scale);
                    if s.blur_px > 0.01 {
                        st = st.blur(s.blur_px);
                    }
                    st
                })
                .child(children.call()),
        )
}

#[inline]
fn apply_edge_box(st: TypedStyle, side: BlurEdgeSide, depth: f32) -> TypedStyle {
    match side {
        BlurEdgeSide::Top => st
            .inset_top_px(0.0)
            .inset_left_px(0.0)
            .inset_right_px(0.0)
            .height_px(depth),
        BlurEdgeSide::Bottom => st
            .inset_bottom_px(0.0)
            .inset_left_px(0.0)
            .inset_right_px(0.0)
            .height_px(depth),
        BlurEdgeSide::Left => st
            .inset_top_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left_px(0.0)
            .width_px(depth),
        BlurEdgeSide::Right => st
            .inset_top_px(0.0)
            .inset_bottom_px(0.0)
            .inset_right_px(0.0)
            .width_px(depth),
    }
}

#[derive(Clone)]
struct CachedMaskStops {
    key: (u32, u32),
    stops: Arc<[GradientStop]>,
}

/// Stacked masked progressive backdrop-blur bands pinned to a sticky scroll edge (`Top`, `Bottom`,
/// `Left`, `Right`).
///
/// Static band geometry and cached mask stops depend only on `config` + `ReducedMotion` (using a
/// single calm half-blur band at opacity `1.0` under reduced motion — never double-halved), while
/// fast-scroll attenuation drives ONLY the inline `Visual::opacity` fast lane (**0 allocations**
/// on steady-state velocity ticks).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ProgressiveBlurEdge(
    /// Progressive blur geometry and fast-scroll attenuation configuration.
    #[prop(default)]
    config: Prop<ProgressiveBlurConfig>,
    /// Live scroll velocity in logical pixels per second (triggers fast-scroll attenuation).
    #[prop(default = 0.0)]
    scroll_velocity_px_s: Prop<f32>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let config = config.into_copy();
    let scroll_velocity_px_s = scroll_velocity_px_s.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();

    let initial_base =
        untrack(|| compute_progressive_blur_bands(config.get(), 0.0, use_trait::<ReducedMotion>()));
    let base_layout: LocalSignal<ProgressiveBlurLayout> = LocalSignal::new(initial_base);
    create_effect(move || {
        let next = compute_progressive_blur_bands(config.get(), 0.0, use_trait::<ReducedMotion>());
        if base_layout.peek() != next {
            base_layout.set(next);
        }
    });

    let velocity_scale = move || {
        progressive_blur_velocity_scale(
            config.get(),
            scroll_velocity_px_s.get(),
            use_trait::<ReducedMotion>(),
        )
    };

    let mut band_nodes: Vec<AnyView> = Vec::with_capacity(MAX_PROGRESSIVE_BLUR_BANDS);
    for band_idx in 0..MAX_PROGRESSIVE_BLUR_BANDS {
        let cached_stops: Rc<RefCell<Option<CachedMaskStops>>> = Rc::new(RefCell::new(None));
        band_nodes.push(AnyView::new(
            Node::new()
                .data_slot("progressive-blur-band")
                .aria(AriaProps::new().hidden(true))
                .style(move || {
                    let cfg = config.get();
                    let layout = base_layout.get();
                    let Some(band) = layout.as_slice().get(band_idx) else {
                        return TypedStyle::new()
                            .display(Display::None)
                            .position_absolute()
                            .pointer_events_none();
                    };
                    let depth = cfg.depth_px.max(0.0) * band.depth_fraction;
                    let key = (
                        band.mask_opaque_end.to_bits(),
                        band.mask_transparent_end.to_bits(),
                    );
                    let stops = {
                        let mut slot = cached_stops.borrow_mut();
                        if let Some(existing) = slot.as_ref()
                            && existing.key == key
                        {
                            Arc::clone(&existing.stops)
                        } else {
                            let fresh: Arc<[GradientStop]> = Arc::from([
                                GradientStop::new(0.0, ColorRgba::BLACK),
                                GradientStop::new(band.mask_opaque_end, ColorRgba::BLACK),
                                GradientStop::new(
                                    band.mask_transparent_end,
                                    ColorRgba::TRANSPARENT,
                                ),
                            ]);
                            *slot = Some(CachedMaskStops {
                                key,
                                stops: Arc::clone(&fresh),
                            });
                            fresh
                        }
                    };
                    let st = TypedStyle::new()
                        .position_absolute()
                        .pointer_events_none()
                        .backdrop_blur(band.blur_px)
                        .mask_linear(band.angle_deg, stops);
                    apply_edge_box(st, cfg.side, depth)
                }),
        ));
    }

    Node::new()
        .test_id(test_id)
        .data_slot("progressive-blur-edge")
        .aria(AriaProps::new().hidden(true))
        .with(with)
        .class(class)
        .style(move || {
            let cfg = config.get();
            let depth = cfg.depth_px.max(0.0);
            let st = TypedStyle::new()
                .position_absolute()
                .pointer_events_none()
                .overflow_clip();
            apply_edge_box(st, cfg.side, depth).merge_opt(nv_style.get().as_ref())
        })
        .opacity(velocity_scale)
        .child(band_nodes)
}

#[derive(Clone, Copy)]
struct MorphInputFocusContext {
    should_focus: CopyProp<bool>,
    inert: CopyProp<bool>,
}

/// Returns a reactive `bool` indicating whether an editable input rendered inside
/// [`ButtonToInputMorph`] should take autofocus (`false` immediately on collapse).
#[inline]
pub fn use_morph_input_focus() -> Prop<bool> {
    match try_use_context::<MorphInputFocusContext>() {
        Some(ctx) => Prop::Derived(Box::new(move || ctx.should_focus.get())),
        None => Prop::Static(false),
    }
}

/// Returns a reactive `bool` that becomes `true` immediately when [`ButtonToInputMorph`] begins
/// collapsing or is collapsed, so editable descendants disable themselves and drop out of tab
/// order during exit.
#[inline]
pub fn use_morph_input_inert() -> Prop<bool> {
    match try_use_context::<MorphInputFocusContext>() {
        Some(ctx) => Prop::Derived(Box::new(move || ctx.inert.get())),
        None => Prop::Static(false),
    }
}

/// Morphs a compact trigger button (`trigger_label`) smoothly into an inline `input` view using
/// [`MorphFrame`] geometry, focusing the editable input via [`use_morph_input_focus`], marking
/// closing descendants inert via [`use_morph_input_inert`], restoring trigger focus on close,
/// collapsing on `Escape`, and snapping complete endpoint geometry under OS `ReducedMotion` even
/// when `config` is omitted.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ButtonToInputMorph(
    /// Label displayed on the collapsed trigger button (e.g. `"Search"`, `"New note"`).
    trigger_label: TextProp,
    /// Current interpolated [`MorphFrame`] from [`nativeview_primitives::craft::ButtonToInputState`].
    frame: Prop<MorphFrame>,
    /// Optional [`ButtonToInputConfig`] overriding endpoint geometry under `ReducedMotion`.
    #[prop(default)]
    config: OptProp<ButtonToInputConfig>,
    /// Callback invoked when the user activates the collapsed trigger button.
    #[prop(optional, strip_option, into)]
    on_open: Option<Callback<()>>,
    /// Callback invoked when the user presses `Escape` while expanded.
    #[prop(optional, strip_option, into)]
    on_close: Option<Callback<()>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    /// Inline editable input content rendered once expanding/expanded.
    input: ChildrenFn,
) -> impl View {
    let trigger_label = trigger_label.into_copy();
    let frame = frame.into_copy();
    let config = config.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();

    let tid_str = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-btn-morph", tid_str.as_deref());
    let input_id = format!("{base_id}-input");
    let input_id_ctrl = input_id.clone();

    let resolved_frame = move || {
        let f = frame.get();
        if use_trait::<ReducedMotion>() {
            f.snapped_for_reduced_motion(config.get())
        } else {
            f
        }
    };

    let initial_open = untrack(|| {
        matches!(
            resolved_frame().phase,
            MorphPhase::Expanding | MorphPhase::Expanded
        )
    });
    let was_open: LocalSignal<bool> = LocalSignal::new(initial_open);
    let restore_trigger_focus: LocalSignal<bool> = LocalSignal::new(false);
    create_effect(move || {
        let phase = resolved_frame().phase;
        let is_open = matches!(phase, MorphPhase::Expanding | MorphPhase::Expanded);
        if is_open {
            if !was_open.peek() {
                was_open.set(true);
            }
            if restore_trigger_focus.peek() {
                restore_trigger_focus.set(false);
            }
        } else if phase == MorphPhase::Collapsed && was_open.peek() {
            was_open.set(false);
            restore_trigger_focus.set(true);
        }
    });

    let show_button = Prop::Derived(Box::new(move || resolved_frame().button_opacity > 0.01));
    let show_input = Prop::Derived(Box::new(move || {
        let f = resolved_frame();
        f.input_opacity > 0.01 || matches!(f.phase, MorphPhase::Expanding | MorphPhase::Expanded)
    }));

    let trigger_view = Show::new(show_button, move || {
        let ctrl_id = input_id_ctrl.clone();
        Node::new()
            .data_slot("button-to-input-trigger")
            .with(
                InteractionProps::new()
                    .disabled(move || resolved_frame().phase != MorphPhase::Collapsed)
                    .focusable(move || resolved_frame().phase == MorphPhase::Collapsed)
                    .autofocus(move || {
                        restore_trigger_focus.get()
                            && resolved_frame().phase == MorphPhase::Collapsed
                    })
                    .tab_index(move || {
                        Some(if resolved_frame().phase == MorphPhase::Collapsed {
                            0i16
                        } else {
                            -1i16
                        })
                    }),
            )
            .aria(
                AriaProps::new()
                    .role(AriaRole::Button)
                    .hidden(move || resolved_frame().phase != MorphPhase::Collapsed)
                    .expanded(move || {
                        let open = matches!(
                            resolved_frame().phase,
                            MorphPhase::Expanding | MorphPhase::Expanded
                        );
                        Some(if open {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    })
                    .controls(ctrl_id),
            )
            .style(move || {
                let theme = use_theme();
                let f = resolved_frame();
                let cursor = use_cursor_policy().resolve(ControlCursorRole::InPlaceControl);
                let focus_ring = theme.border.focus;
                let mut st = TypedStyle::row()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_bottom_px(0.0)
                    .inset_left_px(0.0)
                    .inset_right_px(0.0)
                    .align(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .opacity(f.button_opacity)
                    .color(theme.text.primary)
                    .font_size(theme.typography.ui.size)
                    .font_weight(500)
                    .cursor(cursor)
                    .on_focus_visible_with(|p| p.outline(2.0, focus_ring).outline_offset(2.0));
                if f.phase != MorphPhase::Collapsed {
                    st = st.pointer_events_none();
                }
                if f.blur_px > 0.01 {
                    st = st.blur(f.blur_px);
                }
                st
            })
            .on_focus(move |_| {
                if restore_trigger_focus.peek() {
                    restore_trigger_focus.set(false);
                }
            })
            .on_press(move |_| {
                if let Some(cb) = on_open {
                    let _ = cb.try_call(());
                }
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if is_activation_key(cx.event())
                    && let Some(cb) = on_open
                {
                    cx.stop_propagation();
                    let _ = cb.try_call(());
                }
            })
            .child(Text(trigger_label))
    });

    let input_focus_prop =
        Prop::Derived(Box::new(move || resolved_frame().focus_input)).into_copy();
    let input_inert_prop = Prop::Derived(Box::new(move || {
        matches!(
            resolved_frame().phase,
            MorphPhase::Collapsed | MorphPhase::Collapsing
        )
    }))
    .into_copy();
    let input_view = Show::new(show_input, move || {
        provide_context(MorphInputFocusContext {
            should_focus: input_focus_prop,
            inert: input_inert_prop,
        });
        let input = input.clone();
        let iid = input_id.clone();
        Node::new()
            .debug_id(iid)
            .data_slot("button-to-input-field")
            .with(InteractionProps::new().disabled(move || input_inert_prop.get()))
            .aria(AriaProps::new().hidden(move || input_inert_prop.get()))
            .style(move || {
                let f = resolved_frame();
                let mut st = TypedStyle::row()
                    .align(FlexAlign::Center)
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .opacity(f.input_opacity);
                if input_inert_prop.get() {
                    st = st.pointer_events_none();
                }
                if f.blur_px > 0.01 {
                    st = st.blur(f.blur_px);
                }
                st
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if cx.event().key() == "Escape"
                    && !cx.event().is_composing()
                    && let Some(cb) = on_close
                {
                    cx.stop_propagation();
                    let _ = cb.try_call(());
                }
            })
            .child(input.call())
    });

    Node::new()
        .test_id(base_id)
        .data_slot("button-to-input-morph")
        .with(with)
        .class(class)
        .style(move || {
            let theme = use_theme();
            let f = resolved_frame();
            let mut st = TypedStyle::row()
                .position_relative()
                .align(FlexAlign::Center)
                .width_px(f.width_px)
                .radius(theme.radius.md)
                .bg(theme.surface.sunken)
                .border(1.0, theme.border.default)
                .overflow_clip();
            if f.height_px.is_finite() && f.height_px > 0.0 {
                st = st.height_px(f.height_px);
            }
            st.merge_opt(nv_style.get().as_ref())
        })
        .child(trigger_view)
        .child(input_view)
}
