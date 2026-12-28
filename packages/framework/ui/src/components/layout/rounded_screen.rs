//! Hardware-corner-aware screen container ([`RoundedScreen`]) that clips to active
//! [`DisplayCornerRadii`] and propagates optional device-corner overrides to descendants.

use nativeview_abi::EdgeInsets;
use nativeview_reactive::untrack;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::{CornerShapeKind, Overflow};
use nativeview_view::{
    AnyView, DisplayCornerRadii, ModifierList, Node, OptProp, OptTextProp, Prop, SafeAreaEdges,
    SafeAreaInsets, TraitValueScope, View, component, use_display_corner_radii,
    use_safe_area_insets,
};

/// Screen-level container that adapts to hardware [`DisplayCornerRadii`], optionally clips its
/// surface to the active display curvature (`Squircle` when continuous, `Round` when circular),
/// and propagates any explicit `corners` override via [`TraitValueScope`] so descendant
/// [`crate::Drawer`], floating [`crate::Sheet`], [`crate::SheetPresenter`], and
/// [`use_display_corner_radii`] subscribers read the screen's corners automatically.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn RoundedScreen(
    /// Optional explicit display corner radii override (for example
    /// `DisplayCornerRadii::iphone_16_pro()` in device simulators or previews). When `None`,
    /// inherits the live [`use_display_corner_radii`] value reported by the host.
    #[prop(default)]
    corners: OptProp<DisplayCornerRadii>,
    /// Clips the screen container to the active display corner radii (`Overflow::Hidden`) whenever
    /// any corner radius is positive. No clip is applied when all radii are `0.0`.
    #[prop(default = true)]
    clip: Prop<bool>,
    /// Optional uniform inner padding (logical px) applied around content so nested
    /// `rounded_concentric()` cards automatically inherit `display_corner - inset_px`.
    #[prop(default)]
    inset_px: OptProp<f32>,
    /// Optional safe-area padding edges applied when [`RoundedScreen`] is used standalone.
    #[prop(default = SafeAreaEdges::NONE)]
    safe_area: Prop<SafeAreaEdges>,
    /// Additional Tailwind/utility classes merged onto the container.
    #[prop(default)]
    class: Prop<StyleSpec>,
    /// Optional typed inline style merged onto the container.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Extra typed modifiers attached to the container node.
    #[prop(default)]
    with: ModifierList,
    /// Optional `test_id` for automated queries and UI tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Screen content rendered inside the rounded screen container.
    children: AnyView,
) -> impl View {
    let corners_copy = corners.into_copy();
    let clip_copy = clip.into_copy();
    let inset_copy = inset_px.into_copy();
    let safe_area_copy = safe_area.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let safe_scoped = AnyView::new(TraitValueScope::<SafeAreaInsets, _>::new(
        move || use_safe_area_insets().consuming(safe_area_copy.get()),
        children,
    ));

    let scoped_children = if corners_copy.is_reactive() || untrack(|| corners_copy.get().is_some())
    {
        AnyView::new(TraitValueScope::<DisplayCornerRadii, _>::new(
            move || {
                corners_copy
                    .get()
                    .unwrap_or_else(use_display_corner_radii)
                    .sanitized()
            },
            safe_scoped,
        ))
    } else {
        safe_scoped
    };

    Node::new()
        .test_id(test_id)
        .data_slot("rounded-screen")
        .with(with)
        .class(class_copy)
        .style(move || {
            let explicit_corners = corners_copy.get().map(DisplayCornerRadii::sanitized);
            let active_corners =
                explicit_corners.unwrap_or_else(|| use_display_corner_radii().sanitized());
            let mut s = TypedStyle::new()
                .flex_col()
                .width_pct(100.0)
                .height_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(0.0);

            if let Some(p) = inset_copy.get()
                && p.is_finite()
                && p > 0.0
            {
                s = s.padding_insets(EdgeInsets::all(p));
            }

            if clip_copy.get() && !active_corners.is_zero() {
                let kind = if active_corners.is_continuous() {
                    CornerKind::Squircle
                } else {
                    CornerKind::Round
                };
                let [tl, tr, br, bl] = active_corners.as_array();
                s = s
                    .corners(
                        CornerSpec::new(tl, kind),
                        CornerSpec::new(tr, kind),
                        CornerSpec::new(br, kind),
                        CornerSpec::new(bl, kind),
                    )
                    .overflow(Overflow::Hidden);
            } else if explicit_corners.is_some_and(|c| c.is_zero()) {
                // Explicit square screen boundary stops outer display radii from leaking into
                // concentric descendants while keeping the container unclipped.
                s = s.radius(0.0).corner_shape_kind(CornerShapeKind::Square);
            }

            let safe = use_safe_area_insets().masked(safe_area_copy.get());
            s.merge_opt(nv_style_copy.get().as_ref())
                .add_padding_insets(safe.to_edge_insets())
        })
        .child(scoped_children)
}
