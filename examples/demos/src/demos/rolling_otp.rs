//! Rolling OTP Input demo: grouped 6-digit verification code input (`[ 0 0 0 ]  [ 0 0 0 ]`)
//! where digits roll into place with a gliding sky-blue focus ring, animated error pill with
//! FLIP footer reflow, paper-plane resend impulse, and success badge morph.

use core::cell::Cell;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_haptics::{NodeHapticExt, PressHaptic};
use nativeview_motion::value::{MotionValue, use_motion_value, with_sequence, with_spring, with_timing};
use nativeview_motion::{
    EasingCurve, EnterExitPreset, FadeIn, FadeOut, MotionPose, MotionPreference, MotionValues,
    NodeMotionExt, Presence, PresenceMode, SpringSpec,
};
use nativeview_reactive::{LocalSignal, SharedSignal, StoredValue, create_effect, untrack, use_shared_signal};
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{
    AriaRole, BoxShadow, Interaction, Overflow, PointerEvents, TextAlign, UserSelect, WhiteSpace,
};
use nativeview_tables::transform::Transform2D;
use nativeview_ui::parts::{LayoutRect, ReducedMotion, use_trait};
use nativeview_ui::{
    Icon, IconSize, IconSource, PinInput, PinInputGroupSpec, PinInputSize, PinInputSlots,
    PinInputStatus, PinInputVariant, Theme, ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Match, Node, Show, Text, table_fn, use_node_rect, use_node_ref};

const CODE_LEN: usize = 6;
const VALID_CODE: &str = "331342";
const VALID_CODE_DISPLAY: &str = "331 342";
const VERIFY_DELAY_MS: u32 = 850;
const VERIFY_DELAY_REDUCED_MS: u32 = 260;
const ERROR_DISMISS_MS: u32 = 1400;
const RESEND_HINT_MS: u32 = 2200;

const SKY: ColorRgba = ColorRgba::rgb(0x38, 0xBD, 0xF8);
const SKY_TINT_HOVER: ColorRgba = ColorRgba::rgba(0x38, 0xBD, 0xF8, 0x1A);
const WHITE: ColorRgba = ColorRgba::rgb(0xFF, 0xFF, 0xFF);
const SKY_GLOW: ColorRgba = ColorRgba::rgba(0x38, 0xBD, 0xF8, 0x4C);

/// Three-facet tilted paper plane (`#93D5FF` upper wing, `#38BDF8` body, `#0EA5E9` inner fold).
const PAPER_PLANE_FACETS: &[(&str, ColorRgba)] = &[
    ("M43 6L5 21.5L20.5 27.5Z", ColorRgba::rgb(0x93, 0xD5, 0xFF)),
    ("M43 6L20.5 27.5L33.5 41Z", ColorRgba::rgb(0x38, 0xBD, 0xF8)),
    ("M20.5 27.5L21.5 38.5L26.8 34Z", ColorRgba::rgb(0x0E, 0xA5, 0xE9)),
];

/// Crisp vector checkmark path centered inside the sky-blue success badge.
const CHECK_PATH: &str = "M5.5 12.6L9.9 17L18.5 7.8";

fn paper_plane_icon() -> IconSource {
    IconSource::from_filled_paths(48.0, 48.0, PAPER_PLANE_FACETS).unwrap_or_default()
}

fn check_icon() -> IconSource {
    IconSource::from_stroked_paths(24.0, 24.0, 2.8, &[CHECK_PATH])
}

#[inline] const fn rgb(r: u8, g: u8, b: u8) -> ColorRgba { ColorRgba::rgb(r, g, b) }
#[inline] const fn rgba(r: u8, g: u8, b: u8, a: u8) -> ColorRgba { ColorRgba::rgba(r, g, b, a) }
#[inline] fn row_center(gap: f32) -> TypedStyle { TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::Center).gap(gap) }
#[inline] fn col_center(gap: f32) -> TypedStyle { TypedStyle::col().align_items(FlexAlign::Center).justify_content(FlexJustify::Center).gap(gap) }
#[inline] fn pal() -> Palette { Palette::of(use_theme().is_dark()) }

#[derive(Clone, Copy)]
struct Palette {
    canvas: ColorRgba, pill_inactive: ColorRgba, pill_active: ColorRgba, pill_success: ColorRgba,
    ink: ColorRgba, muted: ColorRgba, placeholder: ColorRgba, err_bg: ColorRgba, err_fg: ColorRgba,
    chip_bg: ColorRgba, chip_bg_hover: ColorRgba, chip_border: ColorRgba, shadow: ColorRgba,
}

