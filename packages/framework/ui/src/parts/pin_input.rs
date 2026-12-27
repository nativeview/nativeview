//! Public types, grouping utilities, and `nv add`-safe motion/view helpers for [`crate::PinInput`]
//! (and its `OtpInput` alias).
//!
//! Keeping optional `motion` and `icons` feature gates encapsulated inside [`crate::parts`] lets
//! `components/inputs/pin_input/mod.rs` stay completely free of `#[cfg(feature = ...)]` branches
//! and internal imports, ensuring both library usage and `nv add pin_input` copy-in components
//! compile cleanly under every feature combination.

#[cfg(all(feature = "text-input", feature = "motion"))]
use core::cell::Cell;

#[cfg(feature = "text-input")]
use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
#[cfg(all(feature = "text-input", feature = "motion"))]
use nativeview_motion::projection::LayoutGroup;
#[cfg(all(feature = "text-input", feature = "motion"))]
use nativeview_motion::{
    transition_modifier, AnimationSpec, Animations, EasingCurve, EnterExitPreset, KeyframeStep,
    MotionPose, NodeMotionExt, Presence, PresenceMode, ReducedMotionBehavior,
    ReducedMotionSharedMode, SharedElementConfig, SharedLayer, SpringSpec, TransitionProperty,
    TransitionSpec,
};
#[cfg(feature = "text-input")]
use nativeview_primitives::pin_input::{use_pin_input, use_pin_input_slot};
#[cfg(all(feature = "text-input", feature = "motion"))]
use nativeview_reactive::untrack;
#[cfg(feature = "text-input")]
use nativeview_style::TypedStyle;
#[cfg(feature = "text-input")]
use nativeview_tables::tables::AlignSelf;
#[cfg(all(feature = "text-input", feature = "motion"))]
use nativeview_tables::transform::Transform2D;
#[cfg(all(feature = "text-input", feature = "motion"))]
use nativeview_view::use_style_env;
#[cfg(all(feature = "text-input", feature = "icons"))]
use nativeview_view::OptProp;
#[cfg(feature = "text-input")]
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, Prop, Text, View,
};

#[cfg(feature = "text-input")]
use crate::theme::use_theme;

#[cfg(feature = "text-input")]
pub use nativeview_primitives::pin_input::PinInputStatus;

/// Visual presentation style for [`crate::PinInput`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PinInputVariant {
    /// Individual rounded cells per character slot.
    #[default]
    Boxes,
    /// Contiguous rounded pill groups (e.g. `[ 0 0 0 ]  [ 0 0 0 ]`) with a gliding group focus ring.
    GroupedPills,
}

/// Visual size scale for [`crate::PinInput`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PinInputSize {
    /// Compact control sizing.
    Sm,
    /// Standard control sizing.
    #[default]
    Md,
    /// Prominent verification-screen sizing.
    Lg,
}

/// Grouping strategy partitioning PIN / OTP slots into visual clusters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PinInputGroupSpec {
    /// Single ungrouped row (one group `0..length` for `GroupedPills`, or individual boxes for `Boxes`).
    #[default]
    None,
    /// Evenly sized groups of `size` slots (e.g. `Uniform(3)` on 6 slots -> `0..3`, `3..6`).
    Uniform(usize),
    /// Explicit per-group slot counts (e.g. `&[3, 3]` or `&[2, 2, 2]`), clamped to `length`.
    Custom(&'static [usize]),
}

impl PinInputGroupSpec {
    /// Resolves this grouping strategy into contiguous half-open `(start, end)` slot ranges
    /// covering `0..length`.
    ///
    /// Returns an empty `Vec` when `length == 0`, treats `Uniform(0)` safely as a single
    /// `(0, length)` range, skips zero-sized `Custom` entries, clamps oversized counts to
    /// `length`, and appends any trailing uncovered slots so no slot is ever dropped.
    #[must_use]
    pub fn resolve_ranges(self, length: usize) -> Vec<(usize, usize)> {
        if length == 0 {
            return Vec::new();
        }
        match self {
            Self::None => vec![(0, length)],
            Self::Uniform(size) => {
                if size == 0 {
                    return vec![(0, length)];
                }
                let mut out = Vec::with_capacity(length.div_ceil(size));
                let mut start = 0usize;
                while start < length {
                    let end = start.saturating_add(size).min(length);
                    out.push((start, end));
                    start = end;
                }
                out
            }
            Self::Custom(counts) => {
                let mut out = Vec::with_capacity(counts.len().max(1));
                let mut start = 0usize;
                for &count in counts {
                    if start >= length {
                        break;
                    }
                    if count == 0 {
                        continue;
                    }
                    let end = start.saturating_add(count).min(length);
                    out.push((start, end));
                    start = end;
                }
                if start < length {
                    out.push((start, length));
                }
                out
            }
        }
    }
}

