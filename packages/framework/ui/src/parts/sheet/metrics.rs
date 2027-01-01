//! Theme-derived [`SheetDockMetrics`] tokens for [`crate::SheetDock`] (zero hardcoded layout magic
//! numbers; scales with `Theme` density, Dynamic Type typography, high-contrast flat elevation,
//! and Light/Dark polarity).

use crate::parts::Rgba;
use nativeview_abi::{Dimension, EdgeInsets};
use nativeview_style::TypedStyle;
use nativeview_tables::PositionMode;
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::BoxShadow;

use crate::theme::{Breakpoint, Layer, Theme};

/// Theme-derived geometry, spacing, radius, stacking, and elevation metrics for [`crate::SheetDock`].
///
/// Pure `Copy` value type with zero heap allocations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetDockMetrics {
    /// Minimum logical height of the docked sheet lip (excluding bottom safe-area inset).
    pub min_height: f32,
    /// Maximum width of the centered sheet lip on medium/expanded viewports.
    pub wide_max_width: f32,
    /// Minimum width of the centered sheet lip on medium/expanded viewports.
    pub wide_min_width: f32,
    /// Minimum horizontal viewport margin on medium/expanded viewports.
    pub horizontal_margin: f32,
    /// Horizontal content padding inside the docked lip.
    pub padding_x: f32,
    /// Top padding above the dock content when the built-in grabber bar is hidden.
    pub padding_top_without_grabber: f32,
    /// Top padding between the grabber bar and the dock content when the grabber is shown.
    pub padding_top_with_grabber: f32,
    /// Bottom content padding above the home-indicator safe area.
    pub padding_bottom: f32,
    /// Top continuous squircle corner radius on compact (mobile) full-width lips.
    pub corner_radius_compact: f32,
    /// Top continuous squircle corner radius on wide (tablet/desktop) centered lips.
    pub corner_radius_wide: f32,
    /// Stacking z-index (`Layer::Drawer.z()`), cleanly below popovers and open modal sheets.
    pub z_index: i32,
    /// Soft upward ambient shadow casting above the bottom sheet lip (`None` in flat/HC themes).
    pub ambient_shadow: Option<BoxShadow>,
    /// Subtle upward contact rim shadow separating the lip from underlying content.
    pub contact_shadow: Option<BoxShadow>,
}

impl SheetDockMetrics {
    /// Derives canonical docked-sheet lip metrics from `theme` tokens (zero heap allocations).
    #[inline]
    pub fn from_theme(theme: &Theme) -> Self {
        let min_height =
            (theme.typography.ui.line_height_px() + theme.spacing.lg * 2.0 + theme.spacing.sm)
                .max(48.0);
        let ambient_shadow = theme.elevation.overlay.map(|ov| {
            BoxShadow::new(
                0.0,
                -ov.offset_y.abs().min(6.0),
                ov.blur_radius.max(24.0),
                ov.color,
            )
        });
        let contact_shadow = theme.elevation.overlay.map(|ov| {
            let rim_a = ((u16::from(ov.color.a()) * 55) / 100).min(255) as u8;
            BoxShadow::new(
                0.0,
                -1.0,
                4.0,
                Rgba::new(ov.color.r(), ov.color.g(), ov.color.b(), rim_a),
            )
        });
        Self {
            min_height,
            wide_max_width: theme.spacing.xxl * 13.75,
            wide_min_width: theme.spacing.xxl * 8.75,
            horizontal_margin: theme.spacing.lg,
            padding_x: theme.spacing.lg + theme.spacing.xs,
            padding_top_without_grabber: theme.spacing.md + theme.spacing.xs * 0.5,
            padding_top_with_grabber: theme.spacing.xs * 0.5,
            padding_bottom: theme.spacing.md,
            corner_radius_compact: (theme.radius.xl + theme.spacing.sm).max(20.0),
            corner_radius_wide: (theme.radius.xl + theme.spacing.xs).max(16.0),
            z_index: Layer::Drawer.z(),
            ambient_shadow,
            contact_shadow,
        }
    }

    /// Returns `true` when `viewport_w` resolves to a medium or expanded [`Breakpoint`] (tablet /
    /// desktop), switching the floating lip from full-width edge-flush to a centered bottom lip.
    #[inline]
    pub fn is_wide(&self, viewport_w: f32) -> bool {
        viewport_w.is_finite()
            && viewport_w > 100.0
            && Breakpoint::from_width(viewport_w) != Breakpoint::Compact
    }

    /// Resolves the top continuous squircle corner radius for `viewport_w`, honoring `override_r`.
    #[inline]
    pub fn resolved_corner_radius(&self, viewport_w: f32, override_r: Option<f32>) -> f32 {
        let wide = self.is_wide(viewport_w);
        match override_r.filter(|v| v.is_finite() && *v >= 0.0) {
            Some(r) if wide => r.min(self.corner_radius_wide),
            Some(r) => r,
            None if wide => self.corner_radius_wide,
            None => self.corner_radius_compact,
        }
    }

