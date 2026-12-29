//! Single authoritative transition state machine unifying stack push/pop, edge-swipe-back,
//! and adaptive [`RoutePresentation`] (`Push`, `Sheet`, `Split`, `Drawer`) on one `[0.0 ..= 1.0]`
//! coordinate. At `0.0` the front screen is fully presented; at `1.0` it has exited.

use nativeview_abi::ColorRgba;
use nativeview_physics::{SpringSpec, SpringState};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, Visibility};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{use_frame_loop, FrameLoop, SuspendedHideMode};

use crate::{
    BackGestureState, EdgeSwipeVisual, InteractiveBackGesture, NavigationAction,
    RoutePresentation, ViewId,
};

/// Minimum viewport width (dp) at which [`RoutePresentation::Split`] shows primary and detail
/// views side-by-side instead of falling back to a horizontal stack push.
pub(crate) const SPLIT_BREAKPOINT_PX: f32 = 768.0;

/// Live presentation state of a mounted route slot inside [`super::RetainedOutlet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SlotDisplayMode {
    /// Active foreground route: visible, interactive, normal flow.
    Active,
    /// Retained background route: mounted, suspended scope, `display: none`, `aria-hidden`.
    Suspended,
    /// Previous stack route revealed underneath during an interactive edge-swipe-back gesture.
    SwipeUnderlay,
    /// Previous stack route kept visible underneath a resting `Sheet` or `Drawer` with a clickable
    /// dimmed backdrop scrim that forwards presses to `pop()` (intercepted by `use_leave_guard`).
    Backdrop,
    /// A page sliding off the stack after Back, no longer interactive.
    Departing,
    /// Previous stack route kept laid out underneath an active native zoom destination so the host
    /// can anchor its zoom transition and interactive swipe-to-dismiss to the source element.
    ZoomUnderlay,
    /// Primary pane kept interactive side-by-side beside an active [`crate::RoutePresentation::Split`]
    /// detail route on wide viewports.
    SplitPrimary { rtl: bool },
    /// Active detail pane rendered side-by-side beside [`Self::SplitPrimary`] on wide viewports.
    SplitDetail { rtl: bool },
}

#[derive(Clone, Copy, PartialEq)]
struct Layers {
    front: ViewId,
    back: ViewId,
    presentation: RoutePresentation,
}

#[derive(Clone, Copy)]
pub(super) struct Slide {
    layers: LocalSignal<Option<Layers>>,
    spring: LocalSignal<SpringState>,
    pub(super) gesture: BackGestureState,
    width: LocalSignal<f32>,
    height: LocalSignal<f32>,
}

pub(super) struct Motion {
    pub(super) slide: Slide,
    clock: FrameLoop,
    dragging: bool,
}

impl Motion {
    pub(super) fn new(
        gesture: BackGestureState,
        width: LocalSignal<f32>,
        height: LocalSignal<f32>,
    ) -> Self {
        let layers = LocalSignal::new(None);
        let spring = LocalSignal::new(SpringState::settled(0.0));
        let spec = SpringSpec::from_duration_bounce(0.35, 0.0);
        let clock = use_frame_loop(move |dt| {
            let mut state = spring.peek();
            let done = state.step(&spec, dt)
                || (state.target == 1.0 && state.value >= 1.0)
                || (state.target == 0.0 && state.value <= 0.0);
            spring.set(state);
            if done {
                layers.set(None);
            }
            !done
        });
        Self {
            slide: Slide {
                layers,
                spring,
                gesture,
                width,
                height,
            },
            clock,
            dragging: false,
        }
    }

    pub(super) fn stop(&mut self) {
        self.clock.stop();
        self.dragging = false;
        if self.slide.layers.peek().is_some() {
            self.slide.layers.set(None);
        }
    }