#[cfg(all(feature = "text-input", feature = "motion"))]
#[component]
fn PinInputLayoutGroup(scope_id: String, children: AnyView) -> impl View {
    LayoutGroup::provide(&scope_id);
    children
}

/// Wraps `children` in a scoped `LayoutGroup` (`scope_id`) when the `motion` feature is enabled
/// so shared-element focus rings never collide across multiple `PinInput` instances on screen.
#[cfg(feature = "text-input")]
pub fn pin_input_layout_group(scope_id: String, children: AnyView) -> AnyView {
    #[cfg(feature = "motion")]
    {
        AnyView::new(
            PinInputLayoutGroup::builder()
                .scope_id(scope_id)
                .children(children)
                .build(),
        )
    }
    #[cfg(not(feature = "motion"))]
    {
        let _ = scope_id;
        children
    }
}

#[cfg(feature = "text-input")]
#[component]
fn PinInputFocusRing(layout_id: String, ring_style: Prop<TypedStyle>) -> impl View {
    let ring_style = ring_style.into_copy();
    let node = Node::new()
        .data_slot("pin-input-focus-ring")
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let mut base = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .pointer_events_none();
            let resolved = ring_style.get();
            base.merge(&resolved);
            base
        });

    #[cfg(feature = "motion")]
    {
        node.layout()
            .layout_id_with(
                &layout_id,
                SharedElementConfig::new()
                    .layer(SharedLayer::InPlace)
                    .reduced_motion(ReducedMotionSharedMode::CrossFade),
            )
            .layout_spring(SpringSpec::snappy())
    }
    #[cfg(not(feature = "motion"))]
    {
        let _ = layout_id;
        node
    }
}

/// Renders an absolutely positioned `inset: 0`, `pointer-events: none` focus ring styled by
/// `ring_style`, gliding smoothly across active groups/slots via FLIP shared-element projection
/// when the `motion` feature is enabled.
#[cfg(feature = "text-input")]
pub fn pin_input_focus_ring(layout_id: String, ring_style: Prop<TypedStyle>) -> AnyView {
    AnyView::new(
        PinInputFocusRing::builder()
            .layout_id(layout_id)
            .ring_style(ring_style)
            .build(),
    )
}

