//! Tactile Elastic Slider & Dial demo.
//!
//! A Braun / Dieter Rams × Apple VisionOS precision rotary controller paired with an
//! elastic rubber-band capsule slider, magnetic 5-unit detents, rolling numeric readout,
//! spring preset transitions, and full keyboard accessibility.

use core::f32::consts::{PI, TAU};

use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexJustify, InteractionEvent, ValidatedEvent};
use nativeview_haptics::{ImpactStyle, NodeHapticExt, PressHaptic};
use nativeview_motion::content::{ContentTransition, TransitionText};
use nativeview_motion::value::{MotionValue, use_animated_signal, use_motion_value, with_spring};
use nativeview_motion::{NodeMotionExt, SpringSpec};
use nativeview_physics::RubberBandSpec;
use nativeview_reactive::{LocalSignal, ReadSignal, StoredValue, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, BoxShadow, CursorKind, Interaction, Overflow, TouchAction,
    UserSelect,
};
use nativeview_ui::use_theme;
use nativeview_view::{
    AnyView, AriaProps, EventCx, IntoAnyView, Modifier, Node, NodeRef, Text, table_fn,
    use_node_rect, use_node_ref, use_style_env,
};

const TICK_COUNT: usize = 36;
const PREVIEW_TICKS: usize = 24;
const DETENT_STEP: f32 = 5.0;
const DETENT_PULL_ZONE: f32 = 1.6;
const DETENT_SNAP_ZONE: f32 = 1.8;
const DEAD_ZONE_PX: f32 = 10.0;
const SLIDER_REST_H: f32 = 14.0;
const SLIDER_ACTIVE_H: f32 = 24.0;
const MONO_FONT: &str = "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace";
type BoxRect = (f32, f32, f32, f32);
#[inline] const fn rgb(r: u8, g: u8, b: u8) -> ColorRgba { ColorRgba::rgb(r, g, b) }
#[inline] const fn rgba(r: u8, g: u8, b: u8, a: u8) -> ColorRgba { ColorRgba::rgba(r, g, b, a) }
#[inline] fn grad(a: ColorRgba, b: ColorRgba) -> [GradientStop; 2] { [GradientStop::new(0.0, a), GradientStop::new(1.0, b)] }

#[derive(Clone, Copy)]
struct Preset { name: &'static str, unit: &'static str, value: f32, accent: ColorRgba, glow: ColorRgba }

const PRESETS: [Preset; 3] = [
    Preset { name: "Warmth", unit: "%", value: 72.0, accent: rgb(0x05, 0x96, 0x69), glow: rgba(0x10, 0xB9, 0x81, 0x55) },
    Preset { name: "Gain", unit: "dB", value: 64.0, accent: rgb(0xD9, 0x77, 0x06), glow: rgba(0xF5, 0x9E, 0x0B, 0x55) },
    Preset { name: "Bass", unit: "Hz", value: 35.0, accent: rgb(0x0D, 0x94, 0x88), glow: rgba(0x14, 0xB8, 0xA6, 0x55) },
];

#[derive(Clone, Copy)]
struct Palette {
    canvas: [ColorRgba; 2], card: ColorRgba, hairline: ColorRgba, well: ColorRgba,
    knob: [ColorRgba; 2], knob_ring: ColorRgba, shadow: ColorRgba, highlight: ColorRgba,
    tick_idle: ColorRgba, tick_cardinal: ColorRgba, ink: ColorRgba, muted: ColorRgba,
    track: ColorRgba, pill: ColorRgba,
}

impl Palette {
    const fn of(dark: bool) -> Self {
        if dark {
            Self {
                canvas: [rgb(0x11, 0x13, 0x17), rgb(0x0A, 0x0C, 0x0F)], card: rgba(0x1A, 0x1E, 0x24, 0xEC),
                hairline: rgba(0xFF, 0xFF, 0xFF, 0x16), well: rgb(0x10, 0x13, 0x17),
                knob: [rgb(0x27, 0x2C, 0x33), rgb(0x17, 0x1A, 0x1F)], knob_ring: rgba(0xFF, 0xFF, 0xFF, 0x22),
                shadow: rgba(0x00, 0x00, 0x00, 0x6E), highlight: rgba(0xFF, 0xFF, 0xFF, 0x1A),
                tick_idle: rgba(0x94, 0xA3, 0xB8, 0x38), tick_cardinal: rgba(0xCB, 0xD5, 0xE1, 0x6A),
                ink: rgb(0xF8, 0xFA, 0xFC), muted: rgb(0x94, 0xA3, 0xB8),
                track: rgba(0xFF, 0xFF, 0xFF, 0x14), pill: rgb(0x25, 0x2B, 0x33),
            }
        } else {
            Self {
                canvas: [rgb(0xF4, 0xF5, 0xF3), rgb(0xE8, 0xEA, 0xE6)], card: rgba(0xFA, 0xFA, 0xF9, 0xF4),
                hairline: rgba(0x0F, 0x17, 0x2A, 0x14), well: rgb(0xEE, 0xF0, 0xEC),
                knob: [rgb(0xFF, 0xFF, 0xFF), rgb(0xEA, 0xED, 0xEF)], knob_ring: rgba(0x0F, 0x17, 0x2A, 0x18),
                shadow: rgba(0x0F, 0x17, 0x2A, 0x22), highlight: rgba(0xFF, 0xFF, 0xFF, 0xCC),
                tick_idle: rgba(0x64, 0x74, 0x8B, 0x40), tick_cardinal: rgba(0x33, 0x41, 0x55, 0x7A),
                ink: rgb(0x0F, 0x17, 0x2A), muted: rgb(0x64, 0x74, 0x8B),
                track: rgba(0x0F, 0x17, 0x2A, 0x11), pill: rgb(0xFF, 0xFF, 0xFF),
            }
        }
    }
}

