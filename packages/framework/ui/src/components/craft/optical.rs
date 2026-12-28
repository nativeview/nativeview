//! Corner-aware [`BadgePlacement`] (consolidated over [`crate::components::BadgeAnchorPlacement`]),
//! optical icon wrapper [`OpticalIconFrame`], and [`LogoOpticalRow`] equalizing visual optical
//! height across inconsistently proportioned logos.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_interop::traits::{Locale, use_trait};
use nativeview_primitives::craft::{
    BadgeCorner, BadgePlacementConfig, IconShapeKind, LogoDimensions, LogoOpticalConfig,
    compute_badge_anchor, compute_logo_optical_size, icon_optical_offset,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{FlexWrap, resolve_node_rtl};
use nativeview_view::{
    AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, View, component, table_effect,
};

use crate::components::BadgeAnchorPlacement;
use crate::theme::use_theme;

const ANCHOR_FOR_CORNER: [BadgeAnchorPlacement; 4] = [
    BadgeAnchorPlacement::TopStart,
    BadgeAnchorPlacement::TopEnd,
    BadgeAnchorPlacement::BottomEnd,
    BadgeAnchorPlacement::BottomStart,
];

/// Anchors a `badge` view onto a configurable corner (`TopRight`, `BottomRight`, `TopLeft`,
/// `BottomLeft`) of `children`, sharing [`BadgeAnchorPlacement::badge_inset_style_sized`] for
/// centered corner insets while observing live target & badge dimensions via `.on_resize` and
/// effective RTL direction via reactive `table_effect` + `.on_layout` (`resolve_node_rtl`,
/// preserving `None` for ambient `Locale` fallback).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn BadgePlacement(
    /// Badge content overlaid at the configured corner.
    badge: AnyView,
    /// Anchor corner (`TopRight` for cart/notifications, `BottomRight` for avatars).
    #[prop(default = BadgeCorner::TopRight)]
    corner: Prop<BadgeCorner>,
    /// Optional explicit target width override (defaults to live `Resize` width, fallback `32.0`).
    #[prop(default)]
    target_width: OptProp<f32>,
    /// Optional explicit target height override (defaults to live `Resize` height, fallback `32.0`).
    #[prop(default)]
    target_height: OptProp<f32>,
    /// Fallback badge dimension in logical pixels before live `Resize` measurement (default `12.0`).
    #[prop(default = 12.0)]
    badge_size_px: Prop<f32>,
    /// When `true`, places the badge on the circular 45° perimeter instead of the square corner.
    #[prop(default = false)]
    circular_target: Prop<bool>,
    /// Mirror horizontal corners automatically in RTL (default `true`).
    #[prop(default = true)]
    logical_rtl: Prop<bool>,
    /// Optional explicit RTL override (`None` observes `resolve_node_rtl` then ambient `Locale`).
    #[prop(default)]
    rtl: OptProp<bool>,
    /// Additional radial inset in logical pixels.
    #[prop(default = 0.0)]
    inset_px: Prop<f32>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    /// Target element (icon, avatar, button) receiving the badge.
    children: AnyView,
) -> impl View {
    let corner = corner.into_copy();
    let target_width = target_width.into_copy();
    let target_height = target_height.into_copy();
    let badge_size_px = badge_size_px.into_copy();
    let circular_target = circular_target.into_copy();
    let logical_rtl = logical_rtl.into_copy();
    let rtl = rtl.into_copy();
    let inset_px = inset_px.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();

    let target_dims: LocalSignal<Option<(f32, f32)>> = LocalSignal::new(None);
    let badge_dims: LocalSignal<Option<(f32, f32)>> = LocalSignal::new(None);
    let layout_rtl: LocalSignal<Option<bool>> = LocalSignal::new(None);

    // Observe `resolve_node_rtl` at mount, whenever ambient `Locale` changes, AND on same-size
    // layout/resize passes (using `.on_layout` / `.on_resize` so Web registers observers).
    let dir_reactive = table_effect(
        move || use_trait::<Locale>(),
        move |tx, node, _: &Locale| {
            let next = resolve_node_rtl(tx.store(), node);
            if layout_rtl.peek() != next {
                layout_rtl.set(next);
            }
        },
    );

    let badge_layer = Node::new()
        .data_slot("badge-placement-overlay")
        .on_resize(move |ev_cx| {
            let (w, h) = (ev_cx.event().width(), ev_cx.event().height());
            if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
                let next = Some((w, h));
                if badge_dims.peek() != next {
                    badge_dims.set(next);
                }
            }
        })
        .style(move || {
            let (measured_tw, measured_th) = target_dims.get().unwrap_or((32.0, 32.0));
            let tw = target_width.get().unwrap_or(measured_tw);
            let th = target_height.get().unwrap_or(measured_th);
            let effective_rtl = rtl
                .get()
                .or_else(|| layout_rtl.get())
                .unwrap_or_else(|| use_trait::<Locale>().is_rtl());
            let apply_rtl = logical_rtl.get() && effective_rtl;

            let cfg = BadgePlacementConfig {
                corner: corner.get(),
                circular_target: circular_target.get(),
                logical_rtl: false,
                inset_px: inset_px.get(),
            };
            let ltr_anchor = compute_badge_anchor(tw, th, cfg, false);
            let placement = ANCHOR_FOR_CORNER[corner.get() as usize];
            let inline_dx = if placement.is_end() {
                -ltr_anchor.right.unwrap_or(0.0)
            } else {
                ltr_anchor.left.unwrap_or(0.0)
            };
            let block_dy = if placement.is_top() {
                ltr_anchor.top.unwrap_or(0.0)
            } else {
                -ltr_anchor.bottom.unwrap_or(0.0)
            };
            let fallback = badge_size_px.get().max(1.0);
            let (bw, bh) = badge_dims.get().unwrap_or((fallback, fallback));
            placement
                .badge_inset_style_sized((inline_dx, block_dy), bw, bh, apply_rtl)
                .z_index(1)
        })
        .child(badge);

    Node::new()
        .test_id(test_id)
        .data_slot("badge-placement")
        .with(dir_reactive)
        .on_layout(move |ev_cx| {
            let next_rtl = resolve_node_rtl(ev_cx.store(), ev_cx.current_target());
            if layout_rtl.peek() != next_rtl {
                layout_rtl.set(next_rtl);
            }
        })
        .on_resize(move |ev_cx| {
            let (w, h) = (ev_cx.event().width(), ev_cx.event().height());
            if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
                let next = Some((w, h));
                if target_dims.peek() != next {
                    target_dims.set(next);
                }
            }
            let next_rtl = resolve_node_rtl(ev_cx.store(), ev_cx.current_target());
            if layout_rtl.peek() != next_rtl {
                layout_rtl.set(next_rtl);
            }
        })
        .with(with)
        .class(class)
        .style(move || {
            TypedStyle::row()
                .position_relative()
                .align(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(children)
        .child(badge_layer)
}

/// Applies optical centroid alignment (`icon_optical_offset`) to an asymmetric icon glyph (such as
/// a play triangle or directional chevron) so it sits visually centered inside buttons and badges,
/// automatically observing `resolve_node_rtl` and ambient `Locale` unless overridden.
#[component]
pub fn OpticalIconFrame(
    /// Optical centroid category of the glyph.
    #[prop(default)]
    shape: Prop<IconShapeKind>,
    /// Glyph box dimension in logical pixels (default `20.0`).
    #[prop(default = 20.0)]
    size_px: Prop<f32>,
    /// Optional explicit RTL override (`None` observes `resolve_node_rtl` then ambient `Locale`).
    #[prop(default)]
    rtl: OptProp<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let shape = shape.into_copy();
    let size_px = size_px.into_copy();
    let rtl = rtl.into_copy();
    let nv_style = nv_style.into_copy();
    let layout_rtl: LocalSignal<Option<bool>> = LocalSignal::new(None);

    let dir_reactive = table_effect(
        move || use_trait::<Locale>(),
        move |tx, node, _: &Locale| {
            let next = resolve_node_rtl(tx.store(), node);
            if layout_rtl.peek() != next {
                layout_rtl.set(next);
            }
        },
    );

    Node::new()
        .test_id(test_id)
        .data_slot("optical-icon-frame")
        .with(dir_reactive)
        .on_layout(move |ev_cx| {
            let next = resolve_node_rtl(ev_cx.store(), ev_cx.current_target());
            if layout_rtl.peek() != next {
                layout_rtl.set(next);
            }
        })
        .on_resize(move |ev_cx| {
            let next = resolve_node_rtl(ev_cx.store(), ev_cx.current_target());
            if layout_rtl.peek() != next {
                layout_rtl.set(next);
            }
        })
        .with(with)
        .style(move || {
            let sz = size_px.get();
            let effective_rtl = rtl
                .get()
                .or_else(|| layout_rtl.get())
                .unwrap_or_else(|| use_trait::<Locale>().is_rtl());
            let off = icon_optical_offset(shape.get(), sz, effective_rtl);
            TypedStyle::row()
                .align(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .width_px(sz)
                .min_height_px(sz)
                .aspect_ratio(1.0)
                .flex_shrink(0.0)
                .translate(off.x, off.y)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(children)
}

/// One logo entry paired with its intrinsic dimensions for [`LogoOpticalRow`].
pub struct LogoOpticalItem {
    /// Intrinsic logo dimensions & optional visual weight.
    pub dimensions: LogoDimensions,
    /// Rendered logo view (SVG, `Image`, `Text`, or any `View`).
    pub view: AnyView,
}

impl LogoOpticalItem {
    /// Pairs `dimensions` with any [`View`].
    #[inline]
    pub fn new(dimensions: LogoDimensions, view: impl View + 'static) -> Self {
        Self {
            dimensions,
            view: AnyView::new(view),
        }
    }
}

/// Horizontal row equalizing visual optical height across inconsistently proportioned logos
/// (wide wordmarks, square emblems, tall marks) using [`compute_logo_optical_size`].
#[component]
pub fn LogoOpticalRow(
    /// Logos paired with their intrinsic viewBox dimensions.
    items: Vec<LogoOpticalItem>,
    /// Optical height equalization configuration.
    #[prop(default)]
    config: Prop<LogoOpticalConfig>,
    /// Optional explicit horizontal gap in logical pixels (defaults to `theme.spacing.xl`).
    #[prop(default)]
    gap_px: OptProp<f32>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let config = config.into_copy();
    let gap_px = gap_px.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();

    let slots: Vec<AnyView> = items
        .into_iter()
        .map(|item| {
            let dims = item.dimensions;
            AnyView::new(
                Node::new()
                    .data_slot("logo-optical-item")
                    .style(move || {
                        let resolved = compute_logo_optical_size(dims, config.get());
                        TypedStyle::row()
                            .align(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .width_px(resolved.width_px)
                            .min_height_px(resolved.height_px)
                            .aspect_ratio(resolved.width_px / resolved.height_px.max(1.0))
                            .flex_shrink(0.0)
                    })
                    .child(item.view),
            )
        })
        .collect();

    Node::new()
        .test_id(test_id)
        .data_slot("logo-optical-row")
        .with(with)
        .class(class)
        .style(move || {
            let theme = use_theme();
            let gap = gap_px.get().unwrap_or(theme.spacing.xl);
            TypedStyle::row()
                .align(FlexAlign::Center)
                .flex_wrap(FlexWrap::Wrap)
                .gap(gap)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(slots)
}