    /// Resolves the centered floating dock width for a wide viewport of width `viewport_w`.
    #[inline]
    pub fn resolved_wide_width(&self, viewport_w: f32) -> f32 {
        let avail = (viewport_w - self.horizontal_margin * 2.0).max(self.wide_min_width);
        self.wide_max_width.min(avail)
    }

    /// Computes content padding inside the docked lip, covering the bottom safe area seamlessly.
    #[inline]
    pub fn content_padding(&self, safe_bottom: f32, show_grabber: bool) -> EdgeInsets {
        let sb = if safe_bottom.is_finite() && safe_bottom > 0.0 {
            safe_bottom
        } else {
            0.0
        };
        EdgeInsets {
            top: if show_grabber {
                self.padding_top_with_grabber
            } else {
                self.padding_top_without_grabber
            },
            right: self.padding_x,
            bottom: sb.max(self.padding_bottom),
            left: self.padding_x,
        }
    }

    /// Builds the dynamic geometry, continuous top squircle corners, hairline rim borders, and
    /// upward ambient shadow for a floating bottom [`crate::SheetDock`]. Surface fill & hover
    /// states are styled via [`crate::SheetDockRecipe`] so recipe themes and `class` overrides
    /// compose cleanly without specificity clashes.
    pub fn floating_root_style(
        &self,
        theme: &Theme,
        safe_bottom: f32,
        viewport_w: f32,
        corner_radius_override: Option<f32>,
    ) -> TypedStyle {
        let sb = if safe_bottom.is_finite() && safe_bottom > 0.0 {
            safe_bottom
        } else {
            0.0
        };
        let wide = self.is_wide(viewport_w);
        let top_r = self.resolved_corner_radius(viewport_w, corner_radius_override);
        let sq = CornerSpec::new(top_r, CornerKind::Squircle);
        let flat = CornerSpec::new(0.0, CornerKind::Round);

        let mut base = TypedStyle::new()
            .position(PositionMode::Fixed)
            .inset_bottom_px(0.0)
            .z_index(self.z_index)
            .min_height_px(self.min_height + sb)
            .corners(sq, sq, flat, flat)
            .border_top_width(1.0)
            .border_top_color(theme.border.default);

        base = match (self.ambient_shadow, self.contact_shadow) {
            (Some(amb), Some(rim)) => base.box_shadows([amb, rim]),
            (Some(s), None) | (None, Some(s)) => base.box_shadows([s]),
            (None, None) => base,
        };

        if wide {
            let dock_w = self.resolved_wide_width(viewport_w);
            base.width_px(dock_w)
                .inset_left_px(((viewport_w - dock_w) * 0.5).max(self.horizontal_margin))
                .inset_right(Dimension::Auto)
                .border_left_width(1.0)
                .border_left_color(theme.border.subtle)
                .border_right_width(1.0)
                .border_right_color(theme.border.subtle)
        } else {
            base.inset_left_px(0.0).inset_right_px(0.0).width_pct(100.0)
        }
    }
}

/// Minimum inward drag distance (logical px) on iOS native Layer 2 before handing off to UIKit
/// `_UISheetAnimationController` presentation.
const NATIVE_DRAG_UP_HANDOFF_PX: f32 = 18.0;
/// Inward flick velocity (logical px/s) on iOS native Layer 2 that triggers immediate handoff.
const NATIVE_DRAG_UP_VELOCITY_PX_S: f32 = 280.0;
/// Damping ratio for pre-trigger tactile lift so max lift reaches `NATIVE_DRAG_UP_MAX_LIFT_PX`
/// smoothly right at `NATIVE_DRAG_UP_HANDOFF_PX`.
const NATIVE_DRAG_UP_LIFT_SCALE: f32 = 0.5;
/// Maximum damped tactile pre-trigger pull (logical px) on iOS native Layer 2 before handoff.
const NATIVE_DRAG_UP_MAX_LIFT_PX: f32 = NATIVE_DRAG_UP_HANDOFF_PX * NATIVE_DRAG_UP_LIFT_SCALE;
/// Short expiry window (ms) to swallow the synthetic click emitted right after a completed drag
/// without ever swallowing subsequent AT / VoiceOver activations.
const PRESS_SUPPRESS_WINDOW_MS: f64 = 80.0;

