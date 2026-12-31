//! Presentation mode enum and per-slot style / scrim helpers backing [`super::RetainedOutlet`].

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::LocalSignal;
use nativeview_style::{SemanticShadow, TypedStyle};
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::{
    AriaRole, CursorKind, Display, Interaction, Overflow, Visibility,
};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{AnyView, AriaProps, Node, OptTextProp, Show, SuspendedHideMode, table_fn};

use super::slide::Slide;

/// Resting horizontal/uniform scale of a [`SlotDisplayMode::CardUnderlay`] behind an active card.
pub(super) const CARD_UNDERLAY_REST_SCALE: f32 = 0.94;

/// Live presentation state of a mounted route slot inside [`super::RetainedOutlet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SlotDisplayMode {
    /// Active foreground route: visible, interactive, normal flow.
    Active,
    /// Active foreground card in a [`crate::RoutePresentation::CardStack`] with a visible top
    /// `peek_px` inset revealing the underlying card's edge and `radius_px` top corners.
    CardActive { peek_px: u16, radius_px: u16 },
    /// Underlying card kept mounted and visible at rest beneath [`Self::CardActive`], preserving
    /// scroll state while exposing its top `peek_px` strip as a back-navigation target.
    CardUnderlay { peek_px: u16, radius_px: u16 },
    /// Retained background route: mounted, suspended scope, `display: none`, `aria-hidden`.
    Suspended,
    /// Previous stack route revealed underneath during an interactive edge-swipe-back gesture.
    SwipeUnderlay,
    /// The neighboring tab preview, retained on cancellation for later visits.
    Page,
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
    SplitPrimary { rtl: bool, detail_pct: u8 },
    /// Active detail pane rendered side-by-side beside [`Self::SplitPrimary`] on wide viewports.
    SplitDetail { rtl: bool, detail_pct: u8 },
}

impl SlotDisplayMode {
    /// Whether people can use the page: it is in front, or beside the one in front.
    #[inline]
    pub(super) const fn is_in_use(self) -> bool {
        self.is_foreground_active() || matches!(self, Self::SplitPrimary { .. })
    }

    #[inline]
    pub(super) const fn is_foreground_active(self) -> bool {
        matches!(
            self,
            Self::Active | Self::CardActive { .. } | Self::SplitDetail { .. }
        )
    }

    #[inline]
    pub(super) const fn is_card_underlay(self) -> bool {
        matches!(self, Self::CardUnderlay { .. })
    }
}

fn apply_top_corners(style: TypedStyle, radius_px: f32) -> TypedStyle {
    if radius_px <= 0.1 {
        return style;
    }
    let top = CornerSpec::new(radius_px, CornerKind::Squircle);
    let bottom = CornerSpec::new(0.0, CornerKind::Round);
    style
        .radius(radius_px)
        .corners(top, top, bottom, bottom)
        .overflow(Overflow::Hidden)
}