/// Shortest signed angular delta in `(-π, π]`, unwrapping smoothly across the `±π` seam.
#[inline]
fn unwrap_angle_delta(prev_rad: f32, next_rad: f32) -> f32 {
    if !prev_rad.is_finite() || !next_rad.is_finite() { return 0.0; }
    let w = (next_rad - prev_rad + PI).rem_euclid(TAU) - PI;
    if w == -PI { PI } else { w }
}

/// Smooth cubic magnetic pull toward every 5-unit detent while dragging.
#[inline]
fn apply_magnetic_detent(raw: f32) -> f32 {
    if !raw.is_finite() { return 0.0; }
    let c = raw.clamp(0.0, 100.0);
    let d = c - (c / DETENT_STEP).round() * DETENT_STEP;
    if d.abs() >= DETENT_PULL_ZONE { return c; }
    let u = 1.0 - d.abs() / DETENT_PULL_ZONE;
    (c - d * (0.45 * u * u * (3.0 - 2.0 * u))).clamp(0.0, 100.0)
}

/// Settles onto the nearest 5-unit detent within snap range, otherwise rounds cleanly.
#[inline]
fn settle_to_detent(value: f32) -> f32 {
    if !value.is_finite() { return 0.0; }
    let c = value.clamp(0.0, 100.0);
    let n = (c / DETENT_STEP).round() * DETENT_STEP;
    if (c - n).abs() <= DETENT_SNAP_ZONE { n.clamp(0.0, 100.0) } else { c.round().clamp(0.0, 100.0) }
}

/// Returns `Some(detent_index)` (`0..=20`) when moving from `prev` to `next` crosses a 5-unit notch.
#[inline]
fn detect_detent_crossing(prev: f32, next: f32) -> Option<i32> {
    if !prev.is_finite() || !next.is_finite() { return None; }
    let (a, b) = ((prev.clamp(0.0, 100.0) / DETENT_STEP).round() as i32, (next.clamp(0.0, 100.0) / DETENT_STEP).round() as i32);
    (a != b).then_some(b)
}