/// Builds the bidirectional primary-pointer drag-up gesture modifier for [`crate::SheetDock`].
pub fn build_dock_drag_pan(
    dock: super::dock::SheetDockHandle,
    draggable_copy: nativeview_reactive::CopyProp<bool>,
    on_press: Option<nativeview_reactive::Callback<()>>,
    pan_engaged: nativeview_reactive::StoredValue<bool>,
    native_triggered: nativeview_reactive::StoredValue<bool>,
    suppress_press_until_ms: nativeview_reactive::StoredValue<f64>,
    native_pull_px: nativeview_reactive::LocalSignal<f32>,
) -> impl nativeview_view::Modifier {
    use nativeview_interop::traits::{ReducedMotion, use_trait};
    use nativeview_primitives::sheet::DEFAULT_AXIS_LOCK_SLOP_PX;
    use nativeview_reactive::untrack;

    use super::dock::DockDragEvent;
    use nativeview_primitives::pan::{PanPhase, pan_modifier};

    pan_modifier(move |pan| {
        if !untrack(|| draggable_copy.get()) {
            return;
        }
        let edge = dock.edge_untracked();
        let dir = dock.direction_untracked();
        let inward = -edge.project_dismiss(dir, pan.total_dx, pan.total_dy);
        let cross = if edge.is_vertical() {
            pan.total_dx.abs()
        } else {
            pan.total_dy.abs()
        };
        let native = untrack(|| dock.uses_native_transition(dock.transition_mode()));

        match pan.phase {
            PanPhase::Start => {
                pan_engaged.set(false);
                native_triggered.set(false);
                suppress_press_until_ms.set(f64::NEG_INFINITY);
                native_pull_px.set(0.0);
            }
            PanPhase::Move => {
                if native {
                    if !native_triggered.get() && inward > 0.0 && inward >= cross * 0.85 {
                        if !untrack(|| use_trait::<ReducedMotion>()) {
                            native_pull_px.set(
                                (inward * NATIVE_DRAG_UP_LIFT_SCALE)
                                    .min(NATIVE_DRAG_UP_MAX_LIFT_PX),
                            );
                        } else if untrack(|| native_pull_px.get()) != 0.0 {
                            native_pull_px.set(0.0);
                        }
                        let v_inward = -edge.project_dismiss(dir, pan.vx, pan.vy);
                        if inward >= NATIVE_DRAG_UP_HANDOFF_PX
                            || v_inward >= NATIVE_DRAG_UP_VELOCITY_PX_S
                        {
                            native_triggered.set(true);
                            suppress_press_until_ms
                                .set(crate::parts::now_ms() + PRESS_SUPPRESS_WINDOW_MS);
                            native_pull_px.set(0.0);
                            if let Some(cb) = on_press {
                                let _ = cb.try_call(());
                            }
                        }
                    } else if untrack(|| native_pull_px.get()) != 0.0 {
                        native_pull_px.set(0.0);
                    }
                    return;
                }
                if !pan_engaged.get() {
                    if inward >= DEFAULT_AXIS_LOCK_SLOP_PX && inward >= cross * 0.85 {
                        let started = dock.dispatch_drag(DockDragEvent {
                            phase: PanPhase::Start,
                            total_dx: 0.0,
                            total_dy: 0.0,
                            vx: 0.0,
                            vy: 0.0,
                        });
                        if started {
                            pan_engaged.set(true);
                            dock.set_dragging_up(true);
                            let _ = dock.dispatch_drag(DockDragEvent {
                                phase: PanPhase::Move,
                                total_dx: pan.total_dx,
                                total_dy: pan.total_dy,
                                vx: pan.vx,
                                vy: pan.vy,
                            });
                        }
                    }
                    return;
                }
                if pan.dx.abs() > 1e-3 || pan.dy.abs() > 1e-3 {
                    let _ = dock.dispatch_drag(DockDragEvent {
                        phase: PanPhase::Move,
                        total_dx: pan.total_dx,
                        total_dy: pan.total_dy,
                        vx: pan.vx,
                        vy: pan.vy,
                    });
                }
            }
            PanPhase::End | PanPhase::Cancel => {
                native_pull_px.set(0.0);
                let is_end = pan.phase == PanPhase::End;
                if pan_engaged.get() {
                    pan_engaged.set(false);
                    dock.set_dragging_up(false);
                    if is_end {
                        suppress_press_until_ms
                            .set(crate::parts::now_ms() + PRESS_SUPPRESS_WINDOW_MS);
                    } else {
                        suppress_press_until_ms.set(f64::NEG_INFINITY);
                    }
                    let _ = dock.dispatch_drag(DockDragEvent {
                        phase: pan.phase,
                        total_dx: pan.total_dx,
                        total_dy: pan.total_dy,
                        vx: if is_end { pan.vx } else { 0.0 },
                        vy: if is_end { pan.vy } else { 0.0 },
                    });
                } else if native_triggered.get() {
                    if is_end {
                        suppress_press_until_ms
                            .set(crate::parts::now_ms() + PRESS_SUPPRESS_WINDOW_MS);
                    } else {
                        suppress_press_until_ms.set(f64::NEG_INFINITY);
                    }
                } else if pan.max_abs_dx.max(pan.max_abs_dy) >= DEFAULT_AXIS_LOCK_SLOP_PX {
                    if is_end {
                        suppress_press_until_ms
                            .set(crate::parts::now_ms() + PRESS_SUPPRESS_WINDOW_MS);
                        if inward >= NATIVE_DRAG_UP_HANDOFF_PX * 2.0
                            && inward >= cross * 0.85
                            && let Some(cb) = on_press
                        {
                            let _ = cb.try_call(());
                        }
                    } else {
                        suppress_press_until_ms.set(f64::NEG_INFINITY);
                    }
                }
                native_triggered.set(false);
            }
        }
    })
}
