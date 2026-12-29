//! Semantic theme styling, WAI-ARIA, and marker/thumb layer builders for [`super::ScrollMinimap`].

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, SemanticColor};
use nativeview_reactive::{Callback, CopyProp, Memo, StoredValue, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, Overflow, PointerEvents, Position, TouchAction,
};
use nativeview_view::{
    AnyView, AriaProps, ForKeyed, FrameLoop, IntoAnyView, Node, use_frame_loop, use_style_env,
    use_token,
};

use crate::anchor::UserScrollState;
use crate::layout::{Axis, InlineDirection};
use crate::minimap::{
    MinimapAriaState, MinimapConfig, MinimapMarker, MinimapMarkerKind, MinimapPlacement,
    MinimapPreview, MinimapThumbGeometry, ResolvedMinimapMarker, nearest_marker_at_or_before,
};
use crate::view::controller::VirtualListController;

/// Hover, focus, and scrub preview handler for [`super::ScrollMinimap`].
///
/// Backed by `Rc<dyn Fn(Option<MinimapPreview>)>` rather than a scope-bound [`Callback`] so
/// unmount cleanup (`on_cleanup`) still delivers `None` reliably even when the closure is passed
/// inline inside a conditional branch such as `Show::new(...)`.
#[derive(Clone)]
pub struct MinimapPreviewCallback(Rc<dyn Fn(Option<MinimapPreview>)>);

impl MinimapPreviewCallback {
    /// Adapts an existing [`Callback`] into a [`MinimapPreviewCallback`].
    pub fn from_callback(cb: Callback<Option<MinimapPreview>>) -> Self {
        Self(Rc::new(move |preview| {
            let _ = cb.try_call(preview);
        }))
    }

    /// Invokes the underlying preview handler.
    #[inline]
    pub fn call(&self, preview: Option<MinimapPreview>) {
        (self.0)(preview);
    }
}

impl<F: Fn(Option<MinimapPreview>) + 'static> From<F> for MinimapPreviewCallback {
    #[inline]
    fn from(f: F) -> Self {
        Self(Rc::new(f))
    }
}

#[derive(Clone)]
pub(super) struct PreviewChannel {
    cb: Option<MinimapPreviewCallback>,
    active: Rc<Cell<bool>>,
}

impl PreviewChannel {
    pub fn new(cb: Option<MinimapPreviewCallback>) -> Self {
        Self {
            cb,
            active: Rc::new(Cell::new(false)),
        }
    }

    #[inline]
    pub fn is_enabled(&self) -> bool {
        self.cb.is_some()
    }

    #[inline]
    pub fn emit(&self, preview: MinimapPreview) {
        if let Some(ref cb) = self.cb {
            self.active.set(true);
            cb.call(Some(preview));
        }
    }

    #[inline]
    pub fn clear(&self) {
        if self.active.replace(false)
            && let Some(ref cb) = self.cb
        {
            cb.call(None);
        }
    }
}

/// Duration of optional smooth track click-to-jump animations when reduced motion is off.
const SMOOTH_JUMP_DURATION_SECS: f32 = 0.16;
/// Default translucent thumb alpha (`96 / 255` over [`SemanticColor::MutedForeground`]).
const DEFAULT_THUMB_ALPHA: f32 = 96.0 / 255.0;

#[derive(Clone, Copy, Debug)]
pub(super) struct SmoothJumpAnim {
    pub start_offset: f64,
    pub target_offset: f64,
    pub elapsed_secs: f32,
}

/// Registers the frame loop driving optional smooth track click-to-jump animations.
pub(super) fn create_smooth_jump_loop(
    controller: VirtualListController,
    jump_anim: StoredValue<Option<SmoothJumpAnim>>,
    reduced_motion_override: Option<bool>,
) -> FrameLoop {
    use_frame_loop(move |dt| {
        if controller.user_scroll_state() != UserScrollState::Idle {
            let _ = jump_anim.try_write(|a| *a = None);
            return false;
        }
        let reduced =
            reduced_motion_override.unwrap_or_else(|| untrack(|| use_style_env().reduced_motion));
        let Ok(step) = jump_anim.try_write(|slot| {
            let mut anim = (*slot)?;
            if reduced {
                *slot = None;
                return Some((anim.target_offset, false));
            }
            let safe_dt = if dt.is_finite() && dt >= 0.0 { dt } else { 0.0 };
            anim.elapsed_secs += safe_dt;
            let t = (anim.elapsed_secs / SMOOTH_JUMP_DURATION_SECS).clamp(0.0, 1.0);
            if t >= 1.0 {
                *slot = None;
                Some((anim.target_offset, false))
            } else {
                let eased = 1.0 - (1.0 - t).powi(3);
                let next =
                    anim.start_offset + (anim.target_offset - anim.start_offset) * f64::from(eased);
                *slot = Some(anim);
                Some((next, true))
            }
        }) else {
            return false;
        };
        match step {
            Some((offset, more)) => {
                controller.scroll_to_offset(offset);
                more
            }
            None => false,
        }
    })
}