/// Returns `Some(false)` on hitting `0.0` or `Some(true)` on hitting `100.0`.
#[inline]
fn detect_boundary_hit(prev: f32, next: f32) -> Option<bool> {
    if !prev.is_finite() || !next.is_finite() { return None; }
    let (p, n) = (prev.clamp(0.0, 100.0), next.clamp(0.0, 100.0));
    if p > 0.0 && n <= 0.0 { Some(false) } else if p < 100.0 && n >= 100.0 { Some(true) } else { None }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ElasticDeform { translate_x: f32, scale_x: f32, scale_y: f32 }
impl ElasticDeform { const REST: Self = Self { translate_x: 0.0, scale_x: 1.0, scale_y: 1.0 }; }

/// Maps signed raw overdrag distance (`px`) past `0%` or `100%` via [`RubberBandSpec::APPLE`].
#[inline]
fn compute_elastic_deform(over_px: f32, track_width: f32) -> ElasticDeform {
    if !over_px.is_finite() || over_px.abs() <= 1e-4 { return ElasticDeform::REST; }
    let vp = if track_width.is_finite() && track_width > 0.0 { track_width.max(200.0) } else { 200.0 };
    let stretch = RubberBandSpec::APPLE.forward(over_px, vp);
    let ratio = (stretch.abs() / 46.0).clamp(0.0, 1.0);
    ElasticDeform { translate_x: stretch * 0.34, scale_x: 1.0 + 0.08 * ratio, scale_y: 1.0 - 0.16 * ratio }
}

/// Applies keyboard stepping (`←/→/↑/↓` ±1, `Shift+Arrow` or `PageUp/PageDown` ±10, `Home/End`).
#[inline]
fn apply_key_step(current: f32, key: &str, shift: bool, is_rtl: bool) -> Option<f32> {
    let cur = if current.is_finite() { current.clamp(0.0, 100.0) } else { 0.0 };
    let step = if shift { 10.0 } else { 1.0 };
    let next = match key {
        "ArrowRight" => cur + if is_rtl { -step } else { step },
        "ArrowLeft" => cur + if is_rtl { step } else { -step },
        "ArrowUp" => cur + step,
        "ArrowDown" => cur - step,
        "PageUp" => cur + 10.0, "PageDown" => cur - 10.0, "Home" => 0.0, "End" => 100.0,
        _ => return None,
    };
    Some(next.clamp(0.0, 100.0))
}

#[inline]
fn responsive_dial_size(rect: Option<BoxRect>) -> f32 {
    let Some((_, _, w, h)) = rect else { return 204.0 };
    if !w.is_finite() || !h.is_finite() || w <= 1.0 || h <= 1.0 { return 204.0; }
    (w - 64.0).max(104.0).min((h - 172.0).max(104.0)).clamp(104.0, 224.0)
}

#[inline]
fn dial_pointer_polar(ev: &ValidatedEvent<'_>, rect: Option<BoxRect>, fallback_d: f32) -> Option<(f32, f32)> {
    let (rx, ry, w, h) = match rect {
        Some((x, y, w, h)) if w.is_finite() && h.is_finite() && w > 1.0 && h > 1.0 => (x, y, w, h),
        _ => (0.0, 0.0, fallback_d, fallback_d),
    };
    let (lx, ly) = if let (Some(nx), Some(ny)) = (ev.target_norm_x(), ev.target_norm_y()) && nx.is_finite() && ny.is_finite() {
        (nx * w, ny * h)
    } else if ev.x().is_finite() && ev.y().is_finite() { (ev.x() - rx, ev.y() - ry) } else { return None };
    let (dx, dy) = (lx - w * 0.5, ly - h * 0.5);
    let r = dx.hypot(dy);
    r.is_finite().then_some((dy.atan2(dx), r))
}

#[inline]
fn slider_norm_from_event(ev: &ValidatedEvent<'_>, rect: Option<BoxRect>, fallback_w: f32, is_rtl: bool) -> Option<(f32, f32)> {
    let (rx, w) = match rect { Some((x, _, w, _)) if w.is_finite() && w > 1.0 => (x, w), _ => (0.0, fallback_w.max(120.0)) };
    let raw = if let Some(nx) = ev.target_norm_x() && nx.is_finite() { nx }
        else if ev.x().is_finite() { (ev.x() - rx) / w } else { return None };
    Some((if is_rtl { 1.0 - raw } else { raw }, w))
}

#[inline]
fn apply_mv(mv: MotionValue<f32>, target: f32, spec: SpringSpec, reduced: bool) {
    if reduced { mv.set(target); } else { mv.animate(with_spring(target, spec)); }
}

#[inline]
fn focusable_control_modifier() -> impl Modifier {
    table_fn(|tx, n| {
        tx.edit::<Interaction>(n).focusable(true).tab_index(Some(0))
            .touch_action(TouchAction::NONE);
    })
}

fn bind_pointer_end(node: Node, active_id: impl Fn() -> Option<u32> + Copy + 'static, finish: impl Fn() + Copy + 'static) -> Node {
    node.on_pointer(InteractionEvent::PointerUp, move |cx| {
        if cx.event().pointer_button() == 0 && active_id() == Some(cx.event().pointer_id()) {
            let _ = cx.release_pointer_capture(cx.current_target());
            finish();
        }
    })
    .on_pointer(InteractionEvent::PointerCancel, move |cx| {
        if active_id() == Some(cx.event().pointer_id()) { let _ = cx.release_pointer_capture(cx.current_target()); finish(); }
    })
    .on_pointer(InteractionEvent::LostPointerCapture, move |cx| {
        if active_id() == Some(cx.event().pointer_id()) { finish(); }
    })
}

#[inline]
fn dial_tick_style(idx: usize, total: usize, d: f32, active: bool, accent: (ColorRgba, Option<ColorRgba>), idle: (ColorRgba, ColorRgba)) -> TypedStyle {
    let (cardinal, major) = (total >= 4 && idx % (total / 4) == 0, idx % 3 == 0);
    let (tw, th) = if cardinal { (2.4, (d * 0.056).clamp(8.0, 12.5)) } else if major { (1.9, (d * 0.042).clamp(6.0, 9.5)) } else { (1.4, (d * 0.028).clamp(4.5, 6.5)) };
    let deg = (idx as f32) * (360.0 / total as f32);
    let (rad, r) = (deg.to_radians(), d * 0.448);
    let (cx, cy) = (d * 0.5 + r * rad.sin(), d * 0.5 - r * rad.cos());
    let mut st = TypedStyle::new().position_absolute().pointer_events_none().inset_left_px(cx - tw * 0.5).inset_top_px(cy - th * 0.5)
        .width_px(tw).height_px(th).border_radius(tw).bg(if active { accent.0 } else if cardinal { idle.1 } else { idle.0 }).rotate(deg);
    if active && cardinal && let Some(g) = accent.1 { st = st.box_shadows([BoxShadow::new(0.0, 0.0, 6.0, g.into())]); }
    st
}

#[inline]
fn knob_surface(pal: &Palette, d: f32, scale: f32) -> TypedStyle {
    TypedStyle::col().position_relative().width_px(d).height_px(d).border_radius(d * 0.5)
        .align_items(FlexAlign::Center).justify_content(FlexJustify::Center).gap(2.0).pointer_events_none()
        .scale(scale).linear_gradient(180.0, grad(pal.knob[0], pal.knob[1])).border(1.0, pal.knob_ring)
        .box_shadows([BoxShadow::new(0.0, 10.0, 22.0, pal.shadow.into()), BoxShadow::new(0.0, 1.0, 0.0, pal.highlight.into()).inset()])
}

/// Compact static zero-CPU gallery preview for the Tactile Elastic Dial demo.
#[must_use]
pub fn preview() -> AnyView {
    let (pal, dial_d, accent) = (Palette::of(true), 108.0_f32, rgb(0x10, 0xB9, 0x81));
    let active_ticks = ((PREVIEW_TICKS as f32) * 0.72).round() as usize;
    let mut dial = Node::new().style(TypedStyle::row().position_relative().width_px(dial_d).height_px(dial_d).align_items(FlexAlign::Center).justify_content(FlexJustify::Center));
    for i in 0..PREVIEW_TICKS {
        dial = dial.child(Node::new().style(dial_tick_style(i, PREVIEW_TICKS, dial_d, i < active_ticks, (accent, None), (pal.tick_idle, pal.tick_cardinal))));
    }
    dial = dial.child(Node::new().style(knob_surface(&pal, 70.0, 1.0)).children((
        Text("72").style(TypedStyle::new().font_size(20.0).font_weight(700).font_family(MONO_FONT).tabular_nums().color(pal.ink)),
        Text("WARMTH").style(TypedStyle::new().font_size(8.5).font_weight(600).letter_spacing(1.1).color(accent)),
    )));
    let slider = Node::new()
        .style(TypedStyle::new().width_pct(100.0).height_px(10.0).border_radius(999.0).overflow(Overflow::Hidden).bg(pal.track).border(1.0, pal.hairline))
        .child(Node::new().style(TypedStyle::new().width_pct(72.0).height_pct(100.0).border_radius(999.0).linear_gradient(90.0, grad(rgb(0x05, 0x96, 0x69), accent))));
    Node::new()
        .style(TypedStyle::col().width_pct(100.0).height_pct(100.0).padding_xy(16.0, 12.0).gap(10.0).align_items(FlexAlign::Center).justify_content(FlexJustify::Center)
            .border_radius(16.0).linear_gradient(180.0, grad(rgb(0x18, 0x1C, 0x22), rgb(0x0E, 0x11, 0x15))).border(1.0, pal.hairline))
        .children((dial, slider))
        .into_any_view()
}

#[derive(Clone, Copy, Default)]
struct DialDragState { pointer: Option<u32>, last_polar: f32, raw_value: f32 }

#[derive(Clone, Copy)]
struct DialCtrl {
    preset_idx: LocalSignal<usize>, target_val: LocalSignal<f32>, display_val: ReadSignal<f32>,
    dial_dragging: LocalSignal<bool>, slider_dragging: LocalSignal<bool>,
    at_boundary: LocalSignal<bool>,
    dial_angle: MotionValue<f32>, elastic_tx: MotionValue<f32>, elastic_sx: MotionValue<f32>, elastic_sy: MotionValue<f32>,
}

impl DialCtrl {
    fn commit(self, next: f32) {
        let clamped = next.clamp(0.0, 100.0);
        let prev = untrack(|| self.target_val.get());
        let _crossed = detect_detent_crossing(prev, clamped);
        if detect_boundary_hit(prev, clamped).is_some() { self.at_boundary.set(true); }
        else if clamped > 0.0 && clamped < 100.0 { self.at_boundary.set(false); }
        self.target_val.set_if_changed(clamped);
    }

    fn release_elastic(self) {
        let r = untrack(|| use_style_env().reduced_motion);
        apply_mv(self.elastic_tx, 0.0, SpringSpec::bouncy(), r);
        apply_mv(self.elastic_sx, 1.0, SpringSpec::bouncy(), r);
        apply_mv(self.elastic_sy, 1.0, SpringSpec::bouncy(), r);
        self.slider_dragging.set(false);
    }

    fn handle_key(self, cx: &mut EventCx<'_, ValidatedEvent<'_>>) {
        let ev = cx.event();
        if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() { return; }
        if let Some(next) = apply_key_step(untrack(|| self.target_val.get()), ev.key(), ev.shift(), untrack(|| use_style_env().is_rtl)) {
            cx.stop_propagation();
            cx.prevent_default();
            self.commit(next);
        }
    }

    fn haptic_style(self) -> PressHaptic {
        if self.at_boundary.get() { PressHaptic::Impact(ImpactStyle::Medium) } else { PressHaptic::Selection }
    }
}

/// Full interactive Tactile Elastic Slider & Dial demo view.
#[must_use]
pub fn view() -> AnyView {
    let (root_ref, dial_ref, slider_ref) = (use_node_ref(), use_node_ref(), use_node_ref());
    let (root_rect, dial_rect, slider_rect) = (use_node_rect(root_ref), use_node_rect(dial_ref), use_node_rect(slider_ref));
    let (preset_idx, target_val) = (LocalSignal::new(0usize), LocalSignal::new(PRESETS[0].value));
    let (dial_dragging, slider_dragging, at_boundary) =
        (LocalSignal::new(false), LocalSignal::new(false), LocalSignal::new(false));

    let display_val = use_animated_signal(PRESETS[0].value, move || {
        with_spring(target_val.get(), if dial_dragging.get() || slider_dragging.get() { SpringSpec::stiff() } else { SpringSpec::snappy() })
    });
    let slider_h = use_animated_signal(SLIDER_REST_H, move || {
        with_spring(if slider_dragging.get() { SLIDER_ACTIVE_H } else { SLIDER_REST_H }, SpringSpec::snappy())
    });
    let tab_pos = use_animated_signal(0.0_f32, move || with_spring(preset_idx.get() as f32, SpringSpec::snappy()));

    let ctrl = DialCtrl {
        preset_idx, target_val, display_val, dial_dragging, slider_dragging, at_boundary,
        dial_angle: use_motion_value(PRESETS[0].value * 3.6),
        elastic_tx: use_motion_value(0.0), elastic_sx: use_motion_value(1.0), elastic_sy: use_motion_value(1.0),
    };
    create_effect(move || {
        let (v, reduced) = (ctrl.target_val.get(), use_style_env().reduced_motion);
        if !ctrl.dial_dragging.get() {
            if ctrl.slider_dragging.get() || reduced {
                ctrl.dial_angle.set(v * 3.6);
            } else {
                apply_mv(ctrl.dial_angle, v * 3.6, SpringSpec::snappy(), false);
            }
        }
    });

    let root_box = move || root_rect.get().map(|r| (r.x, r.y, r.width, r.height));
    let dial_box = move || dial_rect.get().map(|r| (r.x, r.y, r.width, r.height));
    let slider_box = move || slider_rect.get().map(|r| (r.x, r.y, r.width, r.height));

    Node::new()
        .node_ref(root_ref)
        .style(move || {
            let pal = Palette::of(use_theme().is_dark());
            let compact = root_box().is_some_and(|(_, _, w, _)| w.is_finite() && w > 1.0 && w < 360.0);
            TypedStyle::col().width_pct(100.0).height_pct(100.0).padding(if compact { 12.0 } else { 20.0 })
                .align_items(FlexAlign::Center).justify_content(FlexJustify::Center).user_select(UserSelect::None)
                .linear_gradient(180.0, grad(pal.canvas[0], pal.canvas[1]))
        })
        .child(
            Node::new()
                .style(move || {
                    let pal = Palette::of(use_theme().is_dark());
                    let compact = root_box().is_some_and(|(_, _, _, h)| h.is_finite() && h > 1.0 && h < 380.0);
                    TypedStyle::col().width_pct(100.0).max_width_px(420.0)
                        .padding_xy(if compact { 16.0 } else { 24.0 }, if compact { 14.0 } else { 22.0 })
                        .gap(if compact { 12.0 } else { 20.0 }).align_items(FlexAlign::Center)
                        .border_radius(24.0).bg(pal.card).border(1.0, pal.hairline)
                        .box_shadows([BoxShadow::new(0.0, 14.0, 34.0, pal.shadow.into())])
                })
                .children((build_preset_strip(ctrl, tab_pos), build_dial(ctrl, dial_ref, dial_box, root_box), build_slider(ctrl, slider_ref, slider_box, slider_h))),
        )
        .into_any_view()
}

fn build_preset_strip(ctrl: DialCtrl, tab_pos: ReadSignal<f32>) -> Node {
    let slot_pct = 100.0 / (PRESETS.len() as f32);
    let pill = Node::new().style(move || {
        let pal = Palette::of(use_theme().is_dark());
        let left_pct = tab_pos.get().clamp(0.0, (PRESETS.len() - 1) as f32) * slot_pct;
        TypedStyle::new().position_absolute().pointer_events_none().inset_top_px(0.0).inset_bottom_px(0.0)
            .inset_left(Dimension::Percent(left_pct)).width_pct(slot_pct).border_radius(999.0)
            .bg(pal.pill).border(1.0, pal.hairline).box_shadows([BoxShadow::new(0.0, 2.0, 8.0, pal.shadow.into())])
    });

    let mut row = Node::new().style(TypedStyle::row().position_relative().width_pct(100.0).align_items(FlexAlign::Center)).child(pill);
    for (idx, preset) in PRESETS.iter().enumerate() {
        row = row.child(
            Node::new()
                .aria(AriaProps::new().role(AriaRole::Tab).label(preset.name))
                .with(table_fn(|tx, n| { tx.edit::<Interaction>(n).focusable(true).tab_index(Some(0)); }))
                .haptic(PressHaptic::Selection)
                .style(TypedStyle::row().position_relative().z_index(1).flex_grow(1.0).min_width_px(0.0).padding_xy(8.0, 7.0).gap(6.0).align_items(FlexAlign::Center).justify_content(FlexJustify::Center).cursor(CursorKind::Pointer))
                .on_press(move |_| { ctrl.preset_idx.set(idx); ctrl.at_boundary.set(false); ctrl.target_val.set(PRESETS[idx].value); })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if matches!(cx.event().key(), "Enter" | " ") {
                        cx.stop_propagation(); cx.prevent_default();
                        ctrl.preset_idx.set(idx); ctrl.at_boundary.set(false); ctrl.target_val.set(PRESETS[idx].value);
                    }
                })
                .children((
                    Node::new().style(move || TypedStyle::new().width_px(6.0).height_px(6.0).border_radius(3.0).bg(preset.accent).opacity(if ctrl.preset_idx.get() == idx { 1.0 } else { 0.35 })),
                    Text(preset.name).style(move || {
                        let (pal, active) = (Palette::of(use_theme().is_dark()), ctrl.preset_idx.get() == idx);
                        TypedStyle::new().font_size(12.5).font_weight(if active { 600 } else { 500 }).color(if active { pal.ink } else { pal.muted })
                    }),
                )),
        );
    }

    Node::new()
        .aria(AriaProps::new().role(AriaRole::TabList).label("Instrument presets"))
        .style(move || {
            let pal = Palette::of(use_theme().is_dark());
            TypedStyle::new().width_pct(100.0).max_width_px(300.0).padding(4.0).border_radius(999.0).bg(pal.track).border(1.0, pal.hairline)
        })
        .child(row)
}