impl Palette {
    const fn of(dark: bool) -> Self {
        if dark {
            Self {
                canvas: rgb(0x0B, 0x10, 0x1A), pill_inactive: rgb(0x17, 0x1F, 0x2E),
                pill_active: rgb(0x11, 0x18, 0x27), pill_success: rgb(0x0C, 0x4A, 0x6E),
                ink: rgb(0xF8, 0xFA, 0xFC), muted: rgb(0x94, 0xA3, 0xB8),
                placeholder: rgb(0x3B, 0x47, 0x5C), err_bg: rgb(0x3F, 0x15, 0x1D),
                err_fg: rgb(0xFC, 0xA5, 0xA5), chip_bg: rgb(0x17, 0x1F, 0x2E),
                chip_bg_hover: rgb(0x1F, 0x29, 0x3C), chip_border: rgb(0x26, 0x32, 0x48),
                shadow: rgba(0x00, 0x00, 0x00, 0x52),
            }
        } else {
            Self {
                canvas: WHITE, pill_inactive: rgb(0xF3, 0xF4, 0xF6),
                pill_active: WHITE, pill_success: rgb(0xCB, 0xEA, 0xFE),
                ink: rgb(0x11, 0x18, 0x27), muted: rgb(0x6B, 0x72, 0x80),
                placeholder: rgb(0xD1, 0xD5, 0xDB), err_bg: rgb(0xFE, 0xE2, 0xE2),
                err_fg: rgb(0xEF, 0x44, 0x44), chip_bg: rgb(0xF3, 0xF4, 0xF6),
                chip_bg_hover: rgb(0xE5, 0xE7, 0xEB), chip_border: rgb(0xE5, 0xE7, 0xEB),
                shadow: rgba(0x0F, 0x17, 0x2A, 0x14),
            }
        }
    }
}

/// Derives a scoped [`Theme`] matching the sky-blue OTP palette in both light and dark modes.
fn otp_theme(mut base: Theme) -> Theme {
    let p = Palette::of(base.is_dark());
    let hc = base.is_high_contrast();
    (base.surface.canvas, base.surface.base, base.surface.raised) = (p.canvas, p.pill_active, p.pill_active);
    (base.surface.subtle, base.surface.sunken) = (p.pill_inactive, p.pill_inactive);
    (base.text.primary, base.text.secondary, base.text.tertiary, base.text.link) = (p.ink, p.placeholder, p.placeholder, SKY);
    if !hc { base.border.default = ColorRgba::TRANSPARENT; }
    base.border.focus = SKY;
    base.status.accent.solid = SKY; base.status.accent.on_solid = WHITE;
    base.status.accent.subtle = p.pill_success; base.status.accent.border = SKY; base.status.accent.text = SKY;
    base.status.success.solid = SKY; base.status.success.on_solid = WHITE;
    base.status.success.subtle = p.pill_success;
    base.status.success.border = if hc { SKY } else { p.pill_success };
    base.status.success.text = SKY;
    base.status.danger.solid = p.err_fg; base.status.danger.on_solid = WHITE;
    base.status.danger.subtle = p.err_bg; base.status.danger.border = p.err_fg; base.status.danger.text = p.err_fg;
    base
}