/// Resolves a semantic theme color for a [`MinimapMarkerKind`] (adapts automatically to light,
/// dark, and high-contrast themes with zero hardcoded `ColorRgba` literals).
pub(super) fn default_marker_color(kind: MinimapMarkerKind) -> ColorRgba {
    match kind {
        MinimapMarkerKind::ActiveFindMatch => use_token(SemanticColor::Warning),
        MinimapMarkerKind::FindMatch => use_token(SemanticColor::WarningBorder),
        MinimapMarkerKind::Highlight => use_token(SemanticColor::Primary),
        MinimapMarkerKind::Section => use_token(SemanticColor::MutedForeground),
        MinimapMarkerKind::Landmark | MinimapMarkerKind::Custom(_) => {
            use_token(SemanticColor::Border)
        }
    }
}

/// Builds the base rail track style honoring axis, placement (`InlineEnd` / `InlineStart` /
/// `Standalone`), RTL inversion (including horizontal RTL explicit overrides), pointer capture,
/// and touch-action suppression.
pub(super) fn rail_base_style(config: &MinimapConfig, length_ov: Option<f32>) -> TypedStyle {
    let thick = if config.rail_thickness_px.is_finite() && config.rail_thickness_px > 0.0 {
        config.rail_thickness_px
    } else {
        16.0
    };
    let mut style = TypedStyle::new()
        .overflow(Overflow::Hidden)
        .capture_on_primary_down()
        .touch_action(TouchAction::NONE);

    match config.placement {
        MinimapPlacement::Standalone => {
            style = style.position(Position::Relative);
            style = match config.axis {
                Axis::Vertical => {
                    let s = style.width_px(thick);
                    match length_ov {
                        Some(h) => s.height_px(h),
                        None => s.height_pct(100.0),
                    }
                }
                Axis::Horizontal => {
                    let s = style.height_px(thick);
                    match length_ov {
                        Some(w) => s.width_px(w),
                        None => s.width_pct(100.0),
                    }
                }
            };
        }
        MinimapPlacement::InlineEnd | MinimapPlacement::InlineStart => {
            style = style.position(Position::Absolute);
            let is_end = config.placement == MinimapPlacement::InlineEnd;
            match config.axis {
                Axis::Vertical => {
                    style = style.inset_top_px(0.0).width_px(thick);
                    style = match length_ov {
                        Some(h) => style.height_px(h),
                        None => style.inset_bottom_px(0.0),
                    };
                    let place_right = match config.direction {
                        InlineDirection::Ltr => is_end,
                        InlineDirection::Rtl => !is_end,
                    };
                    style = if place_right {
                        style.inset_right_px(0.0)
                    } else {
                        style.inset_left_px(0.0)
                    };
                }
                Axis::Horizontal => {
                    style = style.height_px(thick);
                    style = match (length_ov, config.direction) {
                        (Some(w), InlineDirection::Ltr) => style.inset_left_px(0.0).width_px(w),
                        (Some(w), InlineDirection::Rtl) => style.inset_right_px(0.0).width_px(w),
                        (None, _) => style.inset_left_px(0.0).inset_right_px(0.0),
                    };
                    style = if is_end {
                        style.inset_bottom_px(0.0)
                    } else {
                        style.inset_top_px(0.0)
                    };
                }
            }
        }
    }
    style
}

