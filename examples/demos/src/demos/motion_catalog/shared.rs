//! Reusable domain-neutral motion primitives shared across the Motion Catalog cards:
//! - [`sliding_pill_track`]: spring-animated sliding indicator with velocity squash-stretch,
//!   keyboard arrow/Home/End navigation, and haptic selection feedback.
//! - [`rolling_metric`]: `TransitionText` numeric odometer with tabular numerals.
//! - [`icons`]: crisp vector icon path constants used across cards.

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_haptics::{NodeHapticExt, PressHaptic};
use nativeview_motion::SpringSpec;
use nativeview_motion::content::{ContentTransition, NumericDirection, TransitionText};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{
    AriaCurrent, AriaRole, BoxShadow, Overflow, PointerEvents, UserSelect, WhiteSpace,
};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Match, Node};

use super::palette::{SNAP_SPRING, focusable_mod, interactive_style, is_rtl, palette, use_spring_pair};

/// Crisp single-source SVG path constants (`24×24` viewBox unless noted).
pub mod icons {
    /// Filled play triangle.
    pub const PLAY: &str = "M8 5.5 L19 12 L8 18.5 Z";
    /// Two filled pause bars.
    pub const PAUSE: &str = "M7.5 5.5 H10.8 V18.5 H7.5 Z M13.2 5.5 H16.5 V18.5 H13.2 Z";
    /// Stroked checkmark.
    pub const CHECK: &[&str] = &["M5.5 12.5 L10 17 L18.5 7.5"];
    /// Stroked plus sign.
    pub const PLUS: &[&str] = &["M12 6 V18", "M6 12 H18"];
    /// Stroked close cross.
    pub const CLOSE: &[&str] = &["M6.5 6.5 L17.5 17.5", "M17.5 6.5 L6.5 17.5"];
    /// Stroked downward chevron.
    pub const CHEVRON_DOWN: &[&str] = &["M6.5 9.5 L12 15 L17.5 9.5"];
    /// Stroked left chevron.
    pub const CHEVRON_LEFT: &[&str] = &["M14.5 6.5 L9 12 L14.5 17.5"];
    /// Stroked right chevron.
    pub const CHEVRON_RIGHT: &[&str] = &["M9.5 6.5 L15 12 L9.5 17.5"];
    /// Stroked Bluetooth rune.
    pub const BLUETOOTH: &[&str] = &["M7 7.5 L16.5 16.5 L12 20.5 V3.5 L16.5 7.5 L7 16.5"];
    /// Stroked Wi-Fi arcs + dot.
    pub const WIFI: &[&str] = &[
        "M3.5 9.2 Q12 2.5 20.5 9.2",
        "M6.5 12.8 Q12 8.2 17.5 12.8",
        "M9.5 16.2 Q12 14 14.5 16.2",
        "M12 19.2 L12.01 19.2",
    ];
    /// Filled airplane silhouette (Control Center).
    pub const AIRPLANE: &str =
        "M21 15.5 V13.5 L13.5 9 V4.2 A1.5 1.5 0 0 0 10.5 4.2 V9 L3 13.5 V15.5 L10.5 13.2 V18 L8.5 19.5 V21 L12 20 L15.5 21 V19.5 L13.5 18 V13.2 Z";
    /// Filled crescent moon (Do Not Disturb).
    pub const MOON: &str =
        "M18.8 14.8 A7.5 7.5 0 0 1 9.2 5.2 A7.5 7.5 0 1 0 18.8 14.8 Z";
    /// Filled speaker body.
    pub const SPEAKER_BODY: &str = "M4 9.5 H8 L13.5 5 V19 L8 14.5 H4 Z";
    /// Speaker sound waves.
    pub const SPEAKER_WAVE_1: &[&str] = &["M16.5 9.2 Q18.8 12 16.5 14.8"];
    /// Outer speaker sound wave.
    pub const SPEAKER_WAVE_2: &[&str] = &["M18.8 6.8 Q22.2 12 18.8 17.2"];
    /// Stroked sun rays + center ring.
    pub const SUN: &[&str] = &[
        "M12 8.5 A3.5 3.5 0 1 0 12 15.5 A3.5 3.5 0 1 0 12 8.5 Z",
        "M12 3 V5.2",
        "M12 18.8 V21",
        "M3 12 H5.2",
        "M18.8 12 H21",
        "M5.6 5.6 L7.2 7.2",
        "M16.8 16.8 L18.4 18.4",
        "M18.4 5.6 L16.8 7.2",
        "M7.2 16.8 L5.6 18.4",
    ];
    /// Filled heart.
    pub const HEART_FILLED: &str =
        "M12 20.4 L10.6 19.1 C5.4 14.5 2.5 11.7 2.5 8.3 A4.8 4.8 0 0 1 12 5.8 A4.8 4.8 0 0 1 21.5 8.3 C21.5 11.7 18.6 14.5 13.4 19.1 Z";
    /// Stroked heart outline.
    pub const HEART_OUTLINE: &[&str] = &[
        "M12 20 C6.5 15.2 3 12 3 8.4 A4.6 4.6 0 0 1 12 6.2 A4.6 4.6 0 0 1 21 8.4 C21 12 17.5 15.2 12 20 Z",
    ];
    /// Stroked upload arrow + tray.
    pub const UPLOAD: &[&str] = &[
        "M12 15 V4.5",
        "M7.5 8.5 L12 4 L16.5 8.5",
        "M4.5 15.5 V18.5 Q4.5 20 6 20 H18 Q19.5 20 19.5 18.5 V15.5",
    ];
    /// Stroked battery outline.
    pub const BATTERY: &[&str] = &[
        "M3 8.5 Q3 7 4.5 7 H17.5 Q19 7 19 8.5 V15.5 Q19 17 17.5 17 H4.5 Q3 17 3 15.5 Z",
        "M21 10.5 V13.5",
    ];
    /// Align left lines.
    pub const ALIGN_LEFT: &[&str] = &["M4 6 H20", "M4 10.5 H14", "M4 15 H18", "M4 19.5 H12"];
    /// Align center lines.
    pub const ALIGN_CENTER: &[&str] = &["M4 6 H20", "M7 10.5 H17", "M5 15 H19", "M8 19.5 H16"];
    /// Align right lines.
    pub const ALIGN_RIGHT: &[&str] = &["M4 6 H20", "M10 10.5 H20", "M6 15 H20", "M12 19.5 H20"];
    /// Align justify lines.
    pub const ALIGN_JUSTIFY: &[&str] = &["M4 6 H20", "M4 10.5 H20", "M4 15 H20", "M4 19.5 H20"];
    /// Filled right-pointing airplane for Flight Tracker (`24×24`).
    pub const PLANE_RIGHT: &str =
        "M21.5 12 L15 10.2 L9.5 3.5 L7.5 3.5 L10 10.2 L4.5 10.2 L3 8 L1.8 8 L2.6 12 L1.8 16 L3 16 L4.5 13.8 L10 13.8 L7.5 20.5 L9.5 20.5 L15 13.8 Z";
}

