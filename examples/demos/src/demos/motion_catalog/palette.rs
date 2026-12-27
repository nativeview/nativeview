//! Studio palette, spring presets, scaled animation helpers, and shared card chrome for the
//! Motion Catalog showcase.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_haptics::{NodeHapticExt, PressHaptic};
use nativeview_motion::value::{ActiveAnimation, with_spring};
use nativeview_motion::{MotionPreference, MotionValues, SpringSpec};
use nativeview_reactive::{LocalSignal, ReadSignal, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{BoxShadow, Interaction, Overflow, UserSelect};
use nativeview_ui::parts::{ReducedMotion, use_trait};
use nativeview_ui::{Theme, use_theme};
use nativeview_view::{AnyModifier, FrameLoop, Node, table_fn, use_frame_loop, use_style_env};

/// Signature electric blue used across active states, routes, charts, and completion morphs.
pub const BLUE: ColorRgba = ColorRgba::rgb(0x1D, 0x5B, 0xFF);
/// Soft translucent blue tint for sparkline fills, halos, and subtle hover rings.
pub const BLUE_SOFT: ColorRgba = ColorRgba::rgba(0x1D, 0x5B, 0xFF, 0x24);
/// Signature basketball-court orange for the "Shoot a three" pill.
pub const COURT_ORANGE: ColorRgba = ColorRgba::rgb(0xFF, 0x8A, 0x3D);
/// Deep basketball leather orange for the arcing ball.
pub const BALL_ORANGE: ColorRgba = ColorRgba::rgb(0xE8, 0x5D, 0x1A);
/// Crisp white ink for dark pills and active badges.
pub const WHITE: ColorRgba = ColorRgba::rgb(0xFF, 0xFF, 0xFF);

/// Snappy spring for pill glides, toggle snaps, and button feedback (`zeta ≈ 0.84`).
pub const SNAP_SPRING: SpringSpec = SpringSpec::from_raw(420.0, 34.0, 1.0);
/// Silky spring for charts, gauges, card deck shifts, and height expansions (`zeta ≈ 0.88`).
pub const SILKY_SPRING: SpringSpec = SpringSpec::from_raw(280.0, 29.0, 1.0);
/// Playful spring with gentle overshoot for basketball net, eye tracking, and card pops (`zeta ≈ 0.65`).
pub const BOUNCY_SPRING: SpringSpec = SpringSpec::from_raw(360.0, 24.0, 1.0);

/// Light/dark architectural studio tokens matching the tactile neutral board aesthetic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogPalette {
    /// Outer studio board canvas.
    pub canvas: ColorRgba,
    /// Primary elevated card surface.
    pub card: ColorRgba,
    /// Recessed inset surface (tracks, muted pills, battery strip).
    pub inset: ColorRgba,
    /// Secondary muted control fill (inactive toggles, slider empty rail, inactive bars).
    pub muted_fill: ColorRgba,
    /// Primary high-contrast ink.
    pub ink: ColorRgba,
    /// Secondary readable label ink.
    pub ink_secondary: ColorRgba,
    /// Quiet caption/axis ink.
    pub ink_tertiary: ColorRgba,
    /// Signature carbon pill fill (inverted on dark theme for crisp contrast).
    pub pill_fill: ColorRgba,
    /// Ink inside [`Self::pill_fill`].
    pub pill_ink: ColorRgba,
    /// Subtle hairline card border.
    pub border: ColorRgba,
    /// Subtle internal divider stroke.
    pub divider: ColorRgba,
    /// Soft card ambient drop shadow color.
    pub shadow_ambient: ColorRgba,
    /// Crisp card contact shadow color.
    pub shadow_contact: ColorRgba,
    /// Focus-visible keyboard ring accent.
    pub focus: ColorRgba,
    /// Polarity-aware high-contrast blue accent for icons, strokes, and active chips.
    pub accent: ColorRgba,
    /// Whether dark theme is active.
    pub dark: bool,
}