#[cfg(feature = "text-input")]
#[component]
fn PinInputDigitCell(
    index: usize,
    placeholder_char: char,
    rolling: bool,
    digit_style: Prop<TypedStyle>,
    placeholder_style: Prop<TypedStyle>,
) -> impl View {
    let ctx = use_pin_input();
    let slot = use_pin_input_slot();
    let digit_style = digit_style.into_copy();
    let placeholder_style = placeholder_style.into_copy();

    let cell_char = move || {
        slot.and_then(|s| s.char())
            .or_else(|| ctx.and_then(|c| c.slot(index)))
    };

    let cell_node = Node::new()
        .data_slot("pin-input-digit-cell")
        .style(
            TypedStyle::new()
                .position_relative()
                .flex_grow(1.0)
                .align_self(AlignSelf::Stretch)
                .overflow_clip()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .tabular_nums(),
        );

    #[cfg(feature = "motion")]
    let cell_node = {
        let shimmer_anim = Prop::Derived(Box::new(move || {
            if ctx.is_some_and(|c| c.status() == PinInputStatus::Verifying) {
                Animations::new([AnimationSpec::new(
                    "nv.pin_input.verify_shimmer",
                    920,
                    [
                        KeyframeStep::at(0.0)
                            .opacity(1.0)
                            .easing(EasingCurve::EaseInOut),
                        KeyframeStep::at(0.5)
                            .opacity(0.28)
                            .easing(EasingCurve::EaseInOut),
                        KeyframeStep::at(1.0).opacity(1.0),
                    ],
                )
                .delay_ms((index as u32).saturating_mul(65))
                .infinite()
                .reduced_motion(ReducedMotionBehavior::FadeOnly)])
            } else {
                Animations::new([])
            }
        }));
        cell_node.animate(shimmer_anim)
    };

    #[cfg(feature = "motion")]
    if rolling {
        let first_render = Cell::new(true);
        let roll_spring = SpringSpec::new(420.0, 32.0, 0.9);
        let key_prop = Prop::Derived(Box::new(cell_char));

        let presence = Presence::match_key(PresenceMode::Sync, key_prop, move |ch: &Option<char>| {
            let animate = !first_render.replace(false);
            let is_filled = ch.is_some();
            let masked = slot.is_some_and(|s| s.is_masked()) || ctx.is_some_and(|c| c.mask());
            let glyph = match *ch {
                Some(_) if masked => "\u{2022}".to_owned(),
                Some(c) => c.to_string(),
                None => placeholder_char.to_string(),
            };

            let text = Text(glyph).style(move || {
                let mut base = TypedStyle::new().tabular_nums();
                let resolved = if is_filled {
                    digit_style.get()
                } else {
                    placeholder_style.get()
                };
                base.merge(&resolved);
                base
            });

            let mut item = Node::new()
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_right_px(0.0)
                        .inset_bottom_px(0.0)
                        .inset_left_px(0.0)
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center),
                )
                .child(text);

            if animate {
                let reduced = untrack(|| use_style_env().reduced_motion);
                let enter_preset = if reduced {
                    EnterExitPreset::pose(MotionPose::new().opacity(0.0), 140)
                        .reduced_motion_instant(false)
                } else {
                    let dir = ctx.map_or(1i8, |c| untrack(|| c.last_direction()));
                    let enter_y = if dir >= 0 { 14.0 } else { -14.0 };
                    EnterExitPreset::pose(
                        MotionPose::new()
                            .transform(Transform2D::translate(0.0, enter_y).with_scale(0.64))
                            .opacity(0.0)
                            .blur(2.5),
                        0,
                    )
                    .spring(roll_spring)
                };
                item = item.entering(enter_preset);
            }

            item.exiting_with(move || {
                let reduced = untrack(|| use_style_env().reduced_motion);
                if reduced {
                    return Some(
                        EnterExitPreset::pose(MotionPose::new().opacity(0.0), 140)
                            .reduced_motion_instant(false),
                    );
                }
                let dir = ctx.map_or(1i8, |c| untrack(|| c.last_direction()));
                let exit_y = if dir >= 0 { -14.0 } else { 14.0 };
                Some(
                    EnterExitPreset::pose(
                        MotionPose::new()
                            .transform(Transform2D::translate(0.0, exit_y).with_scale(0.64))
                            .opacity(0.0)
                            .blur(2.5),
                        0,
                    )
                    .spring(roll_spring),
                )
            })
        });

        let sizer = Text(placeholder_char.to_string())
            .aria(nativeview_view::AriaProps::new().hidden(true))
            .style(move || {
                let mut base = TypedStyle::new()
                    .tabular_nums()
                    .opacity(0.0)
                    .pointer_events(nativeview_tables::tables::PointerEvents::None);
                base.merge(&digit_style.get());
                base
            });

        return AnyView::new(cell_node.child(sizer).child(presence));
    }

    #[cfg(not(feature = "motion"))]
    let _ = rolling;

    let static_text = Text(move || {
        let masked = slot.is_some_and(|s| s.is_masked()) || ctx.is_some_and(|c| c.mask());
        match cell_char() {
            Some(_) if masked => "\u{2022}".to_owned(),
            Some(c) => c.to_string(),
            None => placeholder_char.to_string(),
        }
    })
    .style(move || {
        let mut base = TypedStyle::new().tabular_nums();
        let resolved = if cell_char().is_some() {
            digit_style.get()
        } else {
            placeholder_style.get()
        };
        base.merge(&resolved);
        base
    });

    AnyView::new(cell_node.child(static_text))
}

/// Renders one PIN / OTP slot's digit cell with directional vertical roll + subtle scale/blur
/// morphing (respecting `prefers-reduced-motion`) and a staggered verifying shimmer wave when the
/// `motion` feature is enabled.
#[cfg(feature = "text-input")]
pub fn pin_input_digit_cell(
    index: usize,
    placeholder_char: char,
    rolling: bool,
    digit_style: Prop<TypedStyle>,
    placeholder_style: Prop<TypedStyle>,
) -> AnyView {
    AnyView::new(
        PinInputDigitCell::builder()
            .index(index)
            .placeholder_char(placeholder_char)
            .rolling(rolling)
            .digit_style(digit_style)
            .placeholder_style(placeholder_style)
            .build(),
    )
}

#[cfg(all(feature = "text-input", feature = "icons"))]
const CHECKMARK_PATH: &str = "M5 13l4 4L19 7";

