//! Accessible [`VisuallyHidden`] primitive (`1x1` clipped, zero layout footprint) that stays
//! fully exposed to Web and native accessibility trees (VoiceOver, TalkBack, AccessKit, AT-SPI,
//! UIA, Flutter Semantics).

use nativeview_reactive::untrack;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::shape::{BoxShape, DimCoord};
use nativeview_tables::tables::{AriaLive, AriaRole, Overflow, PointerEvents, WhiteSpace};
use nativeview_view::{
    AnyView, AriaProps, IntoTextProp, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextView, View, component,
};

/// Canonical visually-hidden [`TypedStyle`]: `position: absolute`, `1×1` clipped via
/// `clip-path: inset(50%)`, `overflow: hidden`, `white-space: nowrap`, zero padding/margin/border,
/// opacity `1.0`, and `visibility: visible` so every Web and native accessibility tree retains
/// the subtree with zero visual or layout footprint.
#[inline]
pub fn visually_hidden_style(focusable: bool) -> TypedStyle {
    let mut style = TypedStyle::new()
        .position_absolute()
        .width_px(1.0)
        .height_px(1.0)
        .padding(0.0)
        .margin(0.0)
        .border_width(0.0)
        .overflow(Overflow::Hidden)
        .white_space(WhiteSpace::NoWrap)
        .clip_path(BoxShape::inset(
            DimCoord::HALF,
            DimCoord::HALF,
            DimCoord::HALF,
            DimCoord::HALF,
            DimCoord::ZERO,
        ));
    if focusable {
        // Focusable skip-links become visible on `:focus` / `:focus-visible` (`sr-only focus:not-sr-only`).
        let mut reveal = nativeview_store::RowPatch::new();
        reveal.set(
            nativeview_tables::tables::Layout::WIDTH,
            nativeview_store::Length::AUTO,
        );
        reveal.set(
            nativeview_tables::tables::Layout::HEIGHT,
            nativeview_store::Length::AUTO,
        );
        reveal.set(
            nativeview_tables::tables::Visual::OVERFLOW_X,
            Overflow::Visible,
        );
        reveal.set(
            nativeview_tables::tables::Visual::OVERFLOW_Y,
            Overflow::Visible,
        );
        reveal.set(
            nativeview_tables::tables::Typography::WHITE_SPACE,
            WhiteSpace::Normal,
        );
        reveal.set_res_id(
            nativeview_tables::tables::Visual::CLIP_PATH,
            nativeview_store::ResourceId::NONE,
        );
        style = style.on_focus(reveal.clone()).on_focus_visible(reveal);
    } else {
        style = style.pointer_events(PointerEvents::None);
    }
    style
}

/// What only screen readers say, such as where a dragged card is: they read it aloud whenever `says` changes. What is
/// [`AriaLive::Assertive`] interrupts them, and is an alert.
///
/// It stands in the first corner of what it is placed against, not where it is in the tree. What nobody sees needs no
/// place of its own, and below the end of the window it would make the page longer.
pub fn live_region<M>(live: AriaLive, says: impl IntoTextProp<M>) -> TextView {
    let role = if live == AriaLive::Assertive { AriaRole::Alert } else { AriaRole::Status };
    Text(says)
        .aria(AriaProps::new().role(role).live(live))
        .style(visually_hidden_style(false).inset_top_px(0.0).inset_left_px(0.0))
}

/// Renders `children` invisibly (`1×1` clipped, zero layout footprint) while keeping them fully
/// readable by screen readers and assistive technology across Web and native hosts.
///
/// Set `focusable: true` for skip-to-content links or focusable visually-hidden controls.
#[component]
pub fn VisuallyHidden(
    #[prop(default = false)] focusable: Prop<bool>,
    #[prop(default)] role: OptProp<AriaRole>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let focusable = focusable.into_copy();
    let nv_style = nv_style.into_copy();

    let mut node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .data_slot("visually-hidden")
        .aria(AriaProps::new().role(role).label(accessibility_label))
        .class(class)
        .style(move || {
            let base = visually_hidden_style(focusable.get());
            base.merge_opt(nv_style.get().as_ref())
        })
        .with(with);

    if focusable.is_reactive() || untrack(|| focusable.get()) {
        node = node.with(nativeview_view::table_effect(
            Prop::Derived(Box::new(move || focusable.get())),
            |tx, id, &foc| {
                tx.edit::<nativeview_tables::tables::Interaction>(id)
                    .focusable(foc);
            },
        ));
    }

    node.child(children)
}