/// Rolling odometer numeric text backed by `nativeview_motion::content::TransitionText`.
#[must_use]
pub fn rolling_metric(
    text_fn: impl Fn() -> String + 'static,
    value_fn: impl Fn() -> f64 + 'static,
    style_fn: impl Fn() -> TypedStyle + 'static,
    direction: NumericDirection,
) -> AnyView {
    TransitionText::new(
        text_fn,
        ContentTransition::numeric()
            .direction(direction)
            .spring(SNAP_SPRING)
            .stagger_ms(22),
    )
    .value(value_fn)
    .style(move || style_fn().tabular_nums().white_space(WhiteSpace::NoWrap))
    .into_any_view()
}

/// Visual configuration for [`sliding_pill_track`].
#[derive(Clone, Copy)]
pub struct SlidingTrackStyle {
    /// Width of each equal-width slot in logical px.
    pub slot_w: f32,
    /// Height of each slot and the gliding pill in logical px.
    pub slot_h: f32,
    /// Horizontal gap between adjacent slots.
    pub gap: f32,
    /// Corner radius of the gliding indicator pill.
    pub pill_radius: f32,
    /// Spring governing the indicator glide.
    pub spring: SpringSpec,
    /// When `true`, paints an elevated card-white pill instead of the carbon dark pill.
    pub elevated_pill: bool,
}

/// Computes the physical left-relative X offset for `idx` among `count` equal-width slots of
/// `stride`, mirroring cleanly when `rtl` is true.
#[inline]
#[must_use]
pub(crate) fn sliding_slot_x(idx: usize, count: usize, stride: f32, rtl: bool) -> f32 {
    let visual_idx = if rtl {
        count.saturating_sub(1).saturating_sub(idx)
    } else {
        idx
    };
    (visual_idx as f32) * stride
}

