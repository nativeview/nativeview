//! Shared-Element Photo Deck demo — swipeable architectural card stack with velocity throw,
//! continuous depth fan scrubbing, and shared-element hero expansion.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent, ValidatedEvent};
use nativeview_haptics::{ImpactStyle, NodeHapticExt, PressHaptic};
use nativeview_motion::projection::LayoutGroup;
use nativeview_motion::value::{Extrapolation, ScalarMapping, use_derived_scalar, use_motion_value, with_spring, with_timing};
use nativeview_motion::{EasingCurve, FadeIn, FadeOut, MotionValue, NodeMotionExt, Presence, PresenceMode, ReducedMotionSharedMode, SharedElementConfig, SharedLayer, SpringSpec};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{AriaRole, AriaTriState, BoxShadow, CornerCurve, FlexWrap, Interaction, PointerEvents, TouchAction, UserSelect};
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, AriaProps, EventCx, IntoAnyView, Match, Node, Show, Text, table_fn, use_node_rect, use_node_ref, use_style_env};

const SWIPE_THRESHOLD_PX: f32 = 104.0;
const THROW_VELOCITY_PX_S: f32 = 540.0;
const TAP_SLOP_PX: f32 = 6.0;
const DETAIL_DISMISS_Y: f32 = 92.0;
const DETAIL_DISMISS_VY: f32 = 520.0;