impl CatalogPalette {
    /// Resolves palette tokens from the active [`Theme`].
    #[inline]
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        if theme.is_dark() {
            Self {
                canvas: ColorRgba::rgb(0x0B, 0x0E, 0x14),
                card: ColorRgba::rgb(0x14, 0x18, 0x21),
                inset: ColorRgba::rgb(0x1B, 0x20, 0x2C),
                muted_fill: ColorRgba::rgb(0x25, 0x2C, 0x3A),
                ink: ColorRgba::rgb(0xF5, 0xF7, 0xFA),
                ink_secondary: ColorRgba::rgb(0xA1, 0xA9, 0xB8),
                ink_tertiary: ColorRgba::rgb(0x73, 0x7C, 0x8D),
                pill_fill: ColorRgba::rgb(0xF5, 0xF7, 0xFA),
                pill_ink: ColorRgba::rgb(0x0F, 0x11, 0x15),
                border: ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0x16),
                divider: ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0x12),
                shadow_ambient: ColorRgba::rgba(0x00, 0x00, 0x00, 0x4C),
                shadow_contact: ColorRgba::rgba(0x00, 0x00, 0x00, 0x66),
                focus: ColorRgba::rgb(0x60, 0x92, 0xFF),
                accent: ColorRgba::rgb(0x60, 0x92, 0xFF),
                dark: true,
            }
        } else {
            Self {
                canvas: ColorRgba::rgb(0xF4, 0xF5, 0xF7),
                card: WHITE,
                inset: ColorRgba::rgb(0xF2, 0xF3, 0xF5),
                muted_fill: ColorRgba::rgb(0xE2, 0xE4, 0xE9),
                ink: ColorRgba::rgb(0x11, 0x12, 0x15),
                ink_secondary: ColorRgba::rgb(0x6A, 0x70, 0x7B),
                ink_tertiary: ColorRgba::rgb(0x90, 0x96, 0xA2),
                pill_fill: ColorRgba::rgb(0x11, 0x12, 0x15),
                pill_ink: WHITE,
                border: ColorRgba::rgba(0x0F, 0x17, 0x2A, 0x0E),
                divider: ColorRgba::rgba(0x0F, 0x17, 0x2A, 0x10),
                shadow_ambient: ColorRgba::rgba(0x0F, 0x17, 0x2A, 0x10),
                shadow_contact: ColorRgba::rgba(0x0F, 0x17, 0x2A, 0x09),
                focus: BLUE,
                accent: BLUE,
                dark: false,
            }
        }
    }
}

/// Resolves the current [`CatalogPalette`] reactively from `use_theme()`.
#[inline]
#[must_use]
pub fn palette() -> CatalogPalette {
    CatalogPalette::from_theme(&use_theme())
}

/// Returns `true` when either the OS reduced-motion trait, style environment, or the studio's
/// reduced-motion override (`MotionValues::global().preference()`) is enabled.
#[inline]
#[must_use]
pub fn is_reduced_motion() -> bool {
    use_trait::<ReducedMotion>()
        || use_style_env().reduced_motion
        || MotionValues::global().with_arena_ref(|a| a.preference()) == MotionPreference::Reduce
}

/// Returns `true` when the active document direction is right-to-left.
#[inline]
#[must_use]
pub fn is_rtl() -> bool {
    use_style_env().is_rtl
}

/// Returns the current global motion playback speed multiplier (`1.0`, `0.5`, `0.25`, …).
#[inline]
#[must_use]
pub fn motion_time_scale() -> f32 {
    let s = MotionValues::global().time_scale();
    if s.is_finite() && s > 0.0 { s } else { 1.0 }
}

/// Linearly blends two RGBA colors by `t ∈ [0, 1]`.
#[inline]
#[must_use]
pub fn lerp_color(a: ColorRgba, b: ColorRgba, t: f32) -> ColorRgba {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    let mix = |x: u8, y: u8| -> u8 {
        ((f32::from(x) + (f32::from(y) - f32::from(x)) * t).round()).clamp(0.0, 255.0) as u8
    };
    ColorRgba::rgba(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), mix(a.a, b.a))
}

/// Frame loop wrapper that multiplies `dt_s` by [`motion_time_scale`] so slow-motion controls
/// (`1× / 0.5× / 0.25×`) apply uniformly to continuous physics and procedural timelines.
pub fn use_scaled_loop(mut step: impl FnMut(f32) -> bool + 'static) -> FrameLoop {
    use_frame_loop(move |dt_s| step(dt_s * motion_time_scale()))
}

