//! Fluid Sheet & Island Morph demo: a coordinated Dynamic Island Live Activity capsule and a
//! 1:1 rubber-band draggable multi-detent bottom sheet with velocity-projected spring handoff.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent, ValidatedEvent};
use nativeview_glass::{GlassSpec, NodeGlassExt};
use nativeview_haptics::{NodeHapticExt, PressHaptic};
use nativeview_motion::value::{
    Extrapolation, ScalarMapping, use_derived_scalar, use_motion_value, with_spring,
};
use nativeview_motion::{AnimationSpec, NodeMotionExt, TransitionProperty, TransitionSpec};
use nativeview_physics::{RubberBandSpec, SpringSpec, VelocityTracker, VelocityTrackerConfig};
use nativeview_reactive::{LocalSignal, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, AriaTriState, Interaction, PointerEvents, TouchAction, UserSelect,
};
use nativeview_ui::use_theme;
use nativeview_view::{
    AnyView, AriaProps, EventCx, IntoAnyView, Node, Text, View, table_fn, use_node_rect,
    use_node_ref,
};

const DEFAULT_STAGE: (f32, f32) = (390.0, 740.0);
const OVERDRAG_SKIRT: f32 = 128.0;
const MAX_TOP_OVERDRAG: f32 = 104.0;
const MAX_BOTTOM_OVERDRAG: f32 = 68.0;
const MAX_SCRIM_ALPHA: f32 = 0.42;
const MIN_STAGE_SCALE: f32 = 0.968;
const FLICK_VELOCITY: f32 = 480.0;
const FAST_FLICK_VELOCITY: f32 = 1350.0;
const VELOCITY_PROJECTION_S: f32 = 0.22;
const ISLAND_BG: ColorRgba = ColorRgba::rgb(0x0B, 0x0F, 0x1A);
const ISLAND_RIM: ColorRgba = ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0x22);
const EMERALD: ColorRgba = ColorRgba::rgb(0x22, 0xC5, 0x5E);
const EMERALD_SOFT: ColorRgba = ColorRgba::rgb(0x34, 0xD3, 0x99);
const AMBER: ColorRgba = ColorRgba::rgb(0xF5, 0x9E, 0x0B);
const ACCENT_BLUE: ColorRgba = ColorRgba::rgb(0x25, 0x63, 0xEB);

#[inline] fn sheet_spring() -> SpringSpec { SpringSpec::from_damping_ratio(0.86, 0.42) }
#[inline] fn island_spring() -> SpringSpec { SpringSpec::from_damping_ratio(0.82, 0.38) }

/// Resting snap positions of the draggable bottom sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FluidSheetDetent {
    /// Compact resting bar (~18% stage height) exposing the grabber and quick detent pills.
    Peek = 0,
    /// Mid-height boarding details card (~54% stage height).
    Half = 1,
    /// Expanded boarding pass and gate checklist (~86% stage height).
    Full = 2,
}

impl FluidSheetDetent {
    /// All detents ordered from lowest to highest.
    pub const ALL: [Self; 3] = [Self::Peek, Self::Half, Self::Full];
    /// Display label for quick-jump detent pills.
    #[must_use] pub const fn label(self) -> &'static str { match self { Self::Peek => "Peek", Self::Half => "Half", Self::Full => "Full" } }
    /// Approximate stage height percentage exposed to assistive technologies.
    #[must_use] pub const fn percent(self) -> f32 { match self { Self::Peek => 18.0, Self::Half => 54.0, Self::Full => 86.0 } }
    /// Steps one detent higher, clamping at [`Self::Full`].
    #[must_use] pub const fn step_up(self) -> Self { match self { Self::Peek => Self::Half, Self::Half | Self::Full => Self::Full } }
    /// Steps one detent lower, clamping at [`Self::Peek`].
    #[must_use] pub const fn step_down(self) -> Self { match self { Self::Full => Self::Half, Self::Half | Self::Peek => Self::Peek } }
}

/// Computes `(peek_h, half_h, full_h)` in logical px with strict ordering and Island clearance.
#[must_use]
pub(crate) fn detent_heights(stage_h: f32) -> (f32, f32, f32) {
    let h = if stage_h.is_finite() { stage_h.clamp(280.0, 2000.0) } else { DEFAULT_STAGE.1 };
    let full = (h * 0.86).min(h - 62.0).max(204.0);
    let half = (h * 0.54).clamp(150.0, (full - 44.0).max(150.0));
    ((h * 0.18).clamp(96.0, (half - 40.0).max(96.0)), half, full)
}

#[must_use]
pub(crate) fn detent_translate_y(detent: FluidSheetDetent, stage_h: f32) -> f32 {
    let (peek_h, half_h, full_h) = detent_heights(stage_h);
    match detent { FluidSheetDetent::Full => 0.0, FluidSheetDetent::Half => (full_h - half_h).max(0.0), FluidSheetDetent::Peek => (full_h - peek_h).max(0.0) }
}

#[must_use]
pub(crate) fn apply_sheet_rubber_band(raw_y: f32, stage_h: f32) -> f32 {
    let (max_y, vp) = (detent_translate_y(FluidSheetDetent::Peek, stage_h), (stage_h * 0.35).max(160.0));
    if raw_y < 0.0 { RubberBandSpec::APPLE.forward(raw_y, vp).max(-MAX_TOP_OVERDRAG) }
    else if raw_y > max_y { max_y + RubberBandSpec::APPLE.forward(raw_y - max_y, vp).min(MAX_BOTTOM_OVERDRAG) }
    else { raw_y }
}