/// Spring-driven equal-slot horizontal selector with a gliding indicator that subtly stretches
/// proportionally to its velocity during flight and mirrors cleanly in RTL layouts.
#[must_use]
pub fn sliding_pill_track<F>(
    test_id_prefix: &'static str,
    aria_label: &'static str,
    count: usize,
    active: LocalSignal<usize>,
    cfg: SlidingTrackStyle,
    on_select: impl Fn(usize) + Copy + 'static,
    render_item: F,
) -> AnyView
where
    F: Fn(usize, bool) -> AnyView + Copy + 'static,
{
    let stride = cfg.slot_w + cfg.gap;
    let total_w = (count as f32) * cfg.slot_w + (count.saturating_sub(1) as f32) * cfg.gap;

    let (pill_x, pill_vel) = use_spring_pair(
        sliding_slot_x(active.peek(), count, stride, is_rtl()),
        cfg.spring,
        move || sliding_slot_x(active.get(), count, stride, is_rtl()),
    );

    let indicator = Node::new()
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let p = palette();
            let x = pill_x.get();
            let v = pill_vel.get().abs();
            // Subtle organic horizontal stretch proportional to flight speed.
            let stretch_x = 1.0 + (v * 0.00038).min(0.18);
            let squash_y = 1.0 - (v * 0.00012).min(0.05);
            let (bg, shadow) = if cfg.elevated_pill {
                (
                    p.card,
                    [BoxShadow::new(0.0, 2.0, 6.0, p.shadow_contact.into())],
                )
            } else {
                (
                    p.pill_fill,
                    [BoxShadow::new(0.0, 3.0, 10.0, p.shadow_ambient.into())],
                )
            };
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(0.0)
                .inset_top_px(0.0)
                .width_px(cfg.slot_w)
                .height_px(cfg.slot_h)
                .radius(cfg.pill_radius)
                .bg(bg)
                .box_shadows(shadow)
                .translate_x(x)
                .scale_xy(stretch_x, squash_y)
                .pointer_events(PointerEvents::None)
        });

    let buttons: Vec<AnyView> = (0..count)
        .map(|idx| {
            let is_sel = move || active.get() == idx;
            Node::new()
                .test_id(format!("{test_id_prefix}-{idx}"))
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Tab)
                        .current(move || is_sel().then_some(AriaCurrent::True)),
                )
                .with(focusable_mod())
                .haptic(PressHaptic::Selection)
                .on_press(move |_| on_select(idx))
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let rtl = is_rtl();
                    let step_fwd = (active.peek() + 1) % count.max(1);
                    let step_back = (active.peek() + count.saturating_sub(1)) % count.max(1);
                    let next = match cx.event().key() {
                        "ArrowRight" => Some(if rtl { step_back } else { step_fwd }),
                        "ArrowLeft" => Some(if rtl { step_fwd } else { step_back }),
                        "Home" => Some(0),
                        "End" => Some(count.saturating_sub(1)),
                        "Enter" | " " => Some(idx),
                        _ => None,
                    };
                    if let Some(n) = next {
                        cx.stop_propagation();
                        on_select(n);
                    }
                })
                .style(move || {
                    let p = palette();
                    interactive_style(
                        TypedStyle::row()
                            .position_relative()
                            .z_index(1)
                            .width_px(cfg.slot_w)
                            .height_px(cfg.slot_h)
                            .radius(cfg.pill_radius)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .cursor(CursorKind::Pointer),
                        p.focus,
                    )
                })
                .child(Match::new(
                    move || active.get() == idx,
                    move |sel: &bool| render_item(idx, *sel),
                ))
                .into_any_view()
        })
        .collect();

    Node::new()
        .test_id(test_id_prefix)
        .aria(AriaProps::new().role(AriaRole::TabList).label(aria_label))
        .style(
            TypedStyle::row()
                .position_relative()
                .width_px(total_w)
                .height_px(cfg.slot_h)
                .gap(cfg.gap)
                .align_items(FlexAlign::Center)
                .overflow(Overflow::Visible)
                .user_select(UserSelect::None),
        )
        .child(indicator)
        .children(buttons)
        .into_any_view()
}