pub(super) fn slot_style<K: Copy + Eq + 'static>(
    mode: SlotDisplayMode,
    is_dialog: bool,
    view: K,
    slide: Slide<K>,
) -> TypedStyle {
    let reduced = slide.is_reduced_motion();
    let style = match mode {
        SlotDisplayMode::Suspended => return SuspendedHideMode::DisplayNone.hidden_style(),
        SlotDisplayMode::Active => {
            let base = TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .height_pct(100.0);
            if is_dialog {
                base.pointer_events_none()
            } else {
                base
            }
        }
        SlotDisplayMode::CardActive { peek_px, radius_px } => {
            let base = TypedStyle::new()
                .position_absolute()
                .inset_top_px(f32::from(peek_px))
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0);
            apply_top_corners(base, f32::from(radius_px))
        }
        SlotDisplayMode::CardUnderlay { radius_px, .. } => {
            let p = slide.card_progress();
            let base = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .pointer_events_none();
            let r = f32::from(radius_px) * (1.0 - p);
            let base = apply_top_corners(base, r);
            if !reduced {
                let scale = CARD_UNDERLAY_REST_SCALE + (1.0 - CARD_UNDERLAY_REST_SCALE) * p;
                if (1.0 - scale).abs() > 1e-4 {
                    base.transform(
                        Transform2D::IDENTITY
                            .with_scale(scale)
                            .with_origin(0.5, 0.0),
                    )
                } else {
                    base
                }
            } else {
                base
            }
        }
        SlotDisplayMode::Backdrop => TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left_px(0.0),
        SlotDisplayMode::SplitPrimary { rtl, detail_pct } => {
            let s = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .width_pct(100.0 - f32::from(detail_pct));
            if rtl {
                s.inset_right_px(0.0)
            } else {
                s.inset_left_px(0.0)
            }
        }
        SlotDisplayMode::SplitDetail { rtl, detail_pct } => {
            let s = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .width_pct(f32::from(detail_pct));
            if rtl {
                s.inset_left_px(0.0)
            } else {
                s.inset_right_px(0.0)
            }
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
    let style = if matches!(mode, SlotDisplayMode::CardUnderlay { .. }) {
        style
    } else {
        match slide.transform(view) {
            Some(transform) => style.transform(transform),
            None => style,
        }
    };
    let casts_card_shadow =
        matches!(mode, SlotDisplayMode::CardActive { .. }) && !reduced;
    let style = if casts_card_shadow || slide.casts_shadow(view) {
        let theme = nativeview_view::use_theme_values();
        style.box_shadows_arc(theme.shadow(SemanticShadow::Lg).clone())
    } else {
        style
    };
    let op = slide.opacity(view);
    if op < 1.0 {
        style.opacity(op)
    } else {
        style
    }
}

/// Formats the accessible label for an exposed [`crate::RoutePresentation::CardStack`] peek strip.
pub(super) fn card_peek_label(title: Option<&str>) -> Cow<'static, str> {
    match title {
        Some(t) if !t.is_empty() => Cow::Owned(format!("Back to {t}")),
        _ => Cow::Borrowed("Back"),
    }
}

/// Interactive top peeking strip rendered as a sibling above an inert
/// [`SlotDisplayMode::CardUnderlay`] (mounted conditionally via `Show` so non-`CardStack`
/// routes allocate zero nodes and zero `KeyDown` listeners).
pub(super) fn card_peek_strip_view(
    peek_px: impl Fn() -> u16 + 'static,
    label: OptTextProp,
    on_pop: impl Fn() + Copy + 'static,
) -> AnyView {
    AnyView::new(
        Node::new()
            .data_slot("card-stack-peek")
            .aria(AriaProps::new().role(AriaRole::Button).label(label))
            .with(table_fn(|tx, node| {
                tx.edit::<Interaction>(node)
                    .focusable(true)
                    .tab_index(Some(0));
            }))
            .style(move || {
                TypedStyle::new()
                    .display(Display::Flex)
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_left_px(0.0)
                    .inset_right_px(0.0)
                    .height_px(f32::from(peek_px()).max(1.0))
                    .visibility(Visibility::Visible)
                    .cursor(CursorKind::Pointer)
            })
            .on_press(move |ev| {
                ev.stop_propagation();
                on_pop();
            })
            .on_key(InteractionEvent::KeyDown, move |ev| {
                let key = ev.event();
                if !key.is_composing()
                    && !key.meta()
                    && !key.ctrl()
                    && !key.alt()
                    && matches!(key.key(), "Enter" | " ")
                {
                    ev.prevent_default();
                    ev.stop_propagation();
                    on_pop();
                }
            }),
    )
}

/// Conditional sibling overlay mounting [`card_peek_strip_view`] strictly while `peek` is `Some`.
pub(super) fn card_peek_overlay(
    peek: LocalSignal<Option<(u16, Cow<'static, str>)>>,
    on_pop: impl Fn() + Copy + 'static,
) -> AnyView {
    AnyView::new(Show::new(
        move || peek.with(Option::is_some),
        move || {
            card_peek_strip_view(
                move || peek.with(|p| p.as_ref().map_or(10, |(px, _)| *px)),
                OptTextProp::Derived(Box::new(move || {
                    peek.with(|p| p.as_ref().map(|(_, lbl)| lbl.clone()))
                })),
                on_pop,
            )
        },
    ))
}

pub(crate) fn underlay_scrim(alpha: f32, interactive: bool) -> TypedStyle {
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
    if interactive {
        style
    } else {
        style.pointer_events_none()
    }
}