#[must_use]
pub(crate) fn invert_sheet_rubber_band(visual_y: f32, stage_h: f32) -> f32 {
    let (max_y, vp) = (detent_translate_y(FluidSheetDetent::Peek, stage_h), (stage_h * 0.35).max(160.0));
    if visual_y < 0.0 { RubberBandSpec::APPLE.inverse(visual_y, vp) }
    else if visual_y > max_y { max_y + RubberBandSpec::APPLE.inverse(visual_y - max_y, vp) }
    else { visual_y }
}

#[must_use]
pub(crate) fn sheet_progress(y: f32, stage_h: f32) -> f32 {
    let max_y = detent_translate_y(FluidSheetDetent::Peek, stage_h);
    if max_y <= 1e-3 { 0.0 } else { (1.0 - y / max_y).clamp(0.0, 1.0) }
}

#[inline] fn scrim_alpha_for_y(y: f32, stage_h: f32) -> f32 { sheet_progress(y, stage_h) * MAX_SCRIM_ALPHA }
#[inline] fn stage_scale_for_y(y: f32, stage_h: f32) -> f32 { 1.0 - ((sheet_progress(y, stage_h) - 0.45) / 0.55).clamp(0.0, 1.0) * (1.0 - MIN_STAGE_SCALE) }
fn nearest_detent_for_y(y: f32, stage_h: f32) -> FluidSheetDetent {
    FluidSheetDetent::ALL.into_iter().min_by(|&a, &b| (y - detent_translate_y(a, stage_h)).abs().total_cmp(&(y - detent_translate_y(b, stage_h)).abs())).unwrap_or(FluidSheetDetent::Peek)
}

#[must_use]
pub(crate) fn select_target_detent(current_y: f32, velocity_y: f32, start_detent: FluidSheetDetent, stage_h: f32) -> FluidSheetDetent {
    let v = if velocity_y.is_finite() { velocity_y } else { 0.0 };
    let projected = nearest_detent_for_y(current_y + v * VELOCITY_PROJECTION_S, stage_h);
    if v <= -FAST_FLICK_VELOCITY { FluidSheetDetent::Full }
    else if v >= FAST_FLICK_VELOCITY { FluidSheetDetent::Peek }
    else if v <= -FLICK_VELOCITY { let s = start_detent.step_up(); if (projected as u8) > (s as u8) { projected } else { s } }
    else if v >= FLICK_VELOCITY { let s = start_detent.step_down(); if (projected as u8) < (s as u8) { projected } else { s } }
    else { projected }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyboardAction { ToggleIsland, CollapseIsland, StepSheet(FluidSheetDetent) }

#[must_use]
pub(crate) fn handle_stage_key(key: &str, island_expanded: bool, detent: FluidSheetDetent) -> Option<KeyboardAction> {
    match key {
        " " | "Spacebar" | "i" | "I" => Some(KeyboardAction::ToggleIsland),
        "Escape" if island_expanded => Some(KeyboardAction::CollapseIsland),
        "Escape" if detent != FluidSheetDetent::Peek => Some(KeyboardAction::StepSheet(FluidSheetDetent::Peek)),
        "ArrowUp" if detent != FluidSheetDetent::Full => Some(KeyboardAction::StepSheet(detent.step_up())),
        "ArrowDown" if detent != FluidSheetDetent::Peek => Some(KeyboardAction::StepSheet(detent.step_down())),
        _ => None,
    }
}

#[inline] fn sheet_glass_tint(dark: bool) -> ColorRgba { if dark { ColorRgba::rgba(0x0F, 0x17, 0x2A, 0xD8) } else { ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0xDC) } }
#[inline] fn sheet_rim(dark: bool) -> ColorRgba { if dark { ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0x22) } else { ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0xE6) } }
#[inline] fn active_pill_colors(dark: bool) -> (ColorRgba, ColorRgba) { if dark { (ColorRgba::rgb(0xF8, 0xFA, 0xFC), ColorRgba::rgb(0x0F, 0x17, 0x2A)) } else { (ColorRgba::rgb(0x0F, 0x17, 0x2A), ColorRgba::WHITE) } }
#[inline] fn focus_ring(s: TypedStyle) -> TypedStyle { s.on_focus_visible_with(|f| f.outline_width(2.0).outline_color(ACCENT_BLUE).outline_offset(2.0)) }

fn interactive_btn(a11y: &'static str, stop_ptr: bool, pressed: Option<Rc<dyn Fn() -> bool>>, on_press: impl Fn() + 'static) -> Node {
    let mut aria = AriaProps::new().role(AriaRole::Button).label(a11y);
    if let Some(p) = pressed { aria = aria.pressed(move || Some(AriaTriState::from(p()))); }
    let mut n = Node::new().aria(aria).with(table_fn(|tx, id| { tx.edit::<Interaction>(id).focusable(true).tab_index(Some(0)); }))
        .haptic(PressHaptic::Selection).on_press(move |cx| { cx.stop_propagation(); on_press(); });
    if stop_ptr { n = n.on_pointer(InteractionEvent::PointerDown, |cx| cx.stop_propagation()); }
    n
}

struct DragSession { pointer_id: Option<u32>, start_pointer_y: f32, last_pointer_y: f32, start_raw_y: f32, start_detent: FluidSheetDetent, tracker: VelocityTracker }
impl Default for DragSession {
    fn default() -> Self {
        Self { pointer_id: None, start_pointer_y: 0.0, last_pointer_y: 0.0, start_raw_y: 0.0, start_detent: FluidSheetDetent::Peek, tracker: VelocityTracker::new(VelocityTrackerConfig::DRAG) }
    }
}

/// Compact zero-CPU gallery preview for the Fluid Sheet & Island demo.
#[must_use]
pub fn preview() -> AnyView {
    let (ink, muted, line) = (ColorRgba::rgb(0x0F, 0x17, 0x2A), ColorRgba::rgb(0x64, 0x74, 0x8B), ColorRgba::rgb(0xE2, 0xE8, 0xF0));
    let (sq, flat) = (CornerSpec::new(20.0, CornerKind::Squircle), CornerSpec::new(0.0, CornerKind::Round));
    Node::new()
        .style(TypedStyle::col().position_relative().width_pct(100.0).height_pct(100.0).min_height_px(184.0)
            .bg(ColorRgba::rgb(0xF1, 0xF5, 0xF9)).overflow_clip().align_items(FlexAlign::Center).padding_top(12.0).padding_x(14.0).gap(10.0))
        .children((
            Node::new().style(TypedStyle::row().height_px(26.0).padding_xy(11.0, 0.0).gap(7.0).bg(ISLAND_BG).border_radius(13.0).border_width(1.0).border_color(ISLAND_RIM).align_items(FlexAlign::Center)).children((
                Node::new().style(TypedStyle::new().width_px(6.0).height_px(6.0).border_radius(3.0).bg(EMERALD)),
                Text("LX 182 · Boarding").style(TypedStyle::new().font_size(10.5).font_weight(600).color(ColorRgba::WHITE)),
                Text("14m").style(TypedStyle::new().font_size(10.5).font_weight(600).color(EMERALD_SOFT)),
            )),
            Node::new().style(TypedStyle::col().width_pct(100.0).padding_xy(12.0, 10.0).gap(4.0).bg(ColorRgba::WHITE).border_radius(12.0).border_width(1.0).border_color(line)).children((
                Node::new().style(TypedStyle::row().justify_content(FlexJustify::SpaceBetween)).children((
                    Text("ZRH → LHR").style(TypedStyle::new().font_size(12.5).font_weight(700).color(ink)),
                    Text("Gate B14").style(TypedStyle::new().font_size(11.0).font_weight(600).color(muted)),
                )),
                Text("Seat 4A · Priority Boarding").style(TypedStyle::new().font_size(10.5).color(muted)),
            )),
            Node::new().style(TypedStyle::col().position_absolute().inset_bottom_px(0.0).inset_left_px(8.0).inset_right_px(8.0).height_px(68.0).padding_xy(14.0, 9.0).gap(6.0).bg(ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0xF2)).corners(sq, sq, flat, flat).border_width(1.0).border_color(line).align_items(FlexAlign::Center)).children((
                Node::new().style(TypedStyle::new().width_px(32.0).height_px(4.0).border_radius(2.0).bg(ColorRgba::rgba(0x64, 0x74, 0x8B, 0x58))),
                Node::new().style(TypedStyle::row().width_pct(100.0).justify_content(FlexJustify::SpaceBetween).align_items(FlexAlign::Center)).children((
                    Text("Boarding Details").style(TypedStyle::new().font_size(12.0).font_weight(600).color(ink)),
                    Text("Peek · Half · Full").style(TypedStyle::new().font_size(10.0).font_weight(500).color(muted)),
                )),
            )),
        ))
        .into_any_view()
}