    /// Returns whether `presentation` renders side-by-side on the current viewport width.
    #[inline]
    pub(super) fn is_split_wide(&self, presentation: RoutePresentation, has_previous: bool) -> bool {
        presentation == RoutePresentation::Split
            && has_previous
            && self.slide.width() >= SPLIT_BREAKPOINT_PX
    }

    /// Returns whether the active direction is right-to-left (tracked).
    #[inline]
    pub(super) fn is_rtl(&self) -> bool {
        self.slide.gesture.config.get().rtl
    }

    /// The other visible screen and whether it is departing on top of the new active one.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn update(
        &mut self,
        old: Option<ViewId>,
        active: ViewId,
        previous: Option<ViewId>,
        active_pres: RoutePresentation,
        old_pres: Option<RoutePresentation>,
        zoom: bool,
    ) -> Option<(ViewId, bool)> {
        let Slide {
            layers,
            spring,
            gesture,
            ..
        } = self.slide;
        let config = gesture.config.get();
        let width = self.slide.width();
        let drag = gesture.is_active() && previous.is_some();
        let pair = layers.get();
        let changed = old.is_some_and(|view| view != active);
        if changed && gesture.is_active() {
            gesture.cancel();
        }
        if zoom
            || config.reduced_motion
            || self.is_split_wide(active_pres, previous.is_some())
            || (changed
                && old_pres == Some(RoutePresentation::Split)
                && width >= SPLIT_BREAKPOINT_PX)
        {
            self.stop();
            return None;
        }
        let eff_pres = |p: RoutePresentation| match p {
            RoutePresentation::Split => RoutePresentation::Push,
            other => other,
        };
        if drag && !changed {
            self.clock.stop();
            self.dragging = true;
            let back = previous?;
            let next = Layers {
                front: active,
                back,
                presentation: eff_pres(active_pres),
            };
            if pair != Some(next) {
                layers.set(Some(next));
            }
            return Some((back, false));
        }
        if self.dragging || changed {
            let released = std::mem::take(&mut self.dragging);
            let back = matches!(
                gesture.action.peek(),
                NavigationAction::Pop | NavigationAction::PopToRoot
            );
            let next = if !changed && released {
                pair?
            } else if back {
                Layers {
                    front: old?,
                    back: active,
                    presentation: eff_pres(old_pres.unwrap_or(active_pres)),
                }
            } else if matches!(
                gesture.action.peek(),
                NavigationAction::Push | NavigationAction::DeepLink
            ) {
                Layers {
                    front: active,
                    back: old?,
                    presentation: eff_pres(active_pres),
                }
            } else {
                self.stop();
                return None;
            };
            if width <= 0.0 {
                self.stop();
                return None;
            }
            let axis_span = if next.presentation == RoutePresentation::Sheet {
                self.slide.height().max(1.0)
            } else {
                width
            };
            let target = if next.front == active { 0.0 } else { 1.0 };
            let state = if pair != Some(next) {
                SpringState::new(1.0 - target, target)
            } else if released {
                let (progress, speed) = gesture.release.peek();
                SpringState::with_velocity(progress, speed / axis_span, target)
            } else {
                let mut state = spring.peek();
                state.retarget(target);
                state
            };
            spring.set(state);
            if pair != Some(next) {
                layers.set(Some(next));
            }
            self.clock.start();
        }
        let pair = layers.peek()?;
        Some(if pair.front == active {
            (pair.back, false)
        } else {
            (pair.front, true)
        })
    }
}

impl Slide {
    fn width(self) -> f32 {
        let width = self.width.get();
        if width > 0.0 { width } else { self.gesture.measured.get() }
    }

    fn height(self) -> f32 {
        let height = self.height.get();
        if height > 0.0 {
            height
        } else {
            let mh = self.gesture.measured_height.get();
            if mh > 0.0 { mh } else { self.width() }
        }
    }

    fn progress(self) -> f32 {
        if self.gesture.is_active() {
            self.gesture.progress()
        } else {
            self.spring.get().value
        }
    }