/// Continuous simulation loop that automatically pauses/snaps under reduced motion and restarts
/// cleanly when reduced motion turns back off or `enabled()` becomes `true`.
pub fn use_continuous_loop(
    enabled: impl Fn() -> bool + 'static,
    mut on_reduce_snap: impl FnMut() + 'static,
    mut step: impl FnMut(f32) -> bool + 'static,
) -> FrameLoop {
    let was_reduced = Cell::new(false);
    let frames = use_scaled_loop(move |dt| {
        if MotionValues::global().with_arena_ref(|a| a.preference()) == MotionPreference::Reduce {
            if !was_reduced.replace(true) {
                on_reduce_snap();
            }
            // Keep polling quietly without writing signals so toggling studio Reduce Motion OFF
            // resumes immediately without remounting.
            return true;
        }
        was_reduced.set(false);
        step(dt)
    });
    let frames_eff = frames.clone();
    create_effect(move || {
        let on = enabled();
        let os_reduced = use_trait::<ReducedMotion>() || use_style_env().reduced_motion;
        untrack(|| {
            if on && !os_reduced {
                frames_eff.start();
            } else {
                frames_eff.stop();
            }
        });
    });
    frames
}

struct SpringPlayer {
    value: LocalSignal<f32>,
    velocity: LocalSignal<f32>,
    active: RefCell<Option<ActiveAnimation>>,
    last_target: Cell<f32>,
}

impl SpringPlayer {
    fn retarget(&self, target: f32, spec: SpringSpec, reduced: bool) {
        let target = if target.is_finite() { target } else { 0.0 };
        self.last_target.set(target);
        if reduced {
            *self.active.borrow_mut() = None;
            self.velocity.set_if_changed(0.0);
            self.value.set_if_changed(target);
            return;
        }
        let cur = self.value.peek();
        let vel = self.velocity.peek();
        if (cur - target).abs() < 1e-4 && vel.abs() < 1e-3 {
            *self.active.borrow_mut() = None;
            self.velocity.set_if_changed(0.0);
            self.value.set_if_changed(target);
            return;
        }
        let anim = with_spring(target, spec).start(cur, vel, MotionPreference::Full);
        *self.active.borrow_mut() = Some(anim);
    }

    fn advance(&self, dt_s: f32) -> bool {
        let Some(mut anim) = self.active.take() else {
            return false;
        };
        if is_reduced_motion() {
            let final_v = self.last_target.get();
            self.velocity.set_if_changed(0.0);
            self.value.set_if_changed(final_v);
            return false;
        }
        let done = anim.seek(anim.elapsed_s() + dt_s);
        self.velocity.set_if_changed(if done { 0.0 } else { anim.velocity() });
        if !done {
            *self.active.borrow_mut() = Some(anim);
        }
        self.value.set_if_changed(anim.value());
        !done
    }

    fn snap_finish(&self) {
        let target = self.last_target.get();
        *self.active.borrow_mut() = None;
        self.velocity.set_if_changed(0.0);
        self.value.set_if_changed(target);
    }
}

/// Spring-animated scalar signal returning `(value, velocity)` that honors both
/// [`motion_time_scale`] and [`is_reduced_motion`], sleeping with zero CPU at rest.
pub fn use_spring_pair(
    initial: f32,
    spec: SpringSpec,
    target: impl Fn() -> f32 + 'static,
) -> (ReadSignal<f32>, ReadSignal<f32>) {
    let init = if initial.is_finite() { initial } else { 0.0 };
    let value = LocalSignal::new(init);
    let velocity = LocalSignal::new(0.0f32);
    let player = Rc::new(SpringPlayer {
        value,
        velocity,
        active: RefCell::new(None),
        last_target: Cell::new(init),
    });
    let step_player = Rc::clone(&player);
    let frames = use_scaled_loop(move |dt_s| step_player.advance(dt_s));

    let started = Cell::new(false);
    create_effect(move || {
        let next = target();
        let reduced = is_reduced_motion();
        untrack(|| {
            if !started.replace(true) {
                player.last_target.set(next);
                value.set_if_changed(next);
                return;
            }
            player.retarget(next, spec, reduced);
            if player.active.borrow().is_some() {
                if !frames.start() {
                    player.snap_finish();
                }
            } else {
                frames.stop();
            }
        });
    });

    (value.read_only(), velocity.read_only())
}