fn build_dial(ctrl: DialCtrl, dial_ref: NodeRef, dial_box: impl Fn() -> Option<BoxRect> + Copy + 'static, root_box: impl Fn() -> Option<BoxRect> + Copy + 'static) -> Node {
    let drag = StoredValue::new(DialDragState::default());
    let finish = move || {
        let st = drag.get();
        if st.pointer.is_none() { return; }
        let settled = settle_to_detent(st.raw_value);
        drag.set(DialDragState { pointer: None, last_polar: st.last_polar, raw_value: settled });
        ctrl.dial_dragging.set(false);
        ctrl.commit(settled);
        apply_mv(ctrl.dial_angle, settled * 3.6, SpringSpec::snappy(), untrack(|| use_style_env().reduced_motion));
    };

    let mut dial = bind_pointer_end(
        Node::new()
            .node_ref(dial_ref)
            .aria(AriaProps::new().role(AriaRole::Slider).label(move || PRESETS[ctrl.preset_idx.get()].name).value_min(0.0).value_max(100.0).value_now(move || ctrl.target_val.get()))
            .with(focusable_control_modifier())
            .haptic_down(PressHaptic::Impact(ImpactStyle::Light))
            .haptic(move || ctrl.haptic_style())
            .style(move || {
                let (pal, d) = (Palette::of(use_theme().is_dark()), responsive_dial_size(root_box()));
                let v = ctrl.display_val.get().clamp(0.0, 100.0);
                let on_detent = (v - (v / DETENT_STEP).round() * DETENT_STEP).abs() < 0.45;
                let rim = if ctrl.dial_dragging.get() && on_detent { PRESETS[ctrl.preset_idx.get()].glow } else { pal.hairline };
                TypedStyle::row().position_relative().width_px(d).height_px(d).border_radius(d * 0.5)
                    .align_items(FlexAlign::Center).justify_content(FlexJustify::Center).bg(pal.well).border(1.0, rim)
                    .cursor(if ctrl.dial_dragging.get() { CursorKind::Grabbing } else { CursorKind::Grab })
            })
            .on_key(InteractionEvent::KeyDown, move |cx| ctrl.handle_key(cx))
            .on_pointer(InteractionEvent::PointerDown, move |cx| {
                let ev = cx.event();
                if ev.pointer_button() != 0 { return; }
                let Some((polar, _)) = dial_pointer_polar(ev, untrack(dial_box), untrack(|| responsive_dial_size(root_box()))) else { return };
                drag.set(DialDragState { pointer: Some(ev.pointer_id()), last_polar: polar, raw_value: untrack(|| ctrl.target_val.get()) });
                ctrl.dial_dragging.set(true);
                let _ = cx.set_pointer_capture(cx.current_target());
            })
            .on_pointer(InteractionEvent::PointerMove, move |cx| {
                let (ev, mut st) = (cx.event(), drag.get());
                if st.pointer != Some(ev.pointer_id()) { return; }
                if !ev.is_capture() && (ev.pointer_buttons() & 1) == 0 { finish(); return; }
                let Some((polar, radius)) = dial_pointer_polar(ev, untrack(dial_box), untrack(|| responsive_dial_size(root_box()))) else { return };
                if radius < DEAD_ZONE_PX { return; }
                st.raw_value = (st.raw_value + (unwrap_angle_delta(st.last_polar, polar) / TAU) * 100.0).clamp(-22.0, 122.0);
                st.last_polar = polar;
                drag.set(st);
                let logical = apply_magnetic_detent(st.raw_value);
                ctrl.commit(logical);
                let over = if st.raw_value < 0.0 { RubberBandSpec::APPLE.forward(st.raw_value * 3.6, 90.0) * 0.25 }
                    else if st.raw_value > 100.0 { RubberBandSpec::APPLE.forward((st.raw_value - 100.0) * 3.6, 90.0) * 0.25 } else { 0.0 };
                ctrl.dial_angle.set(logical * 3.6 + over);
            }),
        move || drag.get().pointer,
        finish,
    );

    for idx in 0..TICK_COUNT {
        dial = dial.child(Node::new().style(move || {
            let (pal, p) = (Palette::of(use_theme().is_dark()), PRESETS[ctrl.preset_idx.get()]);
            let frac = ctrl.display_val.get().clamp(0.0, 100.0) / 100.0;
            let active = frac > 0.005 && (idx as f32) / (TICK_COUNT as f32) <= frac + 0.001;
            dial_tick_style(idx, TICK_COUNT, responsive_dial_size(root_box()), active, (p.accent, Some(p.glow)), (pal.tick_idle, pal.tick_cardinal))
        }));
    }

    let needle = Node::new()
        .motion_rotate(ctrl.dial_angle)
        .style(TypedStyle::col().position_absolute().inset_top_px(0.0).inset_right_px(0.0).inset_bottom_px(0.0).inset_left_px(0.0).pointer_events_none().align_items(FlexAlign::Center))
        .child(Node::new().style(move || {
            let p = PRESETS[ctrl.preset_idx.get()];
            TypedStyle::new().margin_top(9.0).width_px(4.0).height_px(13.0).border_radius(2.0).bg(p.accent).box_shadows([BoxShadow::new(0.0, 0.0, 8.0, p.glow.into())])
        }));
    let readout = TransitionText::new(
        move || format!("{:.0}", ctrl.display_val.get().clamp(0.0, 100.0).round()),
        ContentTransition::numeric().spring(SpringSpec::snappy()).stagger_ms(22),
    )
    .value(move || f64::from(ctrl.display_val.get().clamp(0.0, 100.0).round()))
    .style(move || {
        TypedStyle::new().font_size((responsive_dial_size(root_box()) * 0.175).clamp(24.0, 38.0))
            .font_weight(700).font_family(MONO_FONT).tabular_nums().color(Palette::of(use_theme().is_dark()).ink)
    });
    let caption = Text(move || { let p = PRESETS[ctrl.preset_idx.get()]; format!("{} · {}", p.name.to_uppercase(), p.unit) })
        .style(move || TypedStyle::new().font_size(10.5).font_weight(600).letter_spacing(1.2).color(Palette::of(use_theme().is_dark()).muted));

    dial.child(
        Node::new()
            .style(move || knob_surface(&Palette::of(use_theme().is_dark()), responsive_dial_size(root_box()) * 0.68, if ctrl.dial_dragging.get() { 0.985 } else { 1.0 }))
            .children((needle, readout, caption)),
    )
}