/// Builds an absolute inset style placing a thumb or marker band along `axis` and `direction`.
pub(super) fn placed_span_style(
    axis: Axis,
    direction: InlineDirection,
    offset_px: f32,
    size_px: f32,
) -> TypedStyle {
    let base = TypedStyle::new()
        .position(Position::Absolute)
        .pointer_events(PointerEvents::None);
    match axis {
        Axis::Vertical => base
            .inset_left_px(0.0)
            .inset_right_px(0.0)
            .inset_top_px(offset_px)
            .height_px(size_px),
        Axis::Horizontal => {
            let s = base
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .width_px(size_px);
            match direction {
                InlineDirection::Ltr => s.inset_left_px(offset_px),
                InlineDirection::Rtl => s.inset_right_px(offset_px),
            }
        }
    }
}

/// Builds the keyed markers layer using `O(log K)` binary search per bucket, consistent
/// `ActiveFindMatch` z-order in both default and custom branches, and reactive updates for custom
/// `render_marker` callbacks when `kind`/`density`/`label` changes within a bucket.
pub(super) fn build_markers_layer(
    axis: Axis,
    direction: InlineDirection,
    resolved_markers: Memo<Vec<ResolvedMinimapMarker>>,
    render_marker: Option<Callback<ResolvedMinimapMarker, AnyView>>,
    base_id: Option<Arc<str>>,
) -> AnyView {
    let marker_keys = Memo::new(move || {
        resolved_markers
            .try_with(|list| list.iter().map(|m| m.bucket_key).collect::<Vec<u64>>())
            .unwrap_or_default()
    });

    ForKeyed::new(
        move || marker_keys.try_read().unwrap_or_default(),
        move |bucket_key: u64| {
            let marker_memo = Memo::new(move || {
                resolved_markers
                    .try_with(|list| {
                        list.binary_search_by_key(&bucket_key, |m| m.bucket_key)
                            .ok()
                            .and_then(|i| list.get(i).cloned())
                    })
                    .ok()
                    .flatten()
            });
            let mut mnode = Node::new();
            if let Some(ref base) = base_id {
                mnode = mnode.test_id(format!("{base}-marker-{bucket_key}"));
            }
            if let Some(custom_render) = render_marker {
                let content_key = Memo::new(move || {
                    marker_memo
                        .try_with(|opt| {
                            opt.as_ref()
                                .map(|m| vec![(m.kind, m.density, m.label.clone())])
                                .unwrap_or_default()
                        })
                        .unwrap_or_default()
                });
                let custom_child = ForKeyed::new(
                    move || content_key.try_read().unwrap_or_default(),
                    move |_| {
                        let current = untrack(|| marker_memo.try_read().ok().flatten());
                        current
                            .and_then(|m| custom_render.try_render(m))
                            .unwrap_or_else(|| Node::new().into_any_view())
                    },
                );
                return mnode
                    .style(move || {
                        let Some(m) = marker_memo.try_read().ok().flatten() else {
                            return TypedStyle::new()
                                .position(Position::Absolute)
                                .pointer_events(PointerEvents::None);
                        };
                        let z = if m.kind == MinimapMarkerKind::ActiveFindMatch {
                            3
                        } else {
                            1
                        };
                        placed_span_style(axis, direction, m.offset_px, m.size_px).z_index(z)
                    })
                    .child(custom_child)
                    .into_any_view();
            }
            mnode
                .style(move || {
                    let Some(m) = marker_memo.try_read().ok().flatten() else {
                        return TypedStyle::new()
                            .position(Position::Absolute)
                            .pointer_events(PointerEvents::None);
                    };
                    let z = if m.kind == MinimapMarkerKind::ActiveFindMatch {
                        3
                    } else {
                        1
                    };
                    placed_span_style(axis, direction, m.offset_px, m.size_px)
                        .bg(default_marker_color(m.kind))
                        .z_index(z)
                })
                .into_any_view()
        },
    )
    .into_any_view()
}