    fn sample(self) -> EdgeSwipeVisual {
        let gesture = self.gesture;
        let progress = self.progress();
        let width = self.width();
        if width <= 0.0 {
            return gesture.visual();
        }
        InteractiveBackGesture::new(gesture.config.get()).visual_for(progress, width)
    }

    pub(super) fn transform(self, view: ViewId) -> Option<Transform2D> {
        let pair = self.layers.get()?;
        if self.gesture.config.get().reduced_motion {
            return None;
        }
        match pair.presentation {
            RoutePresentation::Push | RoutePresentation::Split => {
                let x = if pair.front == view {
                    self.sample().active_translate_x
                } else if pair.back == view {
                    self.sample().underlay_translate_x
                } else {
                    0.0
                };
                (x != 0.0).then(|| Transform2D::translate(x, 0.0))
            }
            RoutePresentation::Sheet => {
                if pair.front != view {
                    return None;
                }
                let y = self.progress().clamp(0.0, 1.0) * self.height();
                (y != 0.0).then(|| Transform2D::translate(0.0, y))
            }
            RoutePresentation::Drawer => {
                if pair.front != view {
                    return None;
                }
                let dir = if self.gesture.config.get().rtl { 1.0 } else { -1.0 };
                let x = dir * self.progress().clamp(0.0, 1.0) * self.width();
                (x != 0.0).then(|| Transform2D::translate(x, 0.0))
            }
        }
    }

    pub(super) fn scrim(self, view: ViewId, mode: SlotDisplayMode) -> f32 {
        let max_alpha = self.gesture.config.get().scrim_max_alpha.clamp(0.0, 1.0);
        if let Some(pair) = self.layers.get()
            && pair.back == view
        {
            return match pair.presentation {
                RoutePresentation::Sheet | RoutePresentation::Drawer => {
                    (1.0 - self.progress().clamp(0.0, 1.0)) * max_alpha
                }
                RoutePresentation::Push | RoutePresentation::Split => self.sample().scrim_alpha,
            };
        }
        if mode == SlotDisplayMode::Backdrop {
            max_alpha
        } else {
            0.0
        }
    }
}

pub(super) fn slot_style(
    mode: SlotDisplayMode,
    is_dialog: bool,
    view: ViewId,
    slide: Slide,
) -> TypedStyle {
    let style = match mode {
        SlotDisplayMode::Suspended => return SuspendedHideMode::DisplayNone.hidden_style(),
        SlotDisplayMode::Active => {
            let base = TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .height_pct(100.0);
            if is_dialog { base.pointer_events_none() } else { base }
        }
        SlotDisplayMode::Backdrop => TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left_px(0.0),
        SlotDisplayMode::SplitPrimary { rtl } => {
            let s = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .width_pct(35.0);
            if rtl { s.inset_right_px(0.0) } else { s.inset_left_px(0.0) }
        }
        SlotDisplayMode::SplitDetail { rtl } => {
            let s = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .width_pct(65.0);
            if rtl { s.inset_left_px(0.0) } else { s.inset_right_px(0.0) }
        }
        _ => TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left_px(0.0)
            .pointer_events_none(),
    };
    let style = style.display(Display::Flex).visibility(Visibility::Visible);
    match slide.transform(view) {
        Some(transform) => style.transform(transform),
        None => style,
    }
}

pub(super) fn underlay_scrim(alpha: f32, interactive: bool) -> TypedStyle {
    if alpha <= 0.0 && !interactive {
        return TypedStyle::new().display(Display::None).pointer_events_none();
    }
    let alpha = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    let style = TypedStyle::new()
        .display(Display::Flex)
        .position_absolute()
        .inset_top_px(0.0)
        .inset_right_px(0.0)
        .inset_bottom_px(0.0)
        .inset_left_px(0.0)
        .visibility(Visibility::Visible)
        .background(ColorRgba::rgba(0, 0, 0, alpha));
    if interactive { style } else { style.pointer_events_none() }
}