/// `(rest_y, active_y, rest_scale, active_scale, rest_opacity, active_opacity)` for depths 1..=3.
const DEPTH_STOPS: [(f32, f32, f32, f32, f32, f32); 3] = [
    (14.0, 0.0, 0.94, 1.0, 0.88, 1.0),
    (28.0, 14.0, 0.88, 0.94, 0.72, 0.88),
    (40.0, 28.0, 0.82, 0.88, 0.48, 0.72),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArchMotif { Pavilion, Ridge, Basalt, Courtyard, Cliffside }

#[derive(Clone, Copy)]
struct CardSpec {
    id: &'static str, title: &'static str, location: &'static str, tag: &'static str,
    coords: &'static str, elevation: &'static str, season: &'static str, note: &'static str,
    sky: [ColorRgba; 3], glow: ColorRgba, accent: ColorRgba, motif: ArchMotif,
}

const CARDS: [CardSpec; 5] = [
    CardSpec { id: "deck-hero-kyoto", title: "Kyoto Pavilion", location: "Higashiyama, Japan", tag: "TIMBER & MOSS",
        coords: "35.00°N 135.78°E", elevation: "118 m", season: "Autumn", motif: ArchMotif::Pavilion,
        note: "Charred cedar eaves float above a dry-stone plinth, framing raked gravel and low maple canopies in late-afternoon ember light.",
        sky: [ColorRgba::rgb(0x43, 0x1A, 0x12), ColorRgba::rgb(0x9A, 0x34, 0x12), ColorRgba::rgb(0xEA, 0x58, 0x0C)],
        glow: ColorRgba::rgba(0xFD, 0xBA, 0x74, 210), accent: ColorRgba::rgb(0xFB, 0x92, 0x3C) },
    CardSpec { id: "deck-hero-dolomites", title: "Dolomites Ridge", location: "Alto Adige, Italy", tag: "LIMESTONE SPIRE",
        coords: "46.54°N 12.13°E", elevation: "2,480 m", season: "Early Winter", motif: ArchMotif::Ridge,
        note: "Pale dolomitic walls catch first alpenglow above a quiet timber refuge anchored directly into the fractured scree shelf.",
        sky: [ColorRgba::rgb(0x16, 0x20, 0x44), ColorRgba::rgb(0x2B, 0x45, 0x82), ColorRgba::rgb(0x63, 0x84, 0xB8)],
        glow: ColorRgba::rgba(0xFE, 0xD7, 0xAA, 195), accent: ColorRgba::rgb(0x93, 0xC5, 0xFD) },
    CardSpec { id: "deck-hero-reykjavik", title: "Reykjavik Basalt", location: "Vík, Iceland", tag: "VOLCANIC COLUMN",
        coords: "63.40°N 19.04°W", elevation: "42 m", season: "Solstice", motif: ArchMotif::Basalt,
        note: "Hexagonal basalt prisms rise out of black tidewater, mirrored by a cantilevered dark-concrete coastal pavilion.",
        sky: [ColorRgba::rgb(0x0D, 0x1D, 0x22), ColorRgba::rgb(0x19, 0x3A, 0x3D), ColorRgba::rgb(0x37, 0x69, 0x63)],
        glow: ColorRgba::rgba(0x99, 0xF6, 0xE4, 175), accent: ColorRgba::rgb(0x5E, 0xEA, 0xD4) },
    CardSpec { id: "deck-hero-marrakech", title: "Marrakech Courtyard", location: "Medina, Morocco", tag: "OCHRE RIAD",
        coords: "31.63°N 7.99°W", elevation: "466 m", season: "Spring", motif: ArchMotif::Courtyard,
        note: "Lime-plastered tadelakt arches cool an interior plunge basin where midday sun slices sharp geometry across hand-cut zellige.",
        sky: [ColorRgba::rgb(0x4C, 0x1D, 0x24), ColorRgba::rgb(0xA4, 0x44, 0x28), ColorRgba::rgb(0xD9, 0x77, 0x36)],
        glow: ColorRgba::rgba(0xFE, 0xF0, 0x8A, 190), accent: ColorRgba::rgb(0xFD, 0xBA, 0x74) },
    CardSpec { id: "deck-hero-amalfi", title: "Amalfi Cliffside", location: "Ravello, Italy", tag: "COASTAL VILLA",
        coords: "40.65°N 14.61°E", elevation: "365 m", season: "Late Summer", motif: ArchMotif::Cliffside,
        note: "Travertine terraces step cleanly down the sheer limestone headland toward the Tyrrhenian horizon through lemon-grove pergolas.",
        sky: [ColorRgba::rgb(0x0E, 0x2A, 0x4F), ColorRgba::rgb(0x1D, 0x5E, 0x8E), ColorRgba::rgb(0x52, 0x99, 0xB8)],
        glow: ColorRgba::rgba(0xFD, 0xE6, 0x8A, 210), accent: ColorRgba::rgb(0x7D, 0xD3, 0xFC) },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SwipeDecision { Keep, Skip }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReleaseOutcome { Tap, Swipe(SwipeDecision), SnapBack }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DismissRecord { card_idx: usize, decision: SwipeDecision }

#[derive(Clone, Debug, PartialEq, Eq)]
struct DeckState { cursor: usize, history: Vec<DismissRecord>, bookmarked: [bool; CARDS.len()], detail: Option<usize> }

impl Default for DeckState {
    fn default() -> Self { Self { cursor: 0, history: Vec::with_capacity(CARDS.len()), bookmarked: [false; CARDS.len()], detail: None } }
}

impl DeckState {
    fn top_card(&self) -> Option<usize> { (self.cursor < CARDS.len()).then_some(self.cursor) }
    fn is_empty(&self) -> bool { self.cursor >= CARDS.len() }
    fn can_undo(&self) -> bool { !self.history.is_empty() }
    fn kept_count(&self) -> usize { self.history.iter().filter(|r| r.decision == SwipeDecision::Keep).count() }
    fn open_detail(&mut self) -> Option<usize> { let i = self.top_card()?; self.detail = Some(i); Some(i) }
    fn close_detail(&mut self) -> bool { self.detail.take().is_some() }
    fn redeal(&mut self) { self.cursor = 0; self.history.clear(); self.detail = None; }
    fn toggle_bookmark(&mut self, idx: usize) -> bool { self.bookmarked.get_mut(idx).is_some_and(|b| { *b = !*b; *b }) }
    fn swipe(&mut self, decision: SwipeDecision) -> Option<usize> {
        let idx = self.top_card()?;
        self.history.push(DismissRecord { card_idx: idx, decision });
        self.cursor += 1;
        if self.detail == Some(idx) { self.detail = None; }
        Some(idx)
    }
    fn undo(&mut self) -> Option<DismissRecord> {
        let rec = self.history.pop()?;
        self.cursor = rec.card_idx;
        self.detail = None;
        Some(rec)
    }
}

#[derive(Clone, Copy, Debug)]
struct DragTracker {
    pointer_id: u32, start_x: f32, start_y: f32, origin_x: f32, origin_y: f32,
    last_x: f32, last_y: f32, last_ts_us: u64, vx: f32, vy: f32, max_dist_sq: f32,
}

impl DragTracker {
    fn begin(pointer_id: u32, x: f32, y: f32, origin_x: f32, origin_y: f32, ts_us: u64) -> Self {
        Self { pointer_id, start_x: x, start_y: y, origin_x, origin_y, last_x: x, last_y: y, last_ts_us: ts_us, vx: 0.0, vy: 0.0, max_dist_sq: 0.0 }
    }
    fn update(&mut self, x: f32, y: f32, ts_us: u64) -> (f32, f32) {
        let dt_us = ts_us.saturating_sub(self.last_ts_us);
        if dt_us >= 1_000 {
            let dt_s = (dt_us as f32) / 1_000_000.0;
            self.vx = self.vx * 0.45 + ((x - self.last_x) / dt_s).clamp(-3_200.0, 3_200.0) * 0.55;
            self.vy = self.vy * 0.45 + ((y - self.last_y) / dt_s).clamp(-3_200.0, 3_200.0) * 0.55;
            (self.last_ts_us, self.last_x, self.last_y) = (ts_us, x, y);
        }
        let (dx, dy) = (x - self.start_x, y - self.start_y);
        self.max_dist_sq = self.max_dist_sq.max(dx * dx + dy * dy);
        (self.origin_x + dx, self.origin_y + dy)
    }
    fn take_matching(slot: &RefCell<Option<Self>>, pointer_id: u32) -> Option<Self> {
        let mut g = slot.borrow_mut();
        g.as_ref().is_some_and(|t| t.pointer_id == pointer_id).then(|| g.take()).flatten()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct StageMetrics { card_w: f32, card_h: f32, compact: bool }

fn stage_metrics(w: f32, h: f32) -> StageMetrics {
    let (w, h) = (if w.is_finite() && w > 40.0 { w } else { 390.0 }, if h.is_finite() && h > 40.0 { h } else { 620.0 });
    let compact = w < 300.0 || h < 340.0;
    let max_h = (h - if compact { 82.0 } else { 154.0 }).max(140.0).clamp(160.0, 444.0);
    let max_w = (w - if compact { 36.0 } else { 52.0 }).clamp(176.0, 344.0);
    let card_w = (max_h * 0.74).min(max_w).max(168.0);
    StageMetrics { card_w, card_h: (card_w / 0.74).min(max_h), compact }
}

fn card_rotation_deg(dx: f32) -> f32 { (dx / 18.0).clamp(-18.0, 18.0) }

fn classify_release(dx: f32, vx: f32, max_dist_sq: f32) -> ReleaseOutcome {
    if max_dist_sq < TAP_SLOP_PX * TAP_SLOP_PX { return ReleaseOutcome::Tap; }
    if dx > SWIPE_THRESHOLD_PX || (vx > THROW_VELOCITY_PX_S && dx > -24.0) { ReleaseOutcome::Swipe(SwipeDecision::Keep) }
    else if dx < -SWIPE_THRESHOLD_PX || (vx < -THROW_VELOCITY_PX_S && dx < 24.0) { ReleaseOutcome::Swipe(SwipeDecision::Skip) }
    else { ReleaseOutcome::SnapBack }
}

fn should_dismiss_detail(dy: f32, vy: f32) -> bool { dy > DETAIL_DISMISS_Y || (vy > DETAIL_DISMISS_VY && dy > 18.0) }

#[cfg(test)]
fn depth_layer_metrics(depth: usize, abs_dx: f32) -> (f32, f32, f32) {
    let t = (abs_dx / SWIPE_THRESHOLD_PX).clamp(0.0, 1.0);
    let (y0, y1, s0, s1, o0, o1) = DEPTH_STOPS[depth.saturating_sub(1).min(2)];
    (y0 + (y1 - y0) * t, s0 + (s1 - s0) * t, o0 + (o1 - o0) * t)
}

fn set_or_spring(mv: MotionValue<f32>, target: f32, velocity: f32, spec: SpringSpec, reduced: bool) {
    if reduced { mv.set(target); } else { mv.animate(with_spring(target, spec).with_velocity(velocity)); }
}

fn attach_drag(
    node: Node, tracker: Rc<RefCell<Option<DragTracker>>>,
    on_down: impl Fn() -> (f32, f32) + 'static, on_move: impl Fn(f32, f32) + 'static,
    on_up: impl Fn(f32, f32, &DragTracker) + 'static, on_cancel: impl Fn() + Copy + 'static,
) -> Node {
    let (td, tm, tu, tc, tl) = (Rc::clone(&tracker), Rc::clone(&tracker), Rc::clone(&tracker), Rc::clone(&tracker), tracker);
    node.on_pointer(InteractionEvent::PointerDown, move |cx: &mut EventCx<'_, ValidatedEvent<'_>>| {
        let ev = cx.event();
        if ev.pointer_button() != 0 { return; }
        let (ox, oy) = on_down();
        *td.borrow_mut() = Some(DragTracker::begin(ev.pointer_id(), ev.x(), ev.y(), ox, oy, ev.timestamp().0));
        let target = cx.current_target();
        cx.set_pointer_capture(target);
    })
    .on_pointer(InteractionEvent::PointerMove, move |cx: &mut EventCx<'_, ValidatedEvent<'_>>| {
        let ev = cx.event();
        if let Some(tr) = tm.borrow_mut().as_mut().filter(|t| t.pointer_id == ev.pointer_id()) {
            let (nx, ny) = tr.update(ev.x(), ev.y(), ev.timestamp().0);
            on_move(nx, ny);
        }
    })
    .on_pointer(InteractionEvent::PointerUp, move |cx: &mut EventCx<'_, ValidatedEvent<'_>>| {
        let ev = cx.event();
        let Some(mut tr) = DragTracker::take_matching(&tu, ev.pointer_id()) else { return; };
        let (nx, ny) = tr.update(ev.x(), ev.y(), ev.timestamp().0);
        let target = cx.current_target();
        cx.release_pointer_capture(target);
        on_up(nx, ny, &tr);
    })
    .on_pointer(InteractionEvent::PointerCancel, move |cx: &mut EventCx<'_, ValidatedEvent<'_>>| {
        if tc.borrow_mut().take().is_some() {
            let target = cx.current_target();
            cx.release_pointer_capture(target);
            on_cancel();
        }
    })
    .on_pointer(InteractionEvent::LostPointerCapture, move |_| {
        if tl.borrow_mut().take().is_some() { on_cancel(); }
    })
}

fn glass_pill_style(bg: ColorRgba, border_alpha: u8) -> TypedStyle {
    TypedStyle::row().padding_xy(12.0, 7.0).radius(999.0).cursor(CursorKind::Pointer)
        .bg(bg).border(1.0, ColorRgba::rgba(0xFF, 0xFF, 0xFF, border_alpha))
}

fn motif_layers(card: &CardSpec) -> AnyView {
    let (dark, soft, line) = (ColorRgba::rgba(0x09, 0x0A, 0x0E, 108), ColorRgba::rgba(0xFF, 0xFF, 0xFF, 32), ColorRgba::rgba(0xFF, 0xFF, 0xFF, 58));
    let abs = || TypedStyle::new().position_absolute();
    let orb = Node::new().style(
        abs().inset_top_px(18.0).inset_right_px(22.0).width_px(136.0).height_px(136.0).radius(999.0).pointer_events_none()
            .radial_gradient(0.5, 0.5, 0.95, vec![GradientStop::new(0.0, card.glow), GradientStop::new(0.55, card.glow.with_alpha(52)), GradientStop::new(1.0, card.glow.with_alpha(0))]),
    );
    let geo: AnyView = match card.motif {
        ArchMotif::Pavilion => Node::new().style(TypedStyle::abs_fill().pointer_events_none()).children((
            Node::new().style(abs().inset_bottom_px(124.0).inset_left_px(22.0).inset_right_px(22.0).height_px(8.0).radius(2.0).bg(dark)),
            Node::new().style(abs().inset_bottom_px(108.0).inset_left_px(38.0).inset_right_px(38.0).height_px(4.0).bg(line)),
            Node::new().style(abs().inset_bottom_px(0.0).inset_left_px(56.0).width_px(10.0).height_px(124.0).bg(dark)),
            Node::new().style(abs().inset_bottom_px(0.0).inset_right_px(56.0).width_px(10.0).height_px(124.0).bg(dark)),
        )).into_any_view(),
        ArchMotif::Ridge => Node::new().style(TypedStyle::abs_fill().pointer_events_none()).children((
            Node::new().style(abs().inset_bottom_px(-24.0).inset_left_px(-20.0).width_px(176.0).height_px(176.0).rotate(45.0).bg(soft)),
            Node::new().style(abs().inset_bottom_px(-36.0).inset_right_px(-14.0).width_px(210.0).height_px(210.0).rotate(45.0).bg(dark)),
        )).into_any_view(),
        ArchMotif::Basalt => Node::new()
            .style(TypedStyle::row().position_absolute().inset_bottom_px(0.0).inset_left_px(18.0).inset_right_px(18.0).height_px(158.0).align_items(FlexAlign::FlexEnd).gap(6.0).pointer_events_none())
            .children([94.0, 142.0, 118.0, 154.0, 84.0].into_iter().enumerate().map(|(i, h)| Node::new().style(TypedStyle::new().flex_1().height_px(h).radius(3.0).bg(if i % 2 == 0 { dark } else { soft }))).collect::<Vec<_>>()).into_any_view(),
        ArchMotif::Courtyard => Node::new()
            .style(TypedStyle::row().position_absolute().inset_bottom_px(0.0).inset_left_px(0.0).inset_right_px(0.0).justify_content(FlexJustify::Center).pointer_events_none())
            .child(Node::new().style(TypedStyle::new().width_px(148.0).height_px(178.0).rounded_top(90.0).bg(dark).border(1.0, line))).into_any_view(),
        ArchMotif::Cliffside => Node::new().style(TypedStyle::abs_fill().pointer_events_none()).children((
            Node::new().style(abs().inset_bottom_px(0.0).inset_left_px(0.0).width_pct(74.0).height_px(122.0).rounded_se(26.0).bg(dark)),
            Node::new().style(abs().inset_bottom_px(0.0).inset_left_px(0.0).width_pct(52.0).height_px(164.0).rounded_se(22.0).bg(soft)),
            Node::new().style(abs().inset_bottom_px(76.0).inset_left_px(0.0).inset_right_px(0.0).height_px(1.0).bg(line)),
        )).into_any_view(),
    };
    Node::new().style(TypedStyle::abs_fill().pointer_events_none()).children((orb, geo)).into_any_view()
}

fn art_surface(card: &CardSpec, compact: bool, show_caption: bool) -> Node {
    let scrim = Node::new().style(TypedStyle::abs_fill().pointer_events_none().linear_gradient(180.0, vec![
        GradientStop::new(0.0, ColorRgba::rgba(0x0B, 0x0F, 0x1A, 38)),
        GradientStop::new(0.52, ColorRgba::rgba(0x0B, 0x0F, 0x1A, 12)),
        GradientStop::new(1.0, ColorRgba::rgba(0x09, 0x0D, 0x16, 206)),
    ]));
    let base = Node::new()
        .style(TypedStyle::col().position_relative().width_pct(100.0).height_pct(100.0).justify_content(FlexJustify::SpaceBetween).overflow_clip()
            .linear_gradient(162.0, vec![GradientStop::new(0.0, card.sky[0]), GradientStop::new(0.54, card.sky[1]), GradientStop::new(1.0, card.sky[2])]))
        .children((motif_layers(card), scrim));
    if !show_caption { return base; }
    let pad = if compact { 12.0 } else { 18.0 };
    base.children((
        Node::new().style(TypedStyle::row().position_relative().padding_xy(pad, pad).pointer_events_none())
            .child(Node::new().style(TypedStyle::row().padding_xy(9.0, 4.0).radius(999.0).bg(ColorRgba::rgba(0x0F, 0x17, 0x2A, 118)).border(1.0, ColorRgba::rgba(0xFF, 0xFF, 0xFF, 48)))
                .child(Text(card.tag).style(TypedStyle::new().font_size(if compact { 8.5 } else { 9.5 }).font_weight(700).letter_spacing(1.1).color(ColorRgba::rgba(0xFF, 0xFF, 0xFF, 236))))),
        Node::new().style(TypedStyle::col().position_relative().padding_xy(pad, pad).gap(3.0).pointer_events_none()).children((
            Text(card.title).style(TypedStyle::new().font_size(if compact { 16.0 } else { 22.0 }).font_weight(700).letter_spacing(-0.4).color(ColorRgba::WHITE)),
            Text(card.location).style(TypedStyle::new().font_size(if compact { 10.5 } else { 12.5 }).font_weight(500).color(ColorRgba::rgba(0xF8, 0xFA, 0xFC, 208))),
        )),
    ))
}

fn intent_stamp(label: &'static str, color: ColorRgba, left: bool, opacity: MotionValue<f32>, scale: MotionValue<f32>) -> Node {
    let base = TypedStyle::row().position_absolute().inset_top_px(18.0).padding_xy(11.0, 5.0).radius(8.0)
        .bg(color.with_alpha(46)).border(2.0, color).pointer_events_none();
    let st = if left { base.inset_left_px(16.0).rotate(-11.0) } else { base.inset_right_px(16.0).rotate(11.0) };
    Node::new().motion_opacity(opacity).motion_scale(scale).style(st)
        .child(Text(label).style(TypedStyle::new().font_size(12.0).font_weight(800).letter_spacing(1.5).color(color)))
}

fn action_button(
    test_id: &'static str, label: &'static str, accent: Option<ColorRgba>, haptic: PressHaptic,
    disabled: impl Fn() -> bool + Copy + 'static, on_press: impl Fn() + 'static,
) -> Node {
    Node::new().test_id(test_id).haptic(haptic).aria(AriaProps::new().role(AriaRole::Button).label(label))
        .on_press(move |_| { if !disabled() { on_press(); } })
        .style(move || {
            let (theme, off) = (use_theme(), disabled());
            let (bg, border) = match accent {
                Some(c) if !off => (c.with_alpha(if theme.is_dark() { 42 } else { 26 }), c.with_alpha(150)),
                _ => (if theme.is_dark() { ColorRgba::rgba(0xFF, 0xFF, 0xFF, 16) } else { ColorRgba::WHITE }, theme.border.default),
            };
            TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::Center).padding_xy(13.0, 8.0)
                .radius(999.0).bg(bg).border(1.0, border).opacity(if off { 0.42 } else { 1.0 })
                .cursor(if off { CursorKind::Default } else { CursorKind::Pointer })
        })
        .child(Text(label).style(move || {
            let fg = match accent { Some(c) if !disabled() => c, _ => use_theme().text.primary };
            TypedStyle::new().font_size(12.0).font_weight(600).color(fg)
        }))
}

fn card_frame_style(m: StageMetrics, shadow_alpha: u8, border_alpha: u8) -> TypedStyle {
    TypedStyle::new().position_absolute().width_px(m.card_w).height_px(m.card_h)
        .radius(24.0).corner_curve(CornerCurve::Continuous).overflow_clip()
        .border(1.0, ColorRgba::rgba(0xFF, 0xFF, 0xFF, border_alpha))
        .box_shadows([BoxShadow::new(0.0, 16.0, 34.0, ColorRgba::rgba(0x09, 0x0D, 0x16, shadow_alpha).into())])
}

/// Compact static zero-CPU gallery preview showing a fanned 3-card architectural stack.
#[must_use]
pub fn preview() -> AnyView {
    let sh_main = BoxShadow::new(0.0, 12.0, 24.0, ColorRgba::rgba(0x0F, 0x17, 0x2A, 56).into());
    let sh_back = BoxShadow::new(0.0, 8.0, 16.0, ColorRgba::rgba(0x0F, 0x17, 0x2A, 34).into());
    let wing = |card: &CardSpec, dx: f32, dy: f32, rot: f32| Node::new()
        .style(TypedStyle::new().position_absolute().width_px(96.0).height_px(126.0).radius(14.0).corner_curve(CornerCurve::Continuous)
            .overflow_clip().translate(dx, dy).rotate(rot).border(1.0, ColorRgba::rgba(0xFF, 0xFF, 0xFF, 44)).box_shadows([sh_back]))
        .child(art_surface(card, true, false));
    Node::new().test_id("shared-deck-preview")
        .style(TypedStyle::col().position_relative().width_pct(100.0).height_pct(100.0).min_height_px(176.0).align_items(FlexAlign::Center).justify_content(FlexJustify::Center).overflow_clip()
            .linear_gradient(155.0, vec![GradientStop::new(0.0, ColorRgba::rgb(0xFC, 0xF7, 0xF0)), GradientStop::new(1.0, ColorRgba::rgb(0xEF, 0xE6, 0xDA))]))
        .children((wing(&CARDS[2], -34.0, 4.0, -10.0), wing(&CARDS[1], 34.0, 4.0, 9.0),
            Node::new().style(TypedStyle::new().position_relative().width_px(110.0).height_px(142.0).radius(16.0).corner_curve(CornerCurve::Continuous).overflow_clip().border(1.0, ColorRgba::rgba(0xFF, 0xFF, 0xFF, 76)).box_shadows([sh_main]))
                .child(art_surface(&CARDS[0], true, true)))).into_any_view()
}

/// Full interactive Shared-Element Photo Deck demo view.
#[must_use]
pub fn view() -> AnyView {
    LayoutGroup::provide("shared-deck");
    let (stage_ref, deck, flyer, dragging) = (use_node_ref(), LocalSignal::new(DeckState::default()), LocalSignal::new(None::<(usize, SwipeDecision)>), LocalSignal::new(false));
    let stage_rect = use_node_rect(stage_ref);
    let (card_x, card_y, card_enter_scale) = (use_motion_value(0.0), use_motion_value(0.0), use_motion_value(1.0));
    let card_rot = use_derived_scalar(card_x, ScalarMapping::Map(card_rotation_deg));
    let t = SWIPE_THRESHOLD_PX;
    let keep_op = use_derived_scalar(card_x, ScalarMapping::interpolate(&[0.0, 14.0, t], &[0.0, 0.0, 1.0], Extrapolation::Clamp));
    let keep_sc = use_derived_scalar(card_x, ScalarMapping::interpolate(&[0.0, t], &[0.78, 1.0], Extrapolation::Clamp));
    let skip_op = use_derived_scalar(card_x, ScalarMapping::interpolate(&[-t, -14.0, 0.0], &[1.0, 0.0, 0.0], Extrapolation::Clamp));
    let skip_sc = use_derived_scalar(card_x, ScalarMapping::interpolate(&[-t, 0.0], &[1.0, 0.78], Extrapolation::Clamp));
    let depth_mvs = DEPTH_STOPS.map(|(y0, y1, s0, s1, o0, o1)| (
        use_derived_scalar(card_x, ScalarMapping::interpolate(&[-t, 0.0, t], &[y1, y0, y1], Extrapolation::Clamp)),
        use_derived_scalar(card_x, ScalarMapping::interpolate(&[-t, 0.0, t], &[s1, s0, s1], Extrapolation::Clamp)),
        use_derived_scalar(card_x, ScalarMapping::interpolate(&[-t, 0.0, t], &[o1, o0, o1], Extrapolation::Clamp)),
    ));
    let (fly_x, fly_y, fly_opacity) = (use_motion_value(0.0), use_motion_value(0.0), use_motion_value(0.0));
    let fly_rot = use_derived_scalar(fly_x, ScalarMapping::Map(card_rotation_deg));
    let detail_y = use_motion_value(0.0);
    let detail_scale = use_derived_scalar(detail_y, ScalarMapping::interpolate(&[0.0, 180.0], &[1.0, 0.90], Extrapolation::Clamp));
    let detail_radius = use_derived_scalar(detail_y, ScalarMapping::interpolate(&[0.0, 120.0], &[0.0, 24.0], Extrapolation::Clamp));
    let (card_drag, detail_drag) = (Rc::new(RefCell::new(None::<DragTracker>)), Rc::new(RefCell::new(None::<DragTracker>)));

    let reduced_now = move || use_style_env().reduced_motion;
    let metrics_now = move || { let r = stage_rect.get(); stage_metrics(r.map_or(390.0, |v| v.width), r.map_or(620.0, |v| v.height)) };

    let commit_swipe = move |decision: SwipeDecision, start_x: f32, start_y: f32, vx: f32, vy: f32| {
        let mut next = deck.peek();
        let Some(swiped_idx) = next.swipe(decision) else { return; };
        let reduced = reduced_now();
        let progress = (start_x.abs() / SWIPE_THRESHOLD_PX).clamp(0.0, 1.0);
        deck.set(next);
        dragging.set(false);
        card_x.set(0.0);
        card_y.set(0.0);
        if reduced { flyer.set(None); card_enter_scale.set(1.0); return; }
        card_enter_scale.set(0.94 + 0.06 * progress);
        card_enter_scale.animate(with_spring(1.0, SpringSpec::snappy()));
        let sign = if decision == SwipeDecision::Keep { 1.0 } else { -1.0 };
        let launch_vx = if vx.abs() > 120.0 && vx.signum() == sign { vx } else { sign * 920.0 };
        flyer.set(Some((swiped_idx, decision)));
        fly_x.set(start_x);
        fly_y.set(start_y);
        fly_opacity.set(1.0);
        let spec = SpringSpec::new(210.0, 26.0, 1.0);
        fly_x.animate(with_spring(sign * (metrics_now().card_w + 220.0), spec).with_velocity(launch_vx));
        fly_y.animate(with_spring((start_y + vy * 0.22).clamp(-180.0, 180.0), spec).with_velocity(vy));
        fly_opacity.animate(with_timing(0.0, 240, EasingCurve::EaseOut));
    };

    let trigger_undo = move || {
        let mut next = deck.peek();
        let Some(rec) = next.undo() else { return; };
        deck.set(next);
        flyer.set(None); fly_opacity.set(0.0); card_enter_scale.set(1.0);
        if reduced_now() { card_x.set(0.0); card_y.set(0.0); } else {
            let sign = if rec.decision == SwipeDecision::Keep { 1.0 } else { -1.0 };
            card_x.set(sign * 310.0); card_y.set(-22.0);
            let spec = SpringSpec::new(290.0, 25.0, 1.0);
            card_x.animate(with_spring(0.0, spec)); card_y.animate(with_spring(0.0, spec));
        }
    };
    let trigger_redeal = move || {
        let mut next = deck.peek();
        next.redeal();
        deck.set(next);
        flyer.set(None); card_x.set(0.0); card_y.set(0.0);
        if reduced_now() { card_enter_scale.set(1.0); } else { card_enter_scale.set(0.90); card_enter_scale.animate(with_spring(1.0, SpringSpec::bouncy())); }
    };
    let open_detail = move || { let mut n = deck.peek(); if n.open_detail().is_some() { detail_y.set(0.0); card_x.set(0.0); card_y.set(0.0); deck.set(n); } };
    let close_detail = move || { let mut n = deck.peek(); if n.close_detail() { deck.set(n); } };

    let hero_cfg = SharedElementConfig::new().layer(SharedLayer::TopLayer).reduced_motion(ReducedMotionSharedMode::CrossFade);
    let hero_spring = SpringSpec::new(340.0, 30.0, 1.0);

    let header = Node::new()
        .style(move || {
            let m = metrics_now();
            TypedStyle::row().width_pct(100.0).padding_xy(if m.compact { 14.0 } else { 20.0 }, if m.compact { 8.0 } else { 14.0 }).align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)
        })
        .children((
            Text("FIELD ARCHIVE").style(move || TypedStyle::new().font_size(11.0).font_weight(700).letter_spacing(1.5).color(use_theme().text.secondary)),
            Text(move || { let st = deck.get(); if st.is_empty() { format!("{} kept", st.kept_count()) } else { format!("{} / {} · {} kept", st.cursor + 1, CARDS.len(), st.kept_count()) } })
                .test_id("shared-deck-counter").style(move || TypedStyle::new().font_size(11.5).font_weight(600).color(use_theme().text.tertiary)),
        ));

    let deck_stage = Node::new()
        .style(TypedStyle::col().position_relative().flex_1().width_pct(100.0).align_items(FlexAlign::Center).justify_content(FlexJustify::Center))
        .children((
            Show::new(move || deck.get().is_empty(), move || {
                Node::new().test_id("shared-deck-empty").entering(FadeIn::new().duration_ms(180))
                    .style(move || {
                        let (theme, m) = (use_theme(), metrics_now());
                        TypedStyle::col().width_px(m.card_w).padding_xy(24.0, 28.0).gap(12.0).align_items(FlexAlign::Center).radius(22.0).corner_curve(CornerCurve::Continuous).bg(theme.surface.raised).border(1.0, theme.border.subtle)
                    })
                    .children((
                        Text("All studies reviewed").style(move || TypedStyle::new().font_size(17.0).font_weight(700).color(use_theme().text.primary)),
                        Text(move || format!("{} of {} locations saved to your shortlist.", deck.get().kept_count(), CARDS.len())).style(move || TypedStyle::new().font_size(12.5).color(use_theme().text.secondary)),
                        action_button("shared-deck-redeal", "Re-deal stack", Some(ColorRgba::rgb(0xEA, 0x58, 0x0C)), PressHaptic::Impact(ImpactStyle::Light), || false, trigger_redeal),
                    ))
            }),
            Show::new(move || !deck.get().is_empty(), move || {
                let cd = Rc::clone(&card_drag);
                let depth_layers: Vec<AnyView> = (1..=3usize).rev().map(|depth| {
                    let (mv_y, mv_s, mv_o) = depth_mvs[depth - 1];
                    AnyView::new(Match::new(
                        move || { let c = deck.get().cursor + depth; (c < CARDS.len()).then_some(c) },
                        move |opt: &Option<usize>| match *opt {
                            Some(idx) => Node::new().motion_y(mv_y).motion_scale(mv_s).motion_opacity(mv_o)
                                .style(move || card_frame_style(metrics_now(), 42, 44).pointer_events_none())
                                .child(art_surface(&CARDS[idx], metrics_now().compact, true)).into_any_view(),
                            None => AnyView::empty(),
                        },
                    ))
                }).collect();
                let top_card = Match::new(
                    move || { let st = deck.get(); st.top_card().filter(|&idx| st.detail != Some(idx)) },
                    move |opt: &Option<usize>| {
                        let Some(idx) = *opt else { return AnyView::empty(); };
                        let card = &CARDS[idx];
                        attach_drag(
                            Node::new().test_id("shared-deck-top-card").aria(AriaProps::new().role(AriaRole::Button).label(card.title))
                                .motion_x(card_x).motion_y(card_y).motion_rotate(card_rot).motion_scale(card_enter_scale),
                            Rc::clone(&cd),
                            move || { card_x.cancel(); card_y.cancel(); dragging.set(true); (card_x.get(), card_y.get()) },
                            move |nx, ny| { card_x.set(nx); card_y.set(ny); },
                            move |nx, ny, tr| {
                                dragging.set(false);
                                match classify_release(nx, tr.vx, tr.max_dist_sq) {
                                    ReleaseOutcome::Tap => open_detail(),
                                    ReleaseOutcome::Swipe(dec) => commit_swipe(dec, nx, ny, tr.vx, tr.vy),
                                    ReleaseOutcome::SnapBack => {
                                        let (r, s) = (reduced_now(), SpringSpec::new(340.0, 24.0, 1.0));
                                        set_or_spring(card_x, 0.0, tr.vx, s, r);
                                        set_or_spring(card_y, 0.0, tr.vy, s, r);
                                    }
                                }
                            },
                            move || {
                                dragging.set(false);
                                let r = reduced_now();
                                set_or_spring(card_x, 0.0, 0.0, SpringSpec::snappy(), r);
                                set_or_spring(card_y, 0.0, 0.0, SpringSpec::snappy(), r);
                            },
                        )
                        .style(move || card_frame_style(metrics_now(), 68, 76).transform_origin(0.5, 0.92).touch_action(TouchAction::empty()).cursor(if dragging.get() { CursorKind::Grabbing } else { CursorKind::Grab }))
                        .children((
                            art_surface(card, metrics_now().compact, true).layout().layout_id_with(card.id, hero_cfg).layout_spring(hero_spring),
                            intent_stamp("KEEP", ColorRgba::rgb(0x10, 0xB9, 0x81), true, keep_op, keep_sc),
                            intent_stamp("NEXT", ColorRgba::rgb(0xF9, 0x73, 0x16), false, skip_op, skip_sc),
                        )).into_any_view()
                    },
                );
                Node::new().style(move || { let m = metrics_now(); TypedStyle::col().position_relative().width_px(m.card_w).height_px(m.card_h).align_items(FlexAlign::Center).justify_content(FlexJustify::Center) })
                    .child(depth_layers).child(top_card)
            }),
            Match::new(move || flyer.get(), move |opt: &Option<(usize, SwipeDecision)>| {
                let Some((idx, decision)) = *opt else { return AnyView::empty(); };
                let color = if decision == SwipeDecision::Keep { ColorRgba::rgb(0x10, 0xB9, 0x81) } else { ColorRgba::rgb(0xF9, 0x73, 0x16) };
                Node::new().motion_x(fly_x).motion_y(fly_y).motion_rotate(fly_rot).motion_opacity(fly_opacity)
                    .style(move || card_frame_style(metrics_now(), 44, 60).pointer_events(PointerEvents::None).transform_origin(0.5, 0.92).border(1.5, color.with_alpha(190)))
                    .child(art_surface(&CARDS[idx], metrics_now().compact, true)).into_any_view()
            }),
        ));

    let action_bar = Node::new()
        .style(move || TypedStyle::row().width_pct(100.0).padding_xy(14.0, if metrics_now().compact { 8.0 } else { 16.0 }).align_items(FlexAlign::Center).justify_content(FlexJustify::Center).flex_wrap(FlexWrap::Wrap).gap(8.0))
        .children((
            action_button("shared-deck-undo", "Undo", None, PressHaptic::Selection, move || !deck.get().can_undo(), trigger_undo),
            action_button("shared-deck-skip", "Skip", Some(ColorRgba::rgb(0xEA, 0x58, 0x0C)), PressHaptic::Impact(ImpactStyle::Light), move || deck.get().is_empty(), move || commit_swipe(SwipeDecision::Skip, -36.0, -8.0, -960.0, -40.0)),
            action_button("shared-deck-inspect", "Inspect", None, PressHaptic::Selection, move || deck.get().is_empty(), open_detail),
            action_button("shared-deck-keep", "Keep", Some(ColorRgba::rgb(0x05, 0x96, 0x69)), PressHaptic::Impact(ImpactStyle::Light), move || deck.get().is_empty(), move || commit_swipe(SwipeDecision::Keep, 36.0, -8.0, 960.0, -40.0)),
        ));

    let detail_overlay = Presence::show(PresenceMode::Sync, move || deck.get().detail.is_some(), move || {
        let idx = deck.peek().detail.unwrap_or(0).min(CARDS.len() - 1);
        let (card, is_bm) = (&CARDS[idx], move || deck.get().bookmarked[idx]);
        let pill = |text: &'static str| Node::new()
            .style(move || { let th = use_theme(); TypedStyle::row().padding_xy(10.0, 5.0).radius(999.0).bg(th.surface.subtle).border(1.0, th.border.subtle) })
            .child(Text(text).style(move || TypedStyle::new().font_size(11.0).font_weight(600).color(use_theme().text.secondary)));
        attach_drag(
            Node::new().test_id("shared-deck-detail").aria(AriaProps::new().role(AriaRole::Dialog).label(card.title))
                .motion_y(detail_y).motion_scale(detail_scale).motion_radius(detail_radius)
                .entering(FadeIn::new().duration_ms(160)).exiting(FadeOut::new().duration_ms(140)),
            Rc::clone(&detail_drag),
            move || { detail_y.cancel(); (0.0, detail_y.get()) },
            move |_, ny| detail_y.set(if ny > 0.0 { ny } else { ny * 0.16 }),
            move |_, ny, tr| if should_dismiss_detail(ny, tr.vy) { close_detail(); } else { set_or_spring(detail_y, 0.0, tr.vy, SpringSpec::snappy(), reduced_now()); },
            move || set_or_spring(detail_y, 0.0, 0.0, SpringSpec::snappy(), reduced_now()),
        )
        .style(move || TypedStyle::abs_fill().flex_col().z_index(20).overflow_clip().touch_action(TouchAction::empty()).bg(use_theme().surface.base))
        .children((
            Node::new().style(move || TypedStyle::new().position_relative().width_pct(100.0).height_pct(if metrics_now().compact { 38.0 } else { 48.0 }).min_height_px(if metrics_now().compact { 92.0 } else { 164.0 })).children((
                art_surface(card, false, false).layout().layout_id_with(card.id, hero_cfg).layout_spring(hero_spring),
                Node::new().style(TypedStyle::row().position_absolute().inset_top_px(14.0).inset_left_px(14.0).inset_right_px(14.0).align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween))
                    .children((
                        Node::new().test_id("shared-deck-back").haptic(PressHaptic::Selection).aria(AriaProps::new().role(AriaRole::Button).label("Back to deck"))
                            .on_pointer(InteractionEvent::PointerDown, |cx| cx.stop_propagation())
                            .on_press(move |cx| { cx.stop_propagation(); close_detail(); })
                            .style(glass_pill_style(ColorRgba::rgba(0x09, 0x0D, 0x16, 138), 58))
                            .child(Text("← Back").style(TypedStyle::new().font_size(12.0).font_weight(600).color(ColorRgba::WHITE))),
                        Node::new().test_id("shared-deck-bookmark").haptic(move || if is_bm() { PressHaptic::ToggleOff } else { PressHaptic::ToggleOn })
                            .aria(AriaProps::new().role(AriaRole::Button).label("Bookmark location").pressed(move || Some(AriaTriState::from(is_bm()))))
                            .on_pointer(InteractionEvent::PointerDown, |cx| cx.stop_propagation())
                            .on_press(move |cx| { cx.stop_propagation(); let mut next = deck.peek(); next.toggle_bookmark(idx); deck.set(next); })
                            .style(move || glass_pill_style(if is_bm() { card.accent.with_alpha(230) } else { ColorRgba::rgba(0x09, 0x0D, 0x16, 138) }, 68))
                            .child(Text(move || if is_bm() { "★ Bookmarked" } else { "☆ Bookmark" }).style(move || TypedStyle::new().font_size(12.0).font_weight(600).color(if is_bm() { ColorRgba::rgb(0x0F, 0x17, 0x2A) } else { ColorRgba::WHITE }))),
                    )),
            )),
            Node::new().entering(FadeIn::new().duration_ms(200)).exiting(FadeOut::new().duration_ms(120))
                .style(move || TypedStyle::col().flex_1().width_pct(100.0).padding_xy(if metrics_now().compact { 14.0 } else { 20.0 }, if metrics_now().compact { 10.0 } else { 18.0 }).justify_content(FlexJustify::SpaceBetween).gap(if metrics_now().compact { 6.0 } else { 12.0 }))
                .children((
                    Node::new().style(TypedStyle::col().gap(8.0)).children((
                        Node::new().style(TypedStyle::col().gap(2.0)).children((
                            Text(card.tag).style(TypedStyle::new().font_size(10.0).font_weight(700).letter_spacing(1.4).color(card.accent)),
                            Text(card.title).style(move || TypedStyle::new().font_size(if metrics_now().compact { 17.0 } else { 22.0 }).font_weight(700).letter_spacing(-0.4).color(use_theme().text.primary)),
                            Text(card.location).style(move || TypedStyle::new().font_size(12.5).color(use_theme().text.secondary)),
                        )),
                        Node::new().style(TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)).children((pill(card.coords), pill(card.elevation), pill(card.season))),
                        Text(card.note).style(move || TypedStyle::new().font_size(12.5).line_height_ratio(1.45).color(use_theme().text.secondary)),
                    )),
                    Node::new().style(TypedStyle::row().width_pct(100.0).align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)).children((
                        Text("Drag down or press Esc").style(move || TypedStyle::new().font_size(11.0).color(use_theme().text.tertiary)),
                        action_button("shared-deck-close", "Close", None, PressHaptic::Selection, || false, close_detail).on_pointer(InteractionEvent::PointerDown, |cx| cx.stop_propagation()),
                    )),
                )),
        ))
    });

    Node::new()
        .node_ref(stage_ref).test_id("shared-deck-root").aria(AriaProps::new().role(AriaRole::Region).label("Shared-Element Photo Deck"))
        .with(table_fn(|tx, n| { tx.edit::<Interaction>(n).focusable(true).tab_index(Some(0)); }))
        .on_key(InteractionEvent::KeyDown, move |cx: &mut EventCx<'_, ValidatedEvent<'_>>| {
            let ev = cx.event();
            if ev.in_text_input() || ev.is_composing() || ev.has_primary_modifier() { return; }
            let in_detail = deck.peek().detail.is_some();
            match ev.key() {
                "Escape" if in_detail => { cx.prevent_default(); cx.stop_propagation(); close_detail(); }
                "ArrowLeft" if !in_detail => { cx.prevent_default(); cx.stop_propagation(); commit_swipe(SwipeDecision::Skip, -36.0, -8.0, -960.0, -40.0); }
                "ArrowRight" if !in_detail => { cx.prevent_default(); cx.stop_propagation(); commit_swipe(SwipeDecision::Keep, 36.0, -8.0, 960.0, -40.0); }
                "Enter" | " " if !in_detail => { cx.prevent_default(); cx.stop_propagation(); open_detail(); }
                "z" | "Z" | "Backspace" if !in_detail => { cx.prevent_default(); cx.stop_propagation(); trigger_undo(); }
                _ => {}
            }
        })
        .style(move || {
            let bg = if use_theme().is_dark() { ColorRgba::rgb(0x0E, 0x11, 0x17) } else { ColorRgba::rgb(0xF6, 0xF2, 0xEB) };
            TypedStyle::col().position_relative().width_pct(100.0).height_pct(100.0).overflow_clip().user_select(UserSelect::None).bg(bg)
        })
        .children((header, deck_stage, action_bar, detail_overlay)).into_any_view()
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_tables::tables::register_core_tables;
    use nativeview_view::ReactiveSurface;
    use super::*;

    #[test]
    fn swipe_threshold_velocity_and_snap_back_classification() {
        assert_eq!(classify_release(120.0, 10.0, 14_400.0), ReleaseOutcome::Swipe(SwipeDecision::Keep));
        assert_eq!(classify_release(-120.0, -10.0, 14_400.0), ReleaseOutcome::Swipe(SwipeDecision::Skip));
        assert_eq!(classify_release(28.0, 720.0, 784.0), ReleaseOutcome::Swipe(SwipeDecision::Keep));
        assert_eq!(classify_release(-28.0, -720.0, 784.0), ReleaseOutcome::Swipe(SwipeDecision::Skip));
        assert_eq!(classify_release(48.0, 80.0, 2_304.0), ReleaseOutcome::SnapBack);
        assert_eq!(classify_release(-48.0, -80.0, 2_304.0), ReleaseOutcome::SnapBack);
        assert_eq!((card_rotation_deg(180.0), card_rotation_deg(900.0), card_rotation_deg(-900.0)), (10.0, 18.0, -18.0));
    }

    #[test]
    fn tap_vs_drag_disambiguation_and_depth_elevation() {
        assert_eq!(classify_release(3.0, 0.0, 9.0), ReleaseOutcome::Tap);
        assert_eq!(classify_release(0.0, 0.0, 49.0), ReleaseOutcome::SnapBack);
        let mut tr = DragTracker::begin(1, 100.0, 100.0, 0.0, 0.0, 0);
        let (x1, y1) = tr.update(103.0, 102.0, 16_000);
        assert_eq!(((x1, y1), classify_release(x1, tr.vx, tr.max_dist_sq)), ((3.0, 2.0), ReleaseOutcome::Tap));
        let (x2, _) = tr.update(140.0, 100.0, 32_000);
        assert_eq!(classify_release(x2, tr.vx, tr.max_dist_sq), ReleaseOutcome::Swipe(SwipeDecision::Keep));
        assert_eq!((depth_layer_metrics(1, 0.0), depth_layer_metrics(1, SWIPE_THRESHOLD_PX)), ((14.0, 0.94, 0.88), (0.0, 1.0, 1.0)));
        assert!(should_dismiss_detail(110.0, 0.0) && should_dismiss_detail(24.0, 620.0) && !should_dismiss_detail(40.0, 50.0));
    }

    #[test]
    fn deck_stack_undo_redeal_and_detail_invariants() {
        let mut deck = DeckState::default();
        assert_eq!((deck.top_card(), deck.can_undo(), deck.open_detail()), (Some(0), false, Some(0)));
        assert!(deck.toggle_bookmark(0) && deck.bookmarked[0] && deck.close_detail() && deck.detail.is_none());
        for i in 0..CARDS.len() {
            assert_eq!(deck.swipe(if i % 2 == 0 { SwipeDecision::Keep } else { SwipeDecision::Skip }), Some(i));
        }
        assert!(deck.is_empty() && deck.kept_count() == 3 && deck.swipe(SwipeDecision::Keep).is_none());
        let undone = deck.undo().expect("undo restores last swiped card");
        assert_eq!((undone.card_idx, deck.top_card(), deck.is_empty()), (CARDS.len() - 1, Some(CARDS.len() - 1), false));
        deck.redeal();
        assert_eq!((deck.top_card(), deck.can_undo(), deck.kept_count()), (Some(0), false, 0));
    }

    #[test]
    fn preview_and_view_mount_cleanly_on_reactive_surface() {
        register_core_tables();
        let mut preview_surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(41), preview);
        preview_surface.reconcile(FrameId(1));
        assert!(preview_surface.store().live_nodes().count() > 5);
        let mut live_surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(42), view);
        live_surface.reconcile(FrameId(1));
        assert!(live_surface.store().live_nodes().count() > 15);
    }
}