/// Builds the proportional viewport thumb node using semantic theme alpha (`bg_semantic_alpha`)
/// when unstyled and fallible reactive reads throughout.
pub(super) fn build_thumb_view(
    axis: Axis,
    direction: InlineDirection,
    thumb_geom: Memo<MinimapThumbGeometry>,
    thumb_style: CopyProp<Option<TypedStyle>>,
    render_thumb: Option<Callback<MinimapThumbGeometry, AnyView>>,
    base_id: Option<&str>,
) -> AnyView {
    let mut thumb_node = Node::new();
    if let Some(base) = base_id {
        thumb_node = thumb_node.test_id(format!("{base}-thumb"));
    }
    if let Some(custom_thumb) = render_thumb {
        let init = untrack(|| thumb_geom.try_read().unwrap_or(MinimapThumbGeometry::EMPTY));
        let rendered = custom_thumb
            .try_render(init)
            .unwrap_or_else(|| Node::new().into_any_view());
        thumb_node
            .style(move || {
                let g = thumb_geom.try_read().unwrap_or(MinimapThumbGeometry::EMPTY);
                let base = placed_span_style(axis, direction, g.offset_px, g.size_px).z_index(2);
                thumb_style
                    .try_with(|extra| base.merge_opt(extra.as_ref()))
                    .unwrap_or_else(|_| {
                        placed_span_style(axis, direction, g.offset_px, g.size_px).z_index(2)
                    })
            })
            .child(rendered)
            .into_any_view()
    } else {
        thumb_node
            .style(move || {
                let g = thumb_geom.try_read().unwrap_or(MinimapThumbGeometry::EMPTY);
                let base = placed_span_style(axis, direction, g.offset_px, g.size_px)
                    .bg_semantic_alpha(SemanticColor::MutedForeground, DEFAULT_THUMB_ALPHA)
                    .border_radius(4.0)
                    .z_index(2);
                thumb_style
                    .try_with(|extra| base.merge_opt(extra.as_ref()))
                    .unwrap_or_else(|_| {
                        placed_span_style(axis, direction, g.offset_px, g.size_px)
                            .bg_semantic_alpha(SemanticColor::MutedForeground, DEFAULT_THUMB_ALPHA)
                            .border_radius(4.0)
                            .z_index(2)
                    })
            })
            .into_any_view()
    }
}

/// Builds WAI-ARIA range widget attributes (`role`, `orientation`, `label`, `valuemin`/`max`/`now`,
/// `valuetext`, and optional `controls`) for [`super::ScrollMinimap`].
pub(super) fn build_minimap_aria(
    controller: VirtualListController,
    axis: Axis,
    aria_label: String,
    controls_id: Option<String>,
    thumb_geom: Memo<MinimapThumbGeometry>,
    combined_markers: Memo<Vec<MinimapMarker>>,
    format_value_text: Option<Callback<MinimapAriaState, String>>,
) -> AriaProps {
    let orientation = match axis {
        Axis::Vertical => AriaOrientation::Vertical,
        Axis::Horizontal => AriaOrientation::Horizontal,
    };
    let mut aria = AriaProps::new()
        .role(AriaRole::Slider)
        .orientation(orientation)
        .label(aria_label)
        .value_min(0.0f32)
        .value_max(100.0f32)
        .value_now(move || {
            let progress = thumb_geom.try_read().map_or(0.0, |g| g.progress);
            Some((progress * 100.0).clamp(0.0, 100.0))
        })
        .value_text(move || {
            let g = thumb_geom.try_read().unwrap_or(MinimapThumbGeometry::EMPTY);
            let pct = (g.progress * 100.0).clamp(0.0, 100.0);
            let scroll = controller.scroll_offset().try_read().unwrap_or(0.0);
            let total = controller.total_extent().try_read().unwrap_or(0.0);
            let vp = f64::from(controller.viewport_main().try_read().unwrap_or(0.0));
            let max_scroll = (total - vp).max(0.0);
            let item_count = controller.item_count().try_read().unwrap_or(0);
            let nearest_label = combined_markers
                .try_with(|raw| {
                    nearest_marker_at_or_before(raw, g.progress, item_count, |idx| {
                        controller.item_offset_fraction(idx)
                    })
                    .and_then(|m| m.label)
                })
                .ok()
                .flatten();
            if let Some(fmt) = format_value_text
                && let Some(text) = fmt.try_call(MinimapAriaState {
                    progress_pct: pct,
                    scroll_offset: scroll,
                    max_scroll,
                    item_count,
                    nearest_label: nearest_label.clone(),
                })
            {
                return Some(text);
            }
            Some(match nearest_label {
                Some(lbl) => format!("{pct:.0}%, {lbl}"),
                None => format!("{pct:.0}%"),
            })
        });
    if let Some(ctrl_id) = controls_id {
        aria = aria.controls(ctrl_id);
    }
    aria
}