/// Full interactive Fluid Sheet & Island Morph demo view.
#[must_use]
pub fn view() -> AnyView {
    let stage_ref = use_node_ref();
    let stage_rect = use_node_rect(stage_ref);
    let stage_size = move || stage_rect.get().map_or(DEFAULT_STAGE, |r| (
        if r.width.is_finite() && r.width > 120.0 { r.width } else { DEFAULT_STAGE.0 },
        if r.height.is_finite() && r.height > 180.0 { r.height } else { DEFAULT_STAGE.1 },
    ));

    let island_expanded = LocalSignal::new(false);
    let island_muted = LocalSignal::new(false);
    let detent = LocalSignal::new(FluidSheetDetent::Peek);
    let is_dragging = LocalSignal::new(false);
    let upgraded_seat = LocalSignal::new(false);
    let perks = LocalSignal::new([true, false, false]);

    let island_morph = use_motion_value(0.0);
    let compact_op = use_derived_scalar(island_morph, ScalarMapping::interpolate(&[0.0, 0.35], &[1.0, 0.0], Extrapolation::Clamp));
    let expanded_op = use_derived_scalar(island_morph, ScalarMapping::interpolate(&[0.25, 0.95], &[0.0, 1.0], Extrapolation::Clamp));
    let expanded_sc = use_derived_scalar(island_morph, ScalarMapping::interpolate(&[0.0, 1.0], &[0.94, 1.0], Extrapolation::Clamp));

    let sheet_y = use_motion_value(detent_translate_y(FluidSheetDetent::Peek, DEFAULT_STAGE.1));
    let scrim_op = use_motion_value(0.0);
    let stage_sc = use_motion_value(1.0);
    let drag_session = Rc::new(RefCell::new(DragSession::default()));

    let animate_sheet = move |target: FluidSheetDetent, vel_y: f32| {
        if target == FluidSheetDetent::Full && untrack(|| island_expanded.get()) {
            island_expanded.set(false);
            island_morph.animate(with_spring(0.0, island_spring()));
        }
        let (_, stage_h) = untrack(stage_size);
        let max_y = detent_translate_y(FluidSheetDetent::Peek, stage_h).max(1.0);
        let (ty, sp) = (detent_translate_y(target, stage_h), sheet_spring());
        detent.set(target);
        sheet_y.animate(with_spring(ty, sp).with_velocity(vel_y));
        scrim_op.animate(with_spring(scrim_alpha_for_y(ty, stage_h), sp).with_velocity((-vel_y / max_y) * MAX_SCRIM_ALPHA));
        stage_sc.animate(with_spring(stage_scale_for_y(ty, stage_h), sp));
    };

    let set_island = move |next: bool| {
        if next && untrack(|| detent.get()) == FluidSheetDetent::Full {
            animate_sheet(FluidSheetDetent::Half, 0.0);
        }
        island_expanded.set(next);
        island_morph.animate(with_spring(if next { 1.0 } else { 0.0 }, island_spring()));
    };

    create_effect(move || {
        let (_, stage_h) = stage_size();
        if untrack(|| is_dragging.get()) { return; }
        let y = detent_translate_y(untrack(|| detent.get()), stage_h);
        sheet_y.set(y);
        scrim_op.set(scrim_alpha_for_y(y, stage_h));
        stage_sc.set(stage_scale_for_y(y, stage_h));
    });

    let island = Node::new()
        .test_id("fluid-island")
        .aria(AriaProps::new().role(AriaRole::Region).label("Dynamic Island Live Activity").expanded(move || Some(AriaTriState::from(island_expanded.get()))))
        .with(table_fn(|tx, id| { tx.edit::<Interaction>(id).focusable(true).tab_index(Some(0)); }))
        .haptic(PressHaptic::Selection)
        .on_press(move |cx| { cx.stop_propagation(); set_island(!untrack(|| island_expanded.get())); })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if matches!(cx.event().key(), "Enter" | " ") { cx.prevent_default(); cx.stop_propagation(); set_island(!untrack(|| island_expanded.get())); }
        })
        .transition([
            TransitionSpec::spring(TransitionProperty::Width, island_spring()),
            TransitionSpec::spring(TransitionProperty::Height, island_spring()),
            TransitionSpec::spring(TransitionProperty::BorderRadius, island_spring()),
            TransitionSpec::spring(TransitionProperty::Padding, island_spring()),
        ])
        .style(move || {
            let (stage_w, _) = stage_size();
            let exp = island_expanded.get();
            let w = if exp { 344.0_f32.min((stage_w - 24.0).max(248.0)) } else { 216.0_f32.min((stage_w - 32.0).max(188.0)) };
            let mut s = focus_ring(TypedStyle::new().position_relative().width_px(w).height_px(if exp { 172.0 } else { 38.0 })
                .border_radius(if exp { 30.0 } else { 19.0 }).bg(ISLAND_BG).border_width(1.0).border_color(ISLAND_RIM)
                .overflow_clip().pointer_events(PointerEvents::Auto).cursor(CursorKind::Pointer).user_select(UserSelect::None));
            if let Some(sh) = use_theme().elevation.modal { s = s.box_shadows([sh]); }
            s
        })
        .children((
            Node::new().motion_opacity(compact_op)
                .style(move || {
                    let mut s = TypedStyle::row().position_absolute().inset_top_px(0.0).inset_left_px(0.0).inset_right_px(0.0).height_px(38.0).padding_x(14.0).align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween);
                    if island_expanded.get() { s = s.pointer_events_none(); }
                    s
                })
                .children((
                    Node::new().style(TypedStyle::row().gap(8.0).align_items(FlexAlign::Center)).children((
                        live_dot(7.0, island_muted),
                        Text("LX 182 · Boarding").style(TypedStyle::new().font_size(12.5).font_weight(600).color(ColorRgba::WHITE)),
                    )),
                    Text("14m").style(move || TypedStyle::new().font_size(12.0).font_weight(700).color(if island_muted.get() { AMBER } else { EMERALD_SOFT })),
                )),
            Node::new().motion_opacity(expanded_op).motion_scale(expanded_sc)
                .style(move || {
                    let mut s = TypedStyle::col().position_absolute().inset_top_px(0.0).inset_left_px(0.0).inset_right_px(0.0).height_px(172.0).padding_xy(18.0, 15.0).justify_content(FlexJustify::SpaceBetween);
                    if !island_expanded.get() { s = s.pointer_events_none(); }
                    s
                })
                .children((
                    Node::new().style(TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)).children((
                        Node::new().style(TypedStyle::row().gap(8.0).align_items(FlexAlign::Center)).children((
                            live_dot(8.0, island_muted),
                            Text("SWISS · LX 182").style(TypedStyle::new().font_size(12.0).font_weight(700).color(ColorRgba::WHITE)),
                        )),
                        Text(move || if island_muted.get() { "Alerts muted" } else { "Boarding · 14m" })
                            .style(move || TypedStyle::new().font_size(11.5).font_weight(600).color(if island_muted.get() { AMBER } else { EMERALD_SOFT })),
                    )),
                    Node::new().style(TypedStyle::row().gap(10.0).align_items(FlexAlign::Center)).children((
                        Text("ZRH").style(TypedStyle::new().font_size(18.0).font_weight(700).color(ColorRgba::WHITE)),
                        Node::new().style(TypedStyle::row().flex_grow(1.0).height_px(4.0).border_radius(2.0).bg(ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0x22)).overflow_clip())
                            .child(Node::new().style(TypedStyle::new().width_pct(68.0).height_pct(100.0).border_radius(2.0).bg(EMERALD))),
                        Text("LHR").style(TypedStyle::new().font_size(18.0).font_weight(700).color(ColorRgba::WHITE)),
                    )),
                    Node::new().style(TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)).children((
                        Text(move || format!("Gate B14 · Seat {}", if upgraded_seat.get() { "1A" } else { "4A" })).style(TypedStyle::new().font_size(12.0).color(ColorRgba::rgba(0xE2, 0xE8, 0xF0, 0xCC))),
                        Node::new().style(TypedStyle::row().gap(8.0)).children((
                            island_action_pill("Mute alerts", move || if island_muted.get() { "Unmute" } else { "Mute" }, move || island_muted.get(), move || island_muted.set(!untrack(|| island_muted.get()))),
                            island_action_pill("Collapse Dynamic Island", || "Collapse", || false, move || set_island(false)),
                        )),
                    )),
                )),
        ));

    let workspace = Node::new().motion_scale(stage_sc)
        .style(move || {
            let (stage_w, stage_h) = stage_size();
            let compact = stage_h < 460.0;
            TypedStyle::col().width_pct(100.0).max_width_px(440.0_f32.min(stage_w)).padding_top(if compact { 60.0 } else { 72.0 }).padding_x(18.0).gap(if compact { 10.0 } else { 14.0 })
        })
        .children((
            Node::new().style(TypedStyle::col().gap(2.0)).children((
                Text("Zurich → London").style(move || TypedStyle::new().font_size(22.0).font_weight(700).letter_spacing(-0.4).color(use_theme().text.primary)),
                Text("SWISS LX 182 · Today, 14:25").style(move || TypedStyle::new().font_size(13.0).color(use_theme().text.secondary)),
            )),
            Node::new()
                .style(move || {
                    let t = use_theme();
                    let mut s = TypedStyle::col().padding(16.0).gap(12.0).bg(t.surface.base).border_radius(18.0).border_width(1.0).border_color(t.border.default);
                    if let Some(sh) = t.elevation.raised { s = s.box_shadows([sh]); }
                    s
                })
                .children((
                    Node::new().style(TypedStyle::row().justify_content(FlexJustify::SpaceBetween).align_items(FlexAlign::Center)).children((
                        flight_endpoint("ZRH", "14:25", FlexAlign::FlexStart),
                        Text("1h 50m").style(move || { let t = use_theme(); TypedStyle::new().font_size(11.5).font_weight(600).padding_xy(9.0, 4.0).border_radius(999.0).bg(t.surface.subtle).color(t.text.secondary) }),
                        flight_endpoint("LHR", "15:15", FlexAlign::FlexEnd),
                    )),
                    Node::new().style(move || TypedStyle::new().width_pct(100.0).height_px(1.0).bg(use_theme().border.subtle)),
                    Node::new().style(TypedStyle::row().justify_content(FlexJustify::SpaceBetween)).children((
                        meta_column("GATE", || "B14"),
                        meta_column("SEAT", move || if upgraded_seat.get() { "1A" } else { "4A" }),
                        meta_column("BOARDING", || "13:55"),
                    )),
                )),
            Node::new().style(TypedStyle::row().gap(10.0)).children((
                action_card("Toggle Live Activity", "Live Activity", move || if island_expanded.get() { "Expanded" } else { "Compact" }, false, move || set_island(!untrack(|| island_expanded.get()))),
                action_card("Open boarding details", "Open boarding details", move || detent.get().label(), true, move || {
                    let next = match untrack(|| detent.get()) { FluidSheetDetent::Peek => FluidSheetDetent::Half, FluidSheetDetent::Half => FluidSheetDetent::Full, FluidSheetDetent::Full => FluidSheetDetent::Half };
                    animate_sheet(next, 0.0);
                }),
            )),
        ));

    let scrim = Node::new().test_id("fluid-sheet-scrim").motion_opacity(scrim_op).z_index(Some(10))
        .on_press(move |_| {
            if untrack(|| island_expanded.get()) { set_island(false); }
            animate_sheet(FluidSheetDetent::Peek, 0.0);
        })
        .style(move || {
            let mut s = TypedStyle::new().position_absolute().inset_top_px(0.0).inset_right_px(0.0).inset_bottom_px(0.0).inset_left_px(0.0).bg(ColorRgba::rgb(0x02, 0x06, 0x17));
            if detent.get() == FluidSheetDetent::Peek && !is_dragging.get() && !island_expanded.get() { s = s.pointer_events_none(); }
            s
        });

    let drag_down = {
        let drag = Rc::clone(&drag_session);
        move |cx: &mut EventCx<'_, ValidatedEvent<'_>>| {
            if cx.event().pointer_button() != 0 { return; }
            let ((_, stage_h), cur_y) = (untrack(stage_size), sheet_y.get());
            sheet_y.cancel(); scrim_op.cancel(); stage_sc.cancel();
            let _ = cx.set_pointer_capture(cx.current_target());
            let mut d = drag.borrow_mut();
            d.pointer_id = Some(cx.event().pointer_id());
            d.start_pointer_y = cx.event().y(); d.last_pointer_y = cx.event().y();
            d.start_raw_y = invert_sheet_rubber_band(cur_y, stage_h);
            d.start_detent = nearest_detent_for_y(cur_y, stage_h);
            d.tracker.start(cx.event().timestamp().0 / 1000);
            is_dragging.set(true);
        }
    };
    let drag_move = {
        let drag = Rc::clone(&drag_session);
        move |cx: &mut EventCx<'_, ValidatedEvent<'_>>| {
            let mut d = drag.borrow_mut();
            if d.pointer_id != Some(cx.event().pointer_id()) { return; }
            let ((_, stage_h), py, ts_ms) = (untrack(stage_size), cx.event().y(), cx.event().timestamp().0 / 1000);
            let (dy, total_dy) = (py - d.last_pointer_y, py - d.start_pointer_y);
            d.last_pointer_y = py; d.tracker.record_at(dy, ts_ms);
            let vy = apply_sheet_rubber_band(d.start_raw_y + total_dy, stage_h);
            sheet_y.set_at(vy, ts_ms); scrim_op.set(scrim_alpha_for_y(vy, stage_h)); stage_sc.set(stage_scale_for_y(vy, stage_h));
        }
    };
    let finish_drag = move |drag: &Rc<RefCell<DragSession>>, cx: &mut EventCx<'_, ValidatedEvent<'_>>, cancel: bool| {
        let mut d = drag.borrow_mut();
        if d.pointer_id != Some(cx.event().pointer_id()) { return; }
        d.pointer_id = None;
        let _ = cx.release_pointer_capture(cx.current_target());
        let (vel_y, start) = (if cancel { 0.0 } else { d.tracker.velocity_at(cx.event().timestamp().0 / 1000) }, d.start_detent);
        drop(d);
        let next = select_target_detent(sheet_y.get(), vel_y, start, untrack(stage_size).1);
        is_dragging.set(false);
        animate_sheet(next, vel_y);
    };

    let (sq, flat) = (CornerSpec::new(28.0, CornerKind::Squircle), CornerSpec::new(0.0, CornerKind::Round));
    let sheet = Node::new()
        .test_id("fluid-sheet").motion_y(sheet_y)
        .glass(move || Some(GlassSpec::tinted(sheet_glass_tint(use_theme().is_dark())).continuous_corners(true).refraction(0.45).specular(0.75)))
        .on_pointer(InteractionEvent::PointerDown, drag_down)
        .on_pointer(InteractionEvent::PointerMove, drag_move)
        .on_pointer(InteractionEvent::PointerUp, { let d = Rc::clone(&drag_session); move |cx| finish_drag(&d, cx, false) })
        .on_pointer(InteractionEvent::PointerCancel, { let d = Rc::clone(&drag_session); move |cx| finish_drag(&d, cx, true) })
        .on_pointer(InteractionEvent::LostPointerCapture, { let d = Rc::clone(&drag_session); move |cx| finish_drag(&d, cx, true) })
        .style(move || {
            let (stage_w, stage_h) = stage_size();
            let (_, _, full_h) = detent_heights(stage_h);
            let t = use_theme();
            let mut s = TypedStyle::col().width_pct(100.0).max_width_px(480.0_f32.min(stage_w))
                .height_px(full_h + OVERDRAG_SKIRT).padding_top(10.0).padding_x(18.0).padding_bottom(OVERDRAG_SKIRT + 18.0)
                .gap(14.0).bg(sheet_glass_tint(t.is_dark())).corners(sq, sq, flat, flat).border_width(1.0).border_color(sheet_rim(t.is_dark()))
                .pointer_events(PointerEvents::Auto).touch_action(TouchAction::NONE).user_select(UserSelect::None)
                .cursor(if is_dragging.get() { CursorKind::Grabbing } else { CursorKind::Grab });
            if let Some(sh) = t.elevation.modal { s = s.box_shadows([sh]); }
            s
        })
        .children((
            Node::new().style(TypedStyle::col().gap(10.0).align_items(FlexAlign::Center)).children((
                Node::new().test_id("fluid-sheet-handle")
                    .aria(AriaProps::new().role(AriaRole::Slider).label("Boarding details sheet height").orientation(AriaOrientation::Vertical).value_min(18.0).value_max(86.0).value_now(move || Some(detent.get().percent())))
                    .with(table_fn(|tx, id| { tx.edit::<Interaction>(id).focusable(true).tab_index(Some(0)); }))
                    .transition(TransitionSpec::spring(TransitionProperty::Width, island_spring()))
                    .style(move || {
                        let (dark, d) = (use_theme().is_dark(), is_dragging.get());
                        let bg = match (dark, d) {
                            (true, true) => ColorRgba::rgba(0xF8, 0xFA, 0xFC, 0xD8), (true, false) => ColorRgba::rgba(0xCB, 0xD5, 0xE1, 0x66),
                            (false, true) => ColorRgba::rgb(0x0F, 0x17, 0x2A), (false, false) => ColorRgba::rgba(0x64, 0x74, 0x8B, 0x58),
                        };
                        focus_ring(TypedStyle::new().width_px(if d { 48.0 } else { 38.0 }).height_px(4.5).border_radius(3.0).bg(bg))
                    }),
                Node::new().style(TypedStyle::row().width_pct(100.0).align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)).children((
                    Text("Boarding Details").style(move || TypedStyle::new().font_size(15.5).font_weight(700).color(use_theme().text.primary)),
                    Node::new().style(TypedStyle::row().gap(6.0)).children((
                        detent_pill(FluidSheetDetent::Peek, detent, animate_sheet),
                        detent_pill(FluidSheetDetent::Half, detent, animate_sheet),
                        detent_pill(FluidSheetDetent::Full, detent, animate_sheet),
                    )),
                )),
            )),
            Node::new().style(TypedStyle::col().gap(8.0)).children((
                section_label("SEAT PREFERENCE"),
                Node::new().style(TypedStyle::row().gap(8.0)).children((
                    seat_option("Seat 4A", "Window · Included", move || !upgraded_seat.get(), move || upgraded_seat.set(false)),
                    seat_option("Seat 1A", "Front Row · +$45", move || upgraded_seat.get(), move || upgraded_seat.set(true)),
                )),
            )),
            Node::new().style(TypedStyle::col().gap(8.0)).children((
                section_label("BOARDING PERKS"),
                Node::new().style(TypedStyle::row().gap(8.0)).children((
                    perk_chip("Priority", 0, perks),
                    perk_chip("Fast Track", 1, perks),
                    perk_chip("Lounge", 2, perks),
                )),
            )),
            Node::new()
                .style(move || { let t = use_theme(); TypedStyle::col().padding(14.0).gap(8.0).bg(t.surface.subtle).border_radius(14.0).border_width(1.0).border_color(t.border.default) })
                .children((
                    Node::new().style(TypedStyle::row().justify_content(FlexJustify::SpaceBetween)).children((
                        Text("Terminal 2 · Gate B14").style(move || TypedStyle::new().font_size(13.0).font_weight(600).color(use_theme().text.primary)),
                        Text("Airbus A220-300").style(move || TypedStyle::new().font_size(12.0).color(use_theme().text.secondary)),
                    )),
                    Text("Carry-on verified · Overhead bin reserved for Group 1.").style(move || TypedStyle::new().font_size(12.0).color(use_theme().text.secondary)),
                )),
        ));

    Node::new().node_ref(stage_ref).test_id("fluid-sheet-stage")
        .with(table_fn(|tx, id| { tx.edit::<Interaction>(id).focusable(true).tab_index(Some(0)); }))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.in_text_input() || ev.repeat() || ev.meta() || ev.ctrl() || ev.alt() { return; }
            match handle_stage_key(ev.key(), untrack(|| island_expanded.get()), untrack(|| detent.get())) {
                Some(KeyboardAction::ToggleIsland) => { cx.prevent_default(); cx.stop_propagation(); set_island(!untrack(|| island_expanded.get())); }
                Some(KeyboardAction::CollapseIsland) => { cx.prevent_default(); cx.stop_propagation(); set_island(false); }
                Some(KeyboardAction::StepSheet(next)) => { cx.prevent_default(); cx.stop_propagation(); animate_sheet(next, 0.0); }
                None => {}
            }
        })
        .style(move || TypedStyle::col().position_relative().width_pct(100.0).height_pct(100.0).bg(use_theme().surface.canvas).overflow_clip().align_items(FlexAlign::Center))
        .children((
            workspace,
            scrim,
            Node::new().z_index(Some(30)).style(TypedStyle::col().position_absolute().inset_top_px(14.0).inset_left_px(0.0).inset_right_px(0.0).align_items(FlexAlign::Center).pointer_events_none()).child(island),
            Node::new().z_index(Some(20)).style(TypedStyle::col().position_absolute().inset_bottom_px(-OVERDRAG_SKIRT).inset_left_px(0.0).inset_right_px(0.0).align_items(FlexAlign::Center).pointer_events_none()).child(sheet),
        ))
        .into_any_view()
}