/// Spring-animated scalar signal honoring [`motion_time_scale`] and [`is_reduced_motion`].
pub fn use_spring_signal(
    initial: f32,
    spec: SpringSpec,
    target: impl Fn() -> f32 + 'static,
) -> ReadSignal<f32> {
    use_spring_pair(initial, spec, target).0
}

/// Elevated white/carbon studio card style with crisp hairline border and layered shadow.
#[must_use]
pub fn card_style(p: &CatalogPalette, radius: f32) -> TypedStyle {
    TypedStyle::col()
        .width_pct(100.0)
        .min_width_px(0.0)
        .bg(p.card)
        .radius(radius)
        .border(1.0, p.border)
        .box_shadows([
            BoxShadow::new(0.0, 1.0, 2.0, p.shadow_contact.into()),
            BoxShadow::new(0.0, 8.0, 22.0, p.shadow_ambient.into()),
        ])
        .user_select(UserSelect::None)
}

/// Floating pill bar surface style (tabs, pagination, date strip, formatting toolbar).
#[must_use]
pub fn pill_surface_style(p: &CatalogPalette) -> TypedStyle {
    TypedStyle::row()
        .width_pct(100.0)
        .min_width_px(0.0)
        .align_items(FlexAlign::Center)
        .bg(p.card)
        .radius(999.0)
        .border(1.0, p.border)
        .box_shadows([
            BoxShadow::new(0.0, 1.0, 2.0, p.shadow_contact.into()),
            BoxShadow::new(0.0, 6.0, 18.0, p.shadow_ambient.into()),
        ])
        .user_select(UserSelect::None)
}

/// Attaches keyboard focusability (`tabindex="0"`) to custom interactive nodes.
#[must_use]
pub fn focusable_mod() -> AnyModifier {
    AnyModifier::new(table_fn(|tx, id| {
        tx.edit::<Interaction>(id).focusable(true).tab_index(Some(0));
    }))
}

/// Attaches keyboard focusability (`tabindex="0"`), selection haptic, press handler, and
/// `Enter`/`Space` keyboard activation to a custom interactive button node.
pub fn wire_button_activation(node: Node, action: impl Fn() + Clone + 'static) -> Node {
    let press_action = action.clone();
    node.with(focusable_mod())
        .haptic(PressHaptic::Selection)
        .on_press(move |_| press_action())
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if matches!(cx.event().key(), "Enter" | " ") {
                cx.stop_propagation();
                action();
            }
        })
}

/// Attaches a crisp keyboard focus-visible outline without altering the caller's cursor.
#[must_use]
pub fn focus_ring_style(style: TypedStyle, focus_color: ColorRgba) -> TypedStyle {
    style.on_focus_visible_with(move |patch| patch.outline(2.0, focus_color).outline_offset(2.0))
}

/// Attaches a crisp keyboard focus-visible outline and pointer cursor to an interactive style.
#[must_use]
pub fn interactive_style(style: TypedStyle, focus_color: ColorRgba) -> TypedStyle {
    focus_ring_style(style, focus_color).cursor(CursorKind::Pointer)
}

/// Centered row helper.
#[inline]
#[must_use]
pub fn row_center(gap: f32) -> TypedStyle {
    TypedStyle::row()
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::Center)
        .gap(gap)
}

/// Centered column helper.
#[inline]
#[must_use]
pub fn col_center(gap: f32) -> TypedStyle {
    TypedStyle::col()
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::Center)
        .gap(gap)
}

/// Convenience card wrapper node with `test_id`, `radius = 22.0`, and `overflow = Hidden`.
pub fn card_node(test_id: &'static str, pad_x: f32, pad_y: f32) -> Node {
    Node::new().test_id(test_id).style(move || {
        let p = palette();
        card_style(&p, 22.0)
            .padding_xy(pad_x, pad_y)
            .overflow(Overflow::Hidden)
    })
}