fn otp_pin_slots() -> PinInputSlots {
    PinInputSlots {
        root: tw!("items-center"), groups: tw!("gap-3"), group: tw!("rounded-2xl px-3 py-1 gap-0.5"),
        slot: tw!("min-w-9 min-h-12 px-1"), digit: tw!("text-2xl font-semibold"),
        placeholder: tw!("text-2xl font-medium"), focus_ring: tw!("rounded-2xl ring-2"),
        ..PinInputSlots::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LayoutMetrics {
    compact: bool, show_quicktype: bool, hero_box: f32, plane_px: f32, badge_px: f32,
    check_px: f32, title_px: f32, body_px: f32, footer_px: f32, err_px: f32,
    qt_caption_px: f32, qt_code_px: f32, section_gap: f32, pad_x: f32,
}

impl LayoutMetrics {
    fn from_rect(rect: Option<LayoutRect>, text_scale: f32) -> Self {
        let (w, h) = match rect {
            Some(r) if r.is_finite() && r.width > 80.0 && r.height > 80.0 => (r.width, r.height),
            _ => (390.0, 740.0),
        };
        let (compact, narrow) = (h < 380.0, w < 340.0);
        let raw = if text_scale.is_finite() && text_scale > 0.0 { text_scale } else { 1.0 };
        let ts = if compact { raw.clamp(0.85, 1.12) } else { raw.clamp(0.85, 1.5) };
        Self {
            compact, show_quicktype: !compact,
            hero_box: if compact { 44.0 } else { 52.0 }, plane_px: if compact { 40.0 } else { 46.0 },
            badge_px: if compact { 40.0 } else { 46.0 }, check_px: if compact { 20.0 } else { 24.0 },
            title_px: (if compact { 20.0 } else if narrow { 22.0 } else { 24.0 }) * ts,
            body_px: (if compact { 12.5 } else { 14.0 }) * ts,
            footer_px: 13.5 * ts, err_px: 13.0 * ts, qt_caption_px: 11.0 * ts, qt_code_px: 15.0 * ts,
            section_gap: if compact { 12.0 } else { 18.0 }, pad_x: if narrow { 14.0 } else { 24.0 },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingPhase { None, Verify, DismissError }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimerCmd { Verify(u32), CancelPhase }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PhaseOutcome { Ignored, Succeeded, Failed { dismiss_token: u32 }, ErrorDismissed }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ResendCmd { hint_token: u32, cancel_phase: bool }

/// Pure, unit-testable OTP verification state machine with generation-guarded timers.
#[derive(Clone, Debug, PartialEq, Eq)]
struct OtpModel {
    code: String, status: PinInputStatus, pending: PendingPhase, phase_token: u32,
    resend_token: u32, resend_hint: bool, focus_req: bool, attempts: u32,
}

impl OtpModel {
    fn new() -> Self {
        Self {
            code: String::new(), status: PinInputStatus::Idle, pending: PendingPhase::None,
            phase_token: 0, resend_token: 0, resend_hint: false, focus_req: false, attempts: 0,
        }
    }

    fn filter_digits(raw: &str) -> String { raw.chars().filter(char::is_ascii_digit).take(CODE_LEN).collect() }

    fn begin_verify(&mut self) -> TimerCmd {
        self.status = PinInputStatus::Verifying; self.pending = PendingPhase::Verify;
        self.phase_token = self.phase_token.wrapping_add(1); self.focus_req = false;
        TimerCmd::Verify(self.phase_token)
    }

    fn on_value_change(&mut self, raw: &str) -> Option<TimerCmd> {
        if matches!(self.status, PinInputStatus::Verifying | PinInputStatus::Success) { return None; }
        let next = Self::filter_digits(raw);
        let mut cancelled_error = false;
        if self.status == PinInputStatus::Error && !next.is_empty() {
            self.status = PinInputStatus::Idle; self.pending = PendingPhase::None;
            self.phase_token = self.phase_token.wrapping_add(1); cancelled_error = true;
        }
        if next == self.code && !cancelled_error { return None; }
        self.code = next; self.focus_req = false;
        if self.code.len() == CODE_LEN { return Some(self.begin_verify()); }
        cancelled_error.then_some(TimerCmd::CancelPhase)
    }

    fn on_complete(&mut self, raw: &str) -> Option<TimerCmd> {
        if matches!(self.status, PinInputStatus::Verifying | PinInputStatus::Success) { return None; }
        let next = Self::filter_digits(raw);
        if next.len() < CODE_LEN { return None; }
        self.code = next; Some(self.begin_verify())
    }

    fn on_autofill_valid(&mut self) -> Option<TimerCmd> {
        if matches!(self.status, PinInputStatus::Verifying | PinInputStatus::Success) { return None; }
        self.resend_hint = false; self.code = VALID_CODE.to_owned(); Some(self.begin_verify())
    }

    fn on_phase_timer_finished(&mut self, token: u32) -> PhaseOutcome {
        if token != self.phase_token { return PhaseOutcome::Ignored; }
        match self.pending {
            PendingPhase::Verify => {
                self.pending = PendingPhase::None; self.attempts = self.attempts.saturating_add(1);
                if self.code == VALID_CODE {
                    self.status = PinInputStatus::Success; self.focus_req = false; PhaseOutcome::Succeeded
                } else {
                    self.status = PinInputStatus::Error; self.code.clear(); self.focus_req = false;
                    self.phase_token = self.phase_token.wrapping_add(1); self.pending = PendingPhase::DismissError;
                    PhaseOutcome::Failed { dismiss_token: self.phase_token }
                }
            }
            PendingPhase::DismissError => {
                self.pending = PendingPhase::None;
                if self.status == PinInputStatus::Error {
                    self.status = PinInputStatus::Idle; self.focus_req = true; PhaseOutcome::ErrorDismissed
                } else { PhaseOutcome::Ignored }
            }
            PendingPhase::None => PhaseOutcome::Ignored,
        }
    }

    fn on_resend(&mut self) -> Option<ResendCmd> {
        if self.status == PinInputStatus::Success { return None; }
        let cancel_phase = self.pending != PendingPhase::None;
        if cancel_phase { self.pending = PendingPhase::None; self.phase_token = self.phase_token.wrapping_add(1); }
        if matches!(self.status, PinInputStatus::Error | PinInputStatus::Verifying) { self.status = PinInputStatus::Idle; self.code.clear(); }
        self.resend_hint = true; self.resend_token = self.resend_token.wrapping_add(1); self.focus_req = true;
        Some(ResendCmd { hint_token: self.resend_token, cancel_phase })
    }

    fn on_resend_timer_finished(&mut self, token: u32) -> bool {
        if token == self.resend_token && self.resend_hint { self.resend_hint = false; true } else { false }
    }

    fn on_reset_to_idle(&mut self) {
        self.code.clear(); self.status = PinInputStatus::Idle; self.pending = PendingPhase::None;
        self.phase_token = self.phase_token.wrapping_add(1);
        self.resend_hint = false; self.resend_token = self.resend_token.wrapping_add(1);
        self.focus_req = true;
    }
}

#[inline] fn reduced_fade_in(ms: u32) -> EnterExitPreset { FadeIn::new().duration_ms(ms).reduced_motion_instant(false) }
#[inline] fn reduced_fade_out(ms: u32) -> EnterExitPreset { FadeOut::new().duration_ms(ms).reduced_motion_instant(false) }
#[inline] fn is_reduced_motion() -> bool {
    use_trait::<ReducedMotion>() || MotionValues::global().with_arena_ref(|a| a.preference()) == MotionPreference::Reduce
}
#[inline] fn schedule_motion_beat(mv: MotionValue<f32>, done: StoredValue<SharedSignal<u32>>, token: u32, duration_ms: u32) {
    let done_sig = done.with(Clone::clone);
    let anim = with_timing(if (token & 1) == 1 { 1.0 } else { 0.0 }, duration_ms, EasingCurve::Linear).reduced_motion_instant(false);
    mv.animate_with_on_complete(anim, move |finished| { if finished { done_sig.set(token); } });
}
#[inline] fn error_pill_pose() -> MotionPose { MotionPose::new().transform(Transform2D::translate(0.0, -6.0).with_scale(0.92)).opacity(0.0).blur(2.0) }
#[inline] fn focus_ring(style: TypedStyle) -> TypedStyle { style.on_focus_visible_with(|f| f.outline_width(2.0).outline_color(SKY).outline_offset(2.0)) }
#[inline] fn pulse_focus(focus_sig: LocalSignal<bool>) { if focus_sig.peek() { focus_sig.set(false); } focus_sig.set(true); }

fn trigger_plane_swoosh(px: MotionValue<f32>, py: MotionValue<f32>, ps: MotionValue<f32>, po: MotionValue<f32>) {
    if is_reduced_motion() { px.set(0.0); py.set(0.0); ps.set(1.0); po.set(1.0); return; }
    let glide = SpringSpec::from_damping_ratio(0.76, 0.44);
    px.animate(with_sequence([with_timing(24.0, 165, EasingCurve::EaseIn), with_timing(-16.0, 1, EasingCurve::Linear), with_spring(0.0, glide)]));
    py.animate(with_sequence([with_timing(-20.0, 165, EasingCurve::EaseIn), with_timing(14.0, 1, EasingCurve::Linear), with_spring(0.0, glide)]));
    ps.animate(with_sequence([with_timing(0.68, 165, EasingCurve::EaseIn), with_spring(1.0, glide)]));
    po.animate(with_sequence([with_timing(0.0, 150, EasingCurve::EaseIn), with_timing(1.0, 210, EasingCurve::EaseOut)]));
}

fn hero_icon_view(
    status: LocalSignal<PinInputStatus>, metrics: impl Fn() -> LayoutMetrics + Copy + 'static,
    px: MotionValue<f32>, py: MotionValue<f32>, ps: MotionValue<f32>, po: MotionValue<f32>,
) -> Node {
    let plane_exit = MotionPose::new().transform(Transform2D::translate(18.0, -14.0).with_scale(0.55)).opacity(0.0).blur(3.0);
    let plane_enter = MotionPose::new().transform(Transform2D::translate(-10.0, 10.0).with_scale(0.72)).opacity(0.0).blur(2.0);
    let badge_enter = MotionPose::new().transform(Transform2D::scale(0.45)).opacity(0.0).blur(2.5);
    let badge_exit = MotionPose::new().transform(Transform2D::scale(0.72)).opacity(0.0).blur(2.0);
    let badge_spring = SpringSpec::from_damping_ratio(0.72, 0.38);
    let first_render = Cell::new(true);

    Node::new().test_id("rolling-otp-hero")
        .style(move || { let b = use_theme().scaled_control_px(metrics().hero_box); TypedStyle::new().position_relative().width_px(b).height_px(b).flex_shrink(0.0) })
        .child(Presence::match_key(PresenceMode::Sync, move || status.get() == PinInputStatus::Success, move |&is_success| {
            let animate_enter = !first_render.replace(false);
            let reduced = untrack(is_reduced_motion);
            let layer = row_center(0.0).position_absolute().inset_top_px(0.0).inset_left_px(0.0).width_pct(100.0).height_pct(100.0);
            let mut node = if is_success {
                Node::new().test_id("rolling-otp-success-badge")
                    .exiting_with(move || Some(if untrack(is_reduced_motion) { reduced_fade_out(140) }
                        else { EnterExitPreset::pose(badge_exit, 170).easing(EasingCurve::EaseIn) }))
                    .style(layer)
                    .child(Node::new()
                        .style(move || {
                            let b = use_theme().scaled_control_px(metrics().badge_px);
                            row_center(0.0).width_px(b).height_px(b).border_radius(999.0).bg(SKY)
                                .box_shadows([BoxShadow::new(0.0, 6.0, 18.0, SKY_GLOW.into())])
                        })
                        .child(Icon::new(check_icon()).size(move || IconSize::Px(metrics().check_px)).tint(WHITE)))
            } else {
                Node::new().test_id("rolling-otp-plane")
                    .exiting_with(move || Some(if untrack(is_reduced_motion) { reduced_fade_out(140) }
                        else { EnterExitPreset::pose(plane_exit, 200).easing(EasingCurve::EaseIn) }))
                    .motion_x(px).motion_y(py).motion_scale(ps).motion_opacity(po).style(layer)
                    .child(Icon::new(paper_plane_icon()).size(move || IconSize::Px(metrics().plane_px)))
            };
            if animate_enter {
                let enter = if reduced { reduced_fade_in(160) }
                    else if is_success { EnterExitPreset::pose(badge_enter, 260).spring(badge_spring) }
                    else { EnterExitPreset::pose(plane_enter, 240).spring(SpringSpec::snappy()) };
                node = node.entering(enter);
            }
            node.into_any_view()
        }))
}

fn action_link(
    test_id: &'static str, label: &'static str, aria_label: &'static str,
    font_px: impl Fn() -> f32 + Copy + 'static, on_press: impl Fn() + Copy + 'static,
) -> Node {
    Node::new().test_id(test_id).aria(AriaProps::new().role(AriaRole::Button).label(aria_label))
        .with(table_fn(|tx, id| { tx.edit::<Interaction>(id).focusable(true).tab_index(Some(0)); }))
        .haptic(PressHaptic::Selection).on_press(move |cx| { cx.stop_propagation(); on_press(); })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if matches!(cx.event().key(), "Enter" | " " | "Spacebar") { cx.stop_propagation(); cx.prevent_default(); on_press(); }
        })
        .style(move || focus_ring(TypedStyle::new().padding_xy(5.0, 2.0).border_radius(6.0).cursor(CursorKind::Pointer)
            .user_select(UserSelect::None).transition_colors().duration_ms(140).ease_out().on_hover_with(|p| p.bg(SKY_TINT_HOVER))))
        .child(Text(label).style(move || TypedStyle::new().font_size(font_px()).font_weight(600).color(SKY).white_space(WhiteSpace::NoWrap)))
}

fn preview_pill(digits: &[(char, bool)], active: bool) -> Node {
    let cells: Vec<AnyView> = digits.iter().copied().map(|(ch, filled)| {
        Text(ch.to_string()).style(move || {
            let p = pal();
            TypedStyle::new().width_px(24.0).font_size(24.0).font_weight(600).tabular_nums()
                .text_align(TextAlign::Center).color(if filled { p.ink } else { p.placeholder })
        }).into_any_view()
    }).collect();
    Node::new().style(move || {
        let p = pal();
        let mut st = row_center(4.0).padding_xy(14.0, 10.0).border_radius(15.0)
            .bg(if active { p.pill_active } else { p.pill_inactive }).border(2.0, if active { SKY } else { ColorRgba::TRANSPARENT });
        if active { st = st.box_shadows([BoxShadow::new(0.0, 3.0, 12.0, p.shadow.into())]); }
        st
    }).children(cells)
}

/// Static, zero-timer gallery preview of the Rolling OTP Input demo.
#[must_use]
pub fn preview() -> AnyView {
    Node::new().test_id("rolling-otp-preview")
        .style(move || col_center(14.0).width_pct(100.0).height_pct(100.0).padding_xy(20.0, 16.0)
            .bg(pal().canvas).overflow_mode(Overflow::Hidden).pointer_events(PointerEvents::None))
        .child(Icon::new(paper_plane_icon()).size(IconSize::Px(40.0)))
        .child(Node::new().style(col_center(4.0))
            .child(Text("Enter your code").style(move || TypedStyle::new().font_size(20.0).font_weight(700).letter_spacing(-0.4).text_align(TextAlign::Center).color(pal().ink)))
            .child(Text("We sent a 6-digit code to your email.").style(move || TypedStyle::new().font_size(12.5).text_align(TextAlign::Center).color(pal().muted))))
        .child(Node::new().style(row_center(10.0))
            .child(preview_pill(&[('3', true), ('3', true), ('1', true)], false))
            .child(preview_pill(&[('3', true), ('4', true), ('0', false)], true)))
        .child(Node::new().style(row_center(4.0))
            .child(Text("Didn't receive a code?").style(move || TypedStyle::new().font_size(12.0).color(pal().muted)))
            .child(Text("Resend").style(TypedStyle::new().font_size(12.0).font_weight(600).color(SKY))))
        .into_any_view()
}

/// Interactive Rolling OTP Input demo view with rolling grouped digits, verification choreography,
/// animated error pill with FLIP footer reflow, resend impulse, and QuickType autofill.
#[must_use]
pub fn view() -> AnyView {
    let stage_ref = use_node_ref();
    let stage_rect = use_node_rect(stage_ref);
    let metrics = move || LayoutMetrics::from_rect(stage_rect.get(), use_theme().text_scale);

    let model = LocalSignal::new(OtpModel::new());
    let (code_sig, status_sig) = (LocalSignal::new(String::new()), LocalSignal::new(PinInputStatus::Idle));
    let (focus_sig, resend_hint_sig) = (LocalSignal::new(false), LocalSignal::new(false));

    let (phase_timer, resend_timer) = (use_motion_value(0.0), use_motion_value(0.0));
    let (phase_done_raw, resend_done_raw) = (SharedSignal::new(0u32), SharedSignal::new(0u32));
    let (phase_done, resend_done) = (use_shared_signal(&phase_done_raw), use_shared_signal(&resend_done_raw));
    let (phase_done_sv, resend_done_sv) = (StoredValue::new(phase_done_raw), StoredValue::new(resend_done_raw));

    let scoped_theme = LocalSignal::new(otp_theme(untrack(use_theme)));
    create_effect(move || { scoped_theme.set_if_changed(otp_theme(use_theme())); });

    let (plane_x, plane_y) = (use_motion_value(0.0), use_motion_value(0.0));
    let (plane_scale, plane_opacity) = (use_motion_value(1.0), use_motion_value(1.0));

    let sync_view = move |m: &OtpModel| {
        if code_sig.peek() != m.code { code_sig.set(m.code.clone()); }
        status_sig.set_if_changed(m.status);
        resend_hint_sig.set_if_changed(m.resend_hint);
        if m.focus_req { pulse_focus(focus_sig); } else { focus_sig.set_if_changed(false); }
    };

    let run_timer_cmd = move |cmd: Option<TimerCmd>| match cmd {
        Some(TimerCmd::Verify(tok)) => {
            let ms = if is_reduced_motion() { VERIFY_DELAY_REDUCED_MS } else { VERIFY_DELAY_MS };
            schedule_motion_beat(phase_timer, phase_done_sv, tok, ms);
        }
        Some(TimerCmd::CancelPhase) => phase_timer.cancel(),
        None => {}
    };

    create_effect(move || {
        let tok = phase_done.get();
        if tok == 0 { return; }
        untrack(|| {
            let (outcome, snap) = model.with_mut(|m| (m.on_phase_timer_finished(tok), m.clone()));
            match outcome {
                PhaseOutcome::Ignored => {}
                PhaseOutcome::Succeeded | PhaseOutcome::ErrorDismissed => sync_view(&snap),
                PhaseOutcome::Failed { dismiss_token } => {
                    sync_view(&snap);
                    schedule_motion_beat(phase_timer, phase_done_sv, dismiss_token, ERROR_DISMISS_MS);
                }
            }
        });
    });

    create_effect(move || {
        let tok = resend_done.get();
        if tok == 0 { return; }
        untrack(|| { if model.with_mut(|m| m.on_resend_timer_finished(tok)) { resend_hint_sig.set_if_changed(false); } });
    });

    let on_value_change = move |next: String| {
        let (cmd, snap) = model.with_mut(|m| (m.on_value_change(&next), m.clone()));
        sync_view(&snap); run_timer_cmd(cmd);
    };
    let on_complete = move |submitted: String| {
        let (cmd, snap) = model.with_mut(|m| (m.on_complete(&submitted), m.clone()));
        sync_view(&snap); run_timer_cmd(cmd);
    };
    let on_autofill = move || {
        let (cmd, snap) = model.with_mut(|m| (m.on_autofill_valid(), m.clone()));
        sync_view(&snap); run_timer_cmd(cmd);
    };
    let on_resend = move || {
        let (cmd, snap) = model.with_mut(|m| (m.on_resend(), m.clone()));
        if let Some(rc) = cmd {
            if rc.cancel_phase { phase_timer.cancel(); }
            sync_view(&snap);
            trigger_plane_swoosh(plane_x, plane_y, plane_scale, plane_opacity);
            schedule_motion_beat(resend_timer, resend_done_sv, rc.hint_token, RESEND_HINT_MS);
        }
    };
    let on_reset = move || {
        phase_timer.cancel(); resend_timer.cancel();
        let snap = model.with_mut(|m| { m.on_reset_to_idle(); m.clone() });
        sync_view(&snap);
    };

    let pin_field = ThemeProvider::new().theme(move || scoped_theme.get()).children(
        PinInput::builder()
            .length(CODE_LEN).groups(PinInputGroupSpec::Uniform(3)).variant(PinInputVariant::GroupedPills)
            .size(PinInputSize::Lg).numeric_only(true).placeholder_char('0').rolling(true)
            .value(move || Some(code_sig.get())).status(move || status_sig.get())
            .read_only(move || matches!(status_sig.get(), PinInputStatus::Verifying | PinInputStatus::Success))
            .autofocus(move || focus_sig.get())
            .on_value_change(on_value_change).on_complete(on_complete)
            .accessibility_label("6-digit verification code").test_id("rolling-otp-input")
            .slots(otp_pin_slots()).build().into_any_view(),
    );

    let error_pill = Presence::show(PresenceMode::PopLayout, move || status_sig.get() == PinInputStatus::Error, move || {
        let reduced = untrack(is_reduced_motion);
        let enter = if reduced { reduced_fade_in(140) } else { EnterExitPreset::pose(error_pill_pose(), 220).spring(SpringSpec::snappy()) };
        Node::new().test_id("rolling-otp-error-pill").aria(AriaProps::new().role(AriaRole::Alert))
            .entering(enter)
            .exiting_with(move || Some(if untrack(is_reduced_motion) { reduced_fade_out(120) } else { EnterExitPreset::pose(error_pill_pose(), 170).easing(EasingCurve::EaseIn) }))
            .style(move || row_center(0.0).padding_xy(14.0, 6.0).border_radius(999.0).bg(pal().err_bg))
            .child(Text("Incorrect code").style(move || TypedStyle::new().font_size(metrics().err_px).font_weight(600).color(pal().err_fg).white_space(WhiteSpace::NoWrap)))
    });

    let footer = Node::new().test_id("rolling-otp-footer").layout_position().layout_spring(SpringSpec::snappy())
        .style(row_center(2.0))
        .child(Match::new(move || status_sig.get() == PinInputStatus::Success, move |&is_success| {
            let footer_px = move || metrics().footer_px;
            let muted_13 = move || TypedStyle::new().font_size(footer_px()).color(pal().muted).white_space(WhiteSpace::NoWrap);
            if is_success {
                Node::new().style(row_center(3.0)).child(Text("Purchase unlocked ·").style(muted_13))
                    .child(action_link("rolling-otp-reset-btn", "Enter another code", "Enter another verification code", footer_px, on_reset)).into_any_view()
            } else {
                Node::new().style(row_center(3.0)).child(Text("Didn't receive a code?").style(muted_13))
                    .child(action_link("rolling-otp-resend-btn", "Resend", "Resend verification code", footer_px, on_resend)).into_any_view()
            }
        }));

    let quicktype = Show::new(move || metrics().show_quicktype && status_sig.get() != PinInputStatus::Success, move || {
        let enter = if is_reduced_motion() { reduced_fade_in(140) } else {
            EnterExitPreset::pose(MotionPose::new().transform(Transform2D::translate(0.0, 10.0).with_scale(0.96)).opacity(0.0), 240).spring(SpringSpec::snappy())
        };
        Node::new().test_id("rolling-otp-quicktype")
            .aria(AriaProps::new().role(AriaRole::Button).label("Autofill verification code 331 342 from Mail"))
            .with(table_fn(|tx, id| { tx.edit::<Interaction>(id).focusable(true).tab_index(Some(0)); }))
            .haptic(PressHaptic::Selection).entering(enter).on_press(move |cx| { cx.stop_propagation(); on_autofill(); })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if matches!(cx.event().key(), "Enter" | " " | "Spacebar") { cx.stop_propagation(); cx.prevent_default(); on_autofill(); }
            })
            .style(move || {
                let p = pal();
                focus_ring(col_center(1.0).padding_xy(22.0, 8.0).border_radius(14.0).bg(p.chip_bg).border(1.0, p.chip_border)
                    .box_shadows([BoxShadow::new(0.0, 4.0, 14.0, p.shadow.into())]).cursor(CursorKind::Pointer).user_select(UserSelect::None)
                    .transition_colors().duration_ms(140).ease_out().on_hover_with(|h| h.bg(p.chip_bg_hover).border_color(SKY)))
            })
            .child(Text(move || if resend_hint_sig.get() { "New code sent" } else { "From Mail" }).test_id("rolling-otp-quicktype-caption")
                .style(move || TypedStyle::new().font_size(metrics().qt_caption_px).font_weight(500).white_space(WhiteSpace::NoWrap).color(if resend_hint_sig.get() { SKY } else { pal().muted })))
            .child(Text(VALID_CODE_DISPLAY).style(move || TypedStyle::new().font_size(metrics().qt_code_px).font_weight(600).letter_spacing(0.4).tabular_nums().color(pal().ink).white_space(WhiteSpace::NoWrap)))
    });

    let sub_style = move || TypedStyle::new().font_size(metrics().body_px).line_height_ratio(1.42).text_align(TextAlign::Center).color(pal().muted);
    Node::new().node_ref(stage_ref).test_id("rolling-otp-stage")
        .style(move || {
            let m = metrics();
            TypedStyle::col().position_relative().width_pct(100.0).height_pct(100.0)
                .align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)
                .padding_xy(m.pad_x, if m.compact { 14.0 } else { 28.0 }).bg(pal().canvas).overflow_mode(Overflow::Hidden)
        })
        .child(Node::new().style(TypedStyle::new().flex_grow(1.0)))
        .child(
            Node::new().style(move || TypedStyle::col().position_relative().width_pct(100.0).max_width_px(360.0).align_items(FlexAlign::Center).gap(metrics().section_gap))
                .child(hero_icon_view(status_sig, metrics, plane_x, plane_y, plane_scale, plane_opacity))
                .child(
                    Node::new().style(col_center(6.0))
                        .child(Text("Enter your code").style(move || TypedStyle::new().font_size(metrics().title_px).font_weight(700)
                            .letter_spacing(-0.45).line_height_ratio(1.18).text_align(TextAlign::Center).color(pal().ink)))
                        .child(Node::new().style(col_center(1.0))
                            .child(Text("We sent a 6-digit code to your email.").style(sub_style))
                            .child(Show::new(move || !metrics().compact, move || {
                                Text("Enter it below to access your purchase.").style(sub_style)
                            }))),
                )
                .child(pin_field).child(error_pill).child(footer),
        )
        .child(Node::new().style(TypedStyle::col().flex_grow(1.0).width_pct(100.0).align_items(FlexAlign::Center).justify_content(FlexJustify::FlexEnd).padding_top(12.0)).child(quicktype))
        .into_any_view()
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_tables::tables::register_core_tables;
    use nativeview_view::ReactiveSurface;

    use super::*;

    #[test]
    fn valid_code_verifies_and_unlocks_cleanly() {
        let mut m = OtpModel::new();
        assert_eq!(m.on_value_change("331"), None);
        assert_eq!((m.code.as_str(), m.status), ("331", PinInputStatus::Idle));

        let Some(TimerCmd::Verify(tok)) = m.on_value_change("331342") else { panic!("expected Verify"); };
        assert_eq!(m.status, PinInputStatus::Verifying);
        assert_eq!(m.on_complete("331342"), None);
        assert_eq!(m.on_phase_timer_finished(tok.wrapping_add(1)), PhaseOutcome::Ignored);
        assert_eq!(m.on_phase_timer_finished(tok), PhaseOutcome::Succeeded);
        assert_eq!((m.status, m.attempts), (PinInputStatus::Success, 1));

        m.on_reset_to_idle();
        assert!(m.status == PinInputStatus::Idle && m.code.is_empty() && m.focus_req);
    }

    #[test]
    fn wrong_code_clears_digits_shows_error_and_dismisses_or_interrupts_on_typing() {
        let mut m = OtpModel::new();
        let Some(TimerCmd::Verify(vtok)) = m.on_value_change("331341") else { panic!("expected Verify"); };
        let PhaseOutcome::Failed { dismiss_token } = m.on_phase_timer_finished(vtok) else { panic!("expected Failed"); };
        assert!(m.status == PinInputStatus::Error && m.code.is_empty());

        let mut natural = m.clone();
        assert_eq!(natural.on_phase_timer_finished(dismiss_token), PhaseOutcome::ErrorDismissed);
        assert!(natural.status == PinInputStatus::Idle && natural.focus_req);

        assert_eq!(m.on_value_change("3"), Some(TimerCmd::CancelPhase));
        assert_eq!((m.status, m.code.as_str()), (PinInputStatus::Idle, "3"));
        assert_eq!(m.on_phase_timer_finished(dismiss_token), PhaseOutcome::Ignored);
    }

    #[test]
    fn resend_and_autofill_manage_timers_and_focus_cleanly() {
        let mut m = OtpModel::new();
        let Some(TimerCmd::Verify(vtok)) = m.on_value_change("999999") else { panic!("expected Verify"); };
        let Some(rc) = m.on_resend() else { panic!("expected ResendCmd"); };
        assert!(rc.cancel_phase && m.resend_hint && m.focus_req && m.code.is_empty() && m.status == PinInputStatus::Idle);
        assert_eq!(m.on_phase_timer_finished(vtok), PhaseOutcome::Ignored);
        assert!(!m.on_resend_timer_finished(rc.hint_token.wrapping_add(1)));
        assert!(m.on_resend_timer_finished(rc.hint_token) && !m.resend_hint);

        let Some(TimerCmd::Verify(atok)) = m.on_autofill_valid() else { panic!("expected Verify"); };
        assert_eq!(m.code, VALID_CODE);
        assert_eq!(m.on_phase_timer_finished(atok), PhaseOutcome::Succeeded);
        assert_eq!(m.on_resend(), None);
    }

    #[test]
    fn responsive_metrics_hide_quicktype_scale_type_and_preserve_hc_border() {
        let card = LayoutMetrics::from_rect(Some(LayoutRect { x: 0.0, y: 0.0, width: 420.0, height: 316.0 }), 1.5);
        assert!(card.compact && !card.show_quicktype && (card.title_px - 22.4).abs() < 1e-3);
        let phone = LayoutMetrics::from_rect(Some(LayoutRect { x: 0.0, y: 0.0, width: 390.0, height: 844.0 }), 1.25);
        assert!(!phone.compact && phone.show_quicktype && (phone.title_px - 30.0).abs() < 1e-3 && (phone.footer_px - 16.875).abs() < 1e-3);
        assert_eq!(otp_theme(Theme::LIGHT).border.default, ColorRgba::TRANSPARENT);
        assert_ne!(otp_theme(Theme::HIGH_CONTRAST_LIGHT).border.default, ColorRgba::TRANSPARENT);
    }

    #[test]
    fn preview_and_view_mount_on_reactive_surface_without_panics() {
        register_core_tables();
        let mut preview_surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(61), preview);
        preview_surface.reconcile(FrameId(1));
        assert!(preview_surface.store().live_nodes().count() > 5);

        let mut live_surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(62), view);
        live_surface.reconcile(FrameId(1));
        assert!(live_surface.store().live_nodes().count() > 10);
    }
}
