//! Presentation mode enum and per-slot style / scrim helpers backing [`super::RetainedOutlet`].

use nativeview_abi::ColorRgba;
use nativeview_style::{SemanticShadow, TypedStyle};
use nativeview_tables::tables::{Display, Visibility};
use nativeview_view::SuspendedHideMode;

use super::slide::Slide;

/// Live presentation state of a mounted route slot inside [`super::RetainedOutlet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SlotDisplayMode {
    /// Active foreground route: visible, interactive, normal flow.
    Active,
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

pub(super) fn slot_style<K: Copy + Eq + 'static>(
    mode: SlotDisplayMode,
    is_dialog: bool,
    view: K,
    slide: Slide<K>,
) -> TypedStyle {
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
    let style = match slide.transform(view) {
        Some(transform) => style.transform(transform),
        None => style,
    };
    let style = if slide.casts_shadow(view) {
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