fn build_slider(ctrl: DialCtrl, slider_ref: NodeRef, slider_box: impl Fn() -> Option<BoxRect> + Copy + 'static, slider_h: ReadSignal<f32>) -> Node {
    let active_ptr = StoredValue::new(None::<u32>);
    let apply_ptr = move |ev: &ValidatedEvent<'_>, elastic: bool| {
        let is_rtl = untrack(|| use_style_env().is_rtl);
        let Some((norm, w)) = slider_norm_from_event(ev, untrack(slider_box), 280.0, is_rtl) else { return };
        ctrl.commit(apply_magnetic_detent((norm * 100.0).clamp(0.0, 100.0)));
        if elastic {
            let over = if norm < 0.0 { norm * w } else if norm > 1.0 { (norm - 1.0) * w } else { 0.0 };
            let d = compute_elastic_deform(if is_rtl { -over } else { over }, w);
            ctrl.elastic_tx.set(d.translate_x);
            ctrl.elastic_sx.set(d.scale_x);
            ctrl.elastic_sy.set(d.scale_y);
        }
    };
    let finish = move || {
        if active_ptr.get().is_some() {
            active_ptr.set(None);
            let settled = settle_to_detent(untrack(|| ctrl.target_val.get()));
            ctrl.commit(settled);
            ctrl.release_elastic();
        }
    };

    let capsule = Node::new()
        .motion_x(ctrl.elastic_tx).motion_scale_x(ctrl.elastic_sx).motion_scale_y(ctrl.elastic_sy)
        .style(move || {
            let pal = Palette::of(use_theme().is_dark());
            TypedStyle::new().width_pct(100.0).height_px(slider_h.get().clamp(10.0, 28.0)).border_radius(999.0)
                .overflow(Overflow::Hidden).bg(pal.track).border(1.0, pal.hairline).pointer_events_none()
        })
        .child(Node::new().style(move || {
            let p = PRESETS[ctrl.preset_idx.get()];
            TypedStyle::new().width_pct(ctrl.display_val.get().clamp(0.0, 100.0)).height_pct(100.0)
                .border_radius(999.0).bg(p.accent).box_shadows([BoxShadow::new(0.0, 0.0, 10.0, p.glow.into())])
        }));

    let hit_track = bind_pointer_end(
        Node::new()
            .node_ref(slider_ref)
            .aria(AriaProps::new().role(AriaRole::Slider).orientation(AriaOrientation::Horizontal)
                .label(move || format!("{} elastic slider", PRESETS[ctrl.preset_idx.get()].name))
                .value_min(0.0).value_max(100.0).value_now(move || ctrl.display_val.get().round()))
            .with(focusable_control_modifier())
            .haptic_down(PressHaptic::Impact(ImpactStyle::Light))
            .haptic(move || ctrl.haptic_style())
            .style(move || TypedStyle::row().flex_grow(1.0).min_width_px(0.0).height_px(36.0).align_items(FlexAlign::Center).cursor(if ctrl.slider_dragging.get() { CursorKind::Grabbing } else { CursorKind::Pointer }))
            .on_key(InteractionEvent::KeyDown, move |cx| ctrl.handle_key(cx))
            .on_pointer(InteractionEvent::PointerDown, move |cx| {
                let (btn, pid) = { let ev = cx.event(); (ev.pointer_button(), ev.pointer_id()) };
                if btn != 0 { return; }
                active_ptr.set(Some(pid));
                ctrl.slider_dragging.set(true);
                let _ = cx.set_pointer_capture(cx.current_target());
                apply_ptr(cx.event(), false);
            })
            .on_pointer(InteractionEvent::PointerMove, move |cx| {
                let ev = cx.event();
                if active_ptr.get() != Some(ev.pointer_id()) { return; }
                if !ev.is_capture() && (ev.pointer_buttons() & 1) == 0 { finish(); return; }
                apply_ptr(ev, true);
            }),
        move || active_ptr.get(),
        finish,
    )
    .child(capsule);

    let cap = |glyph: &'static str, bound: f32| {
        Text(glyph).style(move || {
            let pal = Palette::of(use_theme().is_dark());
            let hit = (ctrl.display_val.get() - bound).abs() < 0.6;
            TypedStyle::new().width_px(16.0).font_size(14.0).font_weight(600).font_family(MONO_FONT)
                .color(if hit { PRESETS[ctrl.preset_idx.get()].accent } else { pal.muted })
        })
    };

    Node::new()
        .style(TypedStyle::row().width_pct(100.0).max_width_px(340.0).gap(10.0).align_items(FlexAlign::Center))
        .children((cap("−", 0.0), hit_track, cap("+", 100.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_tables::tables::register_core_tables;
    use nativeview_view::ReactiveSurface;

    #[test]
    fn angle_unwrapping_is_continuous_across_pi_seam_and_full_turns() {
        assert!((unwrap_angle_delta(PI - 0.1, -PI + 0.1) - 0.2).abs() < 1e-5);
        assert!((unwrap_angle_delta(-PI + 0.15, PI - 0.15) + 0.3).abs() < 1e-5);
        let (mut total, mut prev) = (0.0_f32, -PI);
        for i in 1..=72 {
            let w = (-PI + (i as f32 / 72.0) * TAU + PI).rem_euclid(TAU) - PI;
            total += unwrap_angle_delta(prev, w);
            prev = w;
        }
        assert!((total - TAU).abs() < 1e-3);
        assert_eq!(unwrap_angle_delta(f32::NAN, 1.0), 0.0);
        assert_eq!(unwrap_angle_delta(0.5, f32::INFINITY), 0.0);
    }

    #[test]
    fn detent_pull_snapping_crossing_and_boundary_detection() {
        assert_eq!(detect_detent_crossing(12.0, 13.0), Some(3));
        assert_eq!(detect_detent_crossing(13.0, 14.0), None);
        assert_eq!(detect_detent_crossing(26.0, 22.0), Some(4));
        assert_eq!(detect_detent_crossing(f32::NAN, 10.0), None);
        let pulled = apply_magnetic_detent(20.6);
        assert!(pulled > 20.0 && pulled < 20.6);
        assert_eq!((settle_to_detent(21.5), settle_to_detent(22.4), settle_to_detent(-10.0), settle_to_detent(120.0)), (20.0, 22.0, 0.0, 100.0));
        assert_eq!((detect_boundary_hit(2.0, 0.0), detect_boundary_hit(0.0, 0.0), detect_boundary_hit(98.0, 100.0), detect_boundary_hit(100.0, 100.0)), (Some(false), None, Some(true), None));
    }

    #[test]
    fn elastic_overdrag_is_symmetric_bounded_and_nan_safe() {
        let (l, r) = (compute_elastic_deform(-120.0, 300.0), compute_elastic_deform(120.0, 300.0));
        assert!((l.translate_x + r.translate_x).abs() < 1e-5 && (l.scale_x - r.scale_x).abs() < 1e-5 && (l.scale_y - r.scale_y).abs() < 1e-5);
        assert!(r.translate_x > 0.0 && r.scale_x > 1.0 && r.scale_x <= 1.08 && r.scale_y < 1.0 && r.scale_y >= 0.84);
        let ext = compute_elastic_deform(50_000.0, 0.0);
        assert!(ext.translate_x.is_finite() && ext.scale_x <= 1.08 + 1e-5 && ext.scale_y >= 0.84 - 1e-5);
        assert_eq!((compute_elastic_deform(0.0, 300.0), compute_elastic_deform(f32::NAN, 300.0)), (ElasticDeform::REST, ElasticDeform::REST));
    }

    #[test]
    fn keyboard_stepping_and_responsive_sizing_cover_all_edges() {
        assert_eq!((apply_key_step(50.0, "ArrowRight", false, false), apply_key_step(50.0, "ArrowLeft", false, false)), (Some(51.0), Some(49.0)));
        assert_eq!((apply_key_step(50.0, "ArrowRight", true, false), apply_key_step(50.0, "ArrowRight", false, true)), (Some(60.0), Some(49.0)));
        assert_eq!((apply_key_step(50.0, "ArrowUp", false, true), apply_key_step(50.0, "ArrowDown", true, false)), (Some(51.0), Some(40.0)));
        assert_eq!((apply_key_step(50.0, "PageUp", false, false), apply_key_step(50.0, "PageDown", false, false)), (Some(60.0), Some(40.0)));
        assert_eq!((apply_key_step(50.0, "Home", false, false), apply_key_step(50.0, "End", false, false)), (Some(0.0), Some(100.0)));
        assert_eq!((apply_key_step(99.0, "PageUp", false, false), apply_key_step(2.0, "PageDown", false, false), apply_key_step(50.0, "Enter", false, false)), (Some(100.0), Some(0.0), None));
        assert!(responsive_dial_size(None).is_finite() && responsive_dial_size(Some((0.0, 0.0, 0.0, 0.0))).is_finite() && responsive_dial_size(Some((0.0, 0.0, f32::NAN, 520.0))).is_finite());
        let (sq, compact) = (responsive_dial_size(Some((0.0, 0.0, 520.0, 520.0))), responsive_dial_size(Some((0.0, 0.0, 240.0, 260.0))));
        assert!(sq > compact && compact >= 104.0 && sq <= 224.0);
    }

    #[test]
    fn mounts_preview_and_view_on_reactive_surface_without_panics() {
        register_core_tables();
        let mut prev = ReactiveSurface::new(SurfaceId::from_raw_or_null(41), preview);
        prev.reconcile(FrameId(1));
        assert!(prev.store().live_nodes().count() > 20);
        let mut live = ReactiveSurface::new(SurfaceId::from_raw_or_null(42), view);
        live.reconcile(FrameId(1));
        assert!(live.store().live_nodes().count() > 40);
    }
}