fn live_dot(size: f32, muted: LocalSignal<bool>) -> Node {
    Node::new().animate(AnimationSpec::pulse()).style(move || TypedStyle::new().width_px(size).height_px(size).border_radius(size * 0.5).bg(if muted.get() { AMBER } else { EMERALD }))
}
fn section_label(label: &'static str) -> impl View {
    Text(label).style(move || TypedStyle::new().font_size(10.5).font_weight(700).letter_spacing(0.8).color(use_theme().text.secondary))
}
fn island_action_pill(a11y: &'static str, label: impl Fn() -> &'static str + 'static, active: impl Fn() -> bool + Copy + 'static, on_press: impl Fn() + 'static) -> Node {
    interactive_btn(a11y, true, Some(Rc::new(active)), on_press)
        .style(move || TypedStyle::row().padding_xy(11.0, 5.0).border_radius(999.0).cursor(CursorKind::Pointer)
            .bg(if active() { ColorRgba::rgba(0xF5, 0x9E, 0x0B, 0x33) } else { ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0x1A) })
            .on_hover_with(|h| h.bg(ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0x28))))
        .child(Text(label).style(TypedStyle::new().font_size(11.5).font_weight(600).color(ColorRgba::WHITE)))
}
fn flight_endpoint(code: &'static str, time: &'static str, align: FlexAlign) -> Node {
    Node::new().style(TypedStyle::col().gap(2.0).align_items(align)).children((
        Text(code).style(move || TypedStyle::new().font_size(24.0).font_weight(700).letter_spacing(-0.5).color(use_theme().text.primary)),
        Text(time).style(move || TypedStyle::new().font_size(12.5).color(use_theme().text.secondary)),
    ))
}
fn meta_column(label: &'static str, value: impl Fn() -> &'static str + 'static) -> Node {
    Node::new().style(TypedStyle::col().gap(2.0)).children((
        Text(label).style(move || TypedStyle::new().font_size(10.0).font_weight(700).letter_spacing(0.7).color(use_theme().text.secondary)),
        Text(value).style(move || TypedStyle::new().font_size(14.0).font_weight(600).color(use_theme().text.primary)),
    ))
}
fn action_card(a11y: &'static str, title: &'static str, subtitle: impl Fn() -> &'static str + 'static, primary: bool, on_press: impl Fn() + 'static) -> Node {
    interactive_btn(a11y, false, None, on_press)
        .style(move || {
            let t = use_theme();
            let bg_hi = active_pill_colors(t.is_dark()).0;
            focus_ring(TypedStyle::col().flex_grow(1.0).padding_xy(14.0, 12.0).gap(3.0).border_radius(14.0).border_width(1.0)
                .bg(if primary { bg_hi } else { t.surface.base }).border_color(if primary { bg_hi } else { t.border.default }).cursor(CursorKind::Pointer).user_select(UserSelect::None))
        })
        .children((
            Text(title).style(move || { let t = use_theme(); TypedStyle::new().font_size(13.0).font_weight(600).color(if primary { active_pill_colors(t.is_dark()).1 } else { t.text.primary }) }),
            Text(subtitle).style(move || {
                let t = use_theme(); let fg_hi = active_pill_colors(t.is_dark()).1;
                TypedStyle::new().font_size(11.5).color(if primary { ColorRgba::rgba(fg_hi.r, fg_hi.g, fg_hi.b, 0xB8) } else { t.text.secondary })
            }),
        ))
}
fn detent_pill(target: FluidSheetDetent, active: LocalSignal<FluidSheetDetent>, go: impl Fn(FluidSheetDetent, f32) + Copy + 'static) -> Node {
    interactive_btn(target.label(), true, Some(Rc::new(move || active.get() == target)), move || go(target, 0.0))
        .style(move || {
            let t = use_theme();
            focus_ring(TypedStyle::row().padding_xy(9.0, 4.0).border_radius(999.0).cursor(CursorKind::Pointer).user_select(UserSelect::None)
                .bg(if active.get() == target { active_pill_colors(t.is_dark()).0 } else { t.surface.subtle }))
        })
        .child(Text(target.label()).style(move || {
            let t = use_theme();
            TypedStyle::new().font_size(11.5).font_weight(600).color(if active.get() == target { active_pill_colors(t.is_dark()).1 } else { t.text.secondary })
        }))
}
fn seat_option(title: &'static str, subtitle: &'static str, selected: impl Fn() -> bool + Copy + 'static, on_select: impl Fn() + 'static) -> Node {
    interactive_btn(title, true, Some(Rc::new(selected)), on_select)
        .style(move || {
            let (t, sel) = (use_theme(), selected());
            focus_ring(TypedStyle::col().flex_grow(1.0).padding_xy(12.0, 10.0).gap(2.0).border_radius(13.0)
                .border_width(if sel { 1.5 } else { 1.0 }).bg(t.surface.subtle).border_color(if sel { ACCENT_BLUE } else { t.border.default }).cursor(CursorKind::Pointer).user_select(UserSelect::None))
        })
        .children((
            Text(title).style(move || TypedStyle::new().font_size(13.0).font_weight(700).color(use_theme().text.primary)),
            Text(subtitle).style(move || TypedStyle::new().font_size(11.5).color(use_theme().text.secondary)),
        ))
}
fn perk_chip(label: &'static str, idx: usize, perks: LocalSignal<[bool; 3]>) -> Node {
    interactive_btn(label, true, Some(Rc::new(move || perks.get()[idx])), move || {
        let mut next = untrack(|| perks.get()); next[idx] = !next[idx]; perks.set(next);
    })
    .style(move || {
        let (t, on) = (use_theme(), perks.get()[idx]);
        let bg_hi = active_pill_colors(t.is_dark()).0;
        focus_ring(TypedStyle::row().padding_xy(11.0, 7.0).border_radius(999.0).border_width(1.0)
            .bg(if on { bg_hi } else { t.surface.subtle }).border_color(if on { bg_hi } else { t.border.default }).cursor(CursorKind::Pointer).user_select(UserSelect::None))
    })
    .child(Text(label).style(move || {
        let t = use_theme();
        TypedStyle::new().font_size(12.0).font_weight(600).color(if perks.get()[idx] { active_pill_colors(t.is_dark()).1 } else { t.text.primary })
    }))
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_tables::tables::register_core_tables;
    use nativeview_view::ReactiveSurface;

    use super::*;

    #[test]
    fn velocity_projected_detent_selection_handles_flicks_and_slow_snaps() {
        let h = 844.0;
        let (peek_y, half_y) = (detent_translate_y(FluidSheetDetent::Peek, h), detent_translate_y(FluidSheetDetent::Half, h));
        assert_eq!(select_target_detent(peek_y - 12.0, -700.0, FluidSheetDetent::Peek, h), FluidSheetDetent::Half);
        assert_eq!(select_target_detent(peek_y - 12.0, -1600.0, FluidSheetDetent::Peek, h), FluidSheetDetent::Full);
        assert_eq!(select_target_detent(12.0, 700.0, FluidSheetDetent::Full, h), FluidSheetDetent::Half);
        assert_eq!(select_target_detent(12.0, 1600.0, FluidSheetDetent::Full, h), FluidSheetDetent::Peek);
        assert_eq!(select_target_detent(half_y + 20.0, 0.0, FluidSheetDetent::Peek, h), FluidSheetDetent::Half);
        assert_eq!(select_target_detent(peek_y - 25.0, 0.0, FluidSheetDetent::Peek, h), FluidSheetDetent::Peek);
        assert_eq!(select_target_detent(-40.0, 0.0, FluidSheetDetent::Full, h), FluidSheetDetent::Full);
    }

    #[test]
    fn rubber_band_overdrag_is_damped_bounded_and_invertible() {
        for h in [320.0, 520.0, 844.0] {
            let max_y = detent_translate_y(FluidSheetDetent::Peek, h);
            let mid = max_y * 0.5;
            assert!((apply_sheet_rubber_band(mid, h) - mid).abs() < 1e-4);
            let top = apply_sheet_rubber_band(-120.0, h);
            assert!(top < 0.0 && top > -120.0 && top >= -MAX_TOP_OVERDRAG);
            assert!((invert_sheet_rubber_band(top, h) - (-120.0)).abs() < 1e-2);
            let bot = apply_sheet_rubber_band(max_y + 120.0, h);
            assert!(bot > max_y && bot < max_y + 120.0 && bot <= max_y + MAX_BOTTOM_OVERDRAG);
            assert!((invert_sheet_rubber_band(bot, h) - (max_y + 120.0)).abs() < 1e-2);
        }
    }

    #[test]
    fn island_toggle_and_keyboard_shortcuts_coordinate_cleanly() {
        assert_eq!(handle_stage_key(" ", false, FluidSheetDetent::Peek), Some(KeyboardAction::ToggleIsland));
        assert_eq!(handle_stage_key("i", true, FluidSheetDetent::Half), Some(KeyboardAction::ToggleIsland));
        assert_eq!(handle_stage_key("Escape", true, FluidSheetDetent::Full), Some(KeyboardAction::CollapseIsland));
        assert_eq!(handle_stage_key("Escape", false, FluidSheetDetent::Full), Some(KeyboardAction::StepSheet(FluidSheetDetent::Peek)));
        assert_eq!(handle_stage_key("Escape", false, FluidSheetDetent::Peek), None);
        assert_eq!(handle_stage_key("ArrowUp", false, FluidSheetDetent::Peek), Some(KeyboardAction::StepSheet(FluidSheetDetent::Half)));
        assert_eq!(handle_stage_key("ArrowDown", false, FluidSheetDetent::Half), Some(KeyboardAction::StepSheet(FluidSheetDetent::Peek)));
    }

    #[test]
    fn preview_and_view_mount_on_reactive_surface_without_panics() {
        register_core_tables();
        let mut preview_surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(21), preview);
        preview_surface.reconcile(FrameId(1));
        assert!(preview_surface.store().live_nodes().count() > 5);

        let mut live_surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(22), view);
        live_surface.reconcile(FrameId(1));
        assert!(live_surface.store().live_nodes().count() > 15);
    }
}
