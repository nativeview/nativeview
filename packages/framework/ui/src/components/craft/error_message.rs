//! Structured, accessible [`ErrorMessage`] naming *what happened*, *why*, and *next action*.
//!
//! Decouples semantic `field::Root` `aria-describedby` registration from visual exit animations,
//! emits strictly **one** live region with configurable politeness, and separates an unconstrained
//! intrinsic card (measured via `.on_resize` including padding & border) from an outer clipping
//! reveal wrapper so height animation never feeds back into measured size or jumps at completion.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_interop::traits::{ReducedMotion, use_trait};
use nativeview_primitives::craft::{
    ControlCursorRole, ErrorLivePoliteness, ErrorPlacement, use_cursor_policy,
    write_error_announcement,
};
use nativeview_primitives::field::use_field_context;
use nativeview_primitives::is_activation_key;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    AnyView, AriaProps, ModifierFn, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp, View,
    component,
};

use crate::components::interactive::InteractionProps;
use crate::theme::use_theme;

/// Structured field or form error naming *what happened*, *why*, and *next action*, announced via
/// a single `aria-live="polite"` (`role="status"`) or `aria-live="assertive"` (`role="alert"`)
/// region.
///
/// Registers immediately with an enclosing `nativeview_primitives::field::Root` independently of
/// exit animations so cleared errors detach `aria-describedby` immediately.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ErrorMessage(
    /// Plain statement of what happened.
    what: TextProp,
    /// Optional explanation of why it happened.
    #[prop(default)]
    why: OptTextProp,
    /// Optional concrete recovery action copy.
    #[prop(default)]
    next_action: OptTextProp,
    /// Live-region politeness (`Polite` for inline field errors, `Assertive` for submit failures).
    #[prop(default)]
    politeness: Prop<ErrorLivePoliteness>,
    /// Placement beside or below the associated control.
    #[prop(default)]
    placement: Prop<ErrorPlacement>,
    /// Controls visibility; hides completely when `false` (also respects enclosing `field::Root`
    /// `invalid` flag when mounted inside one).
    #[prop(default = true)]
    visible: Prop<bool>,
    /// Optional manual reveal progress (`0.0..=1.0`, default `1.0`) for spring-driven interruptible
    /// measured-height reveal; snaps immediately to `1.0` under OS `ReducedMotion`.
    #[prop(default = 1.0)]
    reveal_progress: Prop<f32>,
    /// Optional element ID wired to an external field's `aria-describedby` when standalone.
    #[prop(default)]
    id: OptTextProp,
    /// Optional interactive recovery callback triggered by clicking or pressing `Enter`/`Space`.
    #[prop(optional, strip_option, into)]
    on_action: Option<Callback<()>>,
    /// Button label when `on_action` is provided (defaults to `"Fix now"`).
    #[prop(default)]
    action_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
) -> impl View {
    let what = what.into_copy();
    let why = why.into_copy();
    let next_action = next_action.into_copy();
    let politeness = politeness.into_copy();
    let placement = placement.into_copy();
    let visible = visible.into_copy();
    let reveal_progress = reveal_progress.into_copy();
    let id = id.into_copy();
    let action_label = action_label.into_copy();
    let test_id = test_id.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();
    let field_ctx = use_field_context();

    let effective_visible = Prop::Derived(Box::new({
        let field_ctx = field_ctx.clone();
        move || visible.get() && field_ctx.as_ref().is_none_or(|c| c.invalid.get())
    }))
    .into_copy();

    let field_error_id = field_ctx.as_ref().map(|c| c.error_id.clone());
    let semantic_registration = Show::new(effective_visible, {
        let field_ctx = field_ctx.clone();
        move || {
            if let Some(c) = field_ctx.as_ref() {
                let _ = c.mount_error_registration();
            }
        }
    });

    let measured_height: LocalSignal<Option<f32>> = LocalSignal::new(None);
    let render_card = move || -> Node {
        let announcement = OptTextProp::Derived(Box::new(move || {
            let mut buf = String::new();
            let w = what.get();
            let reason = why.get();
            let act = next_action.get();
            write_error_announcement(&w, reason.as_deref(), act.as_deref(), &mut buf);
            (!buf.is_empty()).then_some(Cow::Owned(buf))
        }));

        let has_why = Prop::Derived(Box::new(move || {
            why.get().is_some_and(|s| !s.trim().is_empty())
        }));
        let has_action_text = Prop::Derived(Box::new(move || {
            next_action.get().is_some_and(|s| !s.trim().is_empty())
        }));

        let mut body = Node::new()
            .data_slot("error-message-body")
            .style(TypedStyle::col().gap(2.0).flex_1().min_width_px(0.0))
            .child(Text(what).data_slot("error-what").style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.ui.size)
                    .line_height_ratio(theme.typography.ui.line_height)
                    .font_weight(600)
                    .color(theme.status.danger.text)
            }))
            .child(Show::new(has_why, move || {
                Text(TextProp::Derived(Box::new(move || {
                    why.get().unwrap_or(Cow::Borrowed(""))
                })))
                .data_slot("error-why")
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.label.size)
                        .line_height_ratio(theme.typography.label.line_height)
                        .color(theme.text.secondary)
                })
            }))
            .child(Show::new(has_action_text, move || {
                Text(TextProp::Derived(Box::new(move || {
                    next_action.get().unwrap_or(Cow::Borrowed(""))
                })))
                .data_slot("error-next-action")
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.label.size)
                        .line_height_ratio(theme.typography.label.line_height)
                        .font_weight(500)
                        .color(theme.text.primary)
                })
            }));

        if let Some(cb) = on_action {
            let label = TextProp::Derived(Box::new(move || {
                action_label.get().unwrap_or(Cow::Borrowed("Fix now"))
            }));
            body = body.child(
                Node::new()
                    .data_slot("error-action-button")
                    .aria(AriaProps::new().role(AriaRole::Button))
                    .with(InteractionProps::new().focusable(true).tab_index(Some(0)))
                    .style(move || {
                        let theme = use_theme();
                        let cursor = use_cursor_policy().resolve(ControlCursorRole::InPlaceControl);
                        let focus_ring = theme.border.focus;
                        TypedStyle::row()
                            .align(FlexAlign::Center)
                            .margin_top(4.0)
                            .padding_xy(8.0, 4.0)
                            .radius(theme.radius.sm)
                            .border(1.0, theme.status.danger.border)
                            .bg(theme.surface.base)
                            .color(theme.status.danger.text)
                            .font_size(theme.typography.label.size)
                            .font_weight(600)
                            .cursor(cursor)
                            .on_focus_visible_with(|p| {
                                p.outline(2.0, focus_ring).outline_offset(2.0)
                            })
                    })
                    .on_press(move |_| {
                        let _ = cb.try_call(());
                    })
                    .on_key(InteractionEvent::KeyDown, move |cx| {
                        if is_activation_key(cx.event()) {
                            cx.stop_propagation();
                            let _ = cb.try_call(());
                        }
                    })
                    .child(Text(label)),
            );
        }

        let glyph = Node::new()
            .data_slot("error-icon")
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let theme = use_theme();
                let sz = theme.scaled_control_px(18.0);
                TypedStyle::row()
                    .align(FlexAlign::Center)
                    .width_px(sz)
                    .min_height_px(sz)
                    .aspect_ratio(1.0)
                    .radius(sz * 0.5)
                    .flex_shrink(0.0)
                    .bg(theme.status.danger.solid)
                    .color(theme.status.danger.on_solid)
                    .font_size(theme.typography.caption.size)
                    .font_weight(700)
            })
            .child(Text("!"));

        // Unconstrained intrinsic card (includes padding & border) measured via `.on_resize` so
        // animating the outer clipping wrapper never feeds back into measured height.
        let intrinsic_card = Node::new()
            .data_slot("error-message-intrinsic")
            .on_resize(move |ev_cx| {
                let h = ev_cx.event().height();
                if h.is_finite() && h > 0.0 && measured_height.peek() != Some(h) {
                    measured_height.set(Some(h));
                }
            })
            .style(move || {
                let theme = use_theme();
                TypedStyle::row()
                    .align(FlexAlign::FlexStart)
                    .gap(theme.spacing.sm)
                    .width_pct(100.0)
                    .flex_shrink(0.0)
                    .padding_xy(theme.spacing.sm, theme.spacing.xs)
                    .radius(theme.radius.sm)
                    .bg(theme.status.danger.subtle)
                    .border(1.0, theme.status.danger.border)
            })
            .child(glyph)
            .child(body);

        // Outer clipping reveal wrapper: holds ARIA live region, placement margin, opacity,
        // translation, and interpolated `max_height_px` without distorting intrinsic box geometry.
        let mut node = Node::new()
            .test_id(test_id)
            .data_slot("error-message")
            .with(with.call())
            .aria(
                AriaProps::new()
                    .role(move || Some(politeness.get().aria_role()))
                    .live(move || Some(politeness.get().aria_live()))
                    .label(announcement),
            )
            .class(class)
            .style(move || {
                let theme = use_theme();
                let reduced = use_trait::<ReducedMotion>();
                let raw_p = reveal_progress.get();
                let p = if reduced {
                    1.0
                } else if raw_p.is_finite() {
                    raw_p.clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let mut st = TypedStyle::col().width_pct(100.0).opacity(p);
                if !reduced && (1.0 - p).abs() > 1e-4 {
                    st = st.translate(0.0, (1.0 - p) * -4.0).overflow_clip();
                    if let Some(h) = measured_height.get() {
                        st = st.max_height_px((h * p).max(0.0));
                    }
                }
                if placement.get() == ErrorPlacement::Below {
                    st = st.margin_top(theme.spacing.xs);
                } else {
                    st = st.margin_inline_start(theme.spacing.sm);
                }
                st.merge_opt(nv_style.get().as_ref())
            })
            .child(intrinsic_card);

        if let Some(fid) = field_error_id.as_ref() {
            node = node.debug_id(fid.clone());
        } else {
            node = node.debug_id(id);
        }
        node
    };

    let visual: AnyView = {
        #[cfg(feature = "motion")]
        {
            use nativeview_motion::presence::{
                FadeOut, Presence, PresenceMode, SlideInDown, entering_modifier, exiting_modifier,
            };
            AnyView::new(Presence::show(
                PresenceMode::Sync,
                effective_visible,
                move || {
                    let reduced = nativeview_reactive::untrack(use_trait::<ReducedMotion>);
                    let enter = if reduced {
                        SlideInDown::by(0.0)
                            .opacity(1.0)
                            .duration_ms(0)
                            .reduced_motion_instant(true)
                    } else {
                        SlideInDown::by(6.0)
                            .opacity(0.0)
                            .duration_ms(160)
                            .reduced_motion_instant(true)
                    };
                    let exit = if reduced {
                        FadeOut::new().duration_ms(0).reduced_motion_instant(true)
                    } else {
                        FadeOut::new().duration_ms(120).reduced_motion_instant(true)
                    };
                    render_card()
                        .with(entering_modifier(enter))
                        .with(exiting_modifier(exit))
                },
            ))
        }
        #[cfg(not(feature = "motion"))]
        {
            AnyView::new(Show::new(effective_visible, render_card))
        }
    };

    (semantic_registration, visual)
}