#[cfg(feature = "text-input")]
#[component]
fn PinInputSuccessOverlay(
    group_idx: usize,
    badge_bg: Prop<ColorRgba>,
    check_color: Prop<ColorRgba>,
    badge_px: Prop<f32>,
) -> impl View {
    let badge_bg = badge_bg.into_copy();
    let check_color = check_color.into_copy();
    let badge_px = badge_px.into_copy();

    #[cfg(feature = "icons")]
    let glyph: AnyView = {
        use crate::components::primitives::{Icon, IconSize, IconSource};
        let src = IconSource::from_stroked_paths(24.0, 24.0, 2.75, &[CHECKMARK_PATH]);
        AnyView::new(
            Icon::builder()
                .icon(src)
                .size(Prop::Derived(Box::new(move || {
                    IconSize::Px((badge_px.get() * 0.56).max(12.0).round())
                })))
                .tint(OptProp::Derived(Box::new(move || Some(check_color.get()))))
                .build(),
        )
    };
    #[cfg(not(feature = "icons"))]
    let glyph: AnyView = AnyView::new(Text("\u{2713}").style(move || {
        let dim = use_theme().scaled_control_px(badge_px.get());
        TypedStyle::new()
            .color(check_color.get())
            .font_size((dim * 0.56).max(12.0).round())
            .font_weight(700)
    }));

    let badge = Node::new()
        .data_slot("pin-input-success-badge")
        .style(move || {
            let dim = use_theme().scaled_control_px(badge_px.get());
            TypedStyle::new()
                .width_px(dim)
                .height_px(dim)
                .radius(dim * 0.5)
                .bg(badge_bg.get())
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
        })
        .child(glyph);

    #[cfg(feature = "motion")]
    let badge = {
        let delay = (group_idx as u32).saturating_mul(85);
        let reduced = untrack(|| use_style_env().reduced_motion);
        let enter_preset = if reduced {
            EnterExitPreset::pose(MotionPose::new().opacity(0.0), 140)
                .delay_ms(delay)
                .reduced_motion_instant(false)
        } else {
            EnterExitPreset::pose(
                MotionPose::new()
                    .transform(Transform2D::scale(0.45))
                    .opacity(0.0)
                    .blur(2.0),
                0,
            )
            .spring(SpringSpec::snappy())
            .delay_ms(delay)
        };
        badge.entering(enter_preset)
    };
    #[cfg(not(feature = "motion"))]
    let _ = group_idx;

    Node::new()
        .data_slot("pin-input-success-overlay")
        .aria(AriaProps::new().hidden(true))
        .style(
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .pointer_events_none(),
        )
        .child(badge)
}

/// Renders a centered circular verification checkmark badge overlay for a completed group pill,
/// reacting to theme and Dynamic Type (`badge_px` is the base logical diameter scaled via
/// `Theme::scaled_control_px`) with staggered spring pop-in when the `motion` feature is enabled.
#[cfg(feature = "text-input")]
pub fn pin_input_success_overlay(
    group_idx: usize,
    badge_bg: Prop<ColorRgba>,
    check_color: Prop<ColorRgba>,
    badge_px: Prop<f32>,
) -> AnyView {
    AnyView::new(
        PinInputSuccessOverlay::builder()
            .group_idx(group_idx)
            .badge_bg(badge_bg)
            .check_color(check_color)
            .badge_px(badge_px)
            .build(),
    )
}

/// Returns a `ModifierList` adding smooth surface color transitions (`background`, `border-color`)
/// with optional stagger `delay_ms` when the `motion` feature is enabled (empty otherwise).
#[cfg(feature = "text-input")]
pub fn pin_input_surface_transition_mod(delay_ms: u32) -> ModifierList {
    #[cfg(feature = "motion")]
    {
        ModifierList::new().with(transition_modifier([
            TransitionSpec::new(TransitionProperty::BackgroundColor, 160).delay_ms(delay_ms),
            TransitionSpec::new(TransitionProperty::BorderColor, 160).delay_ms(delay_ms),
        ]))
    }
    #[cfg(not(feature = "motion"))]
    {
        let _ = delay_ms;
        ModifierList::new()
    }
}

/// Returns a `ModifierList` adding a staggered opacity transition (`delay_ms`) when the `motion`
/// feature is enabled (empty otherwise).
#[cfg(feature = "text-input")]
pub fn pin_input_fade_transition_mod(delay_ms: u32) -> ModifierList {
    #[cfg(feature = "motion")]
    {
        ModifierList::new().with(transition_modifier(
            TransitionSpec::new(TransitionProperty::Opacity, 160)
                .delay_ms(delay_ms)
                .reduced_motion_instant(false),
        ))
    }
    #[cfg(not(feature = "motion"))]
    {
        let _ = delay_ms;
        ModifierList::new()
    }
}
