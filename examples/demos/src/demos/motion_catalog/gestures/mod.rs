//! The same gestures are mounted by the catalog and the standalone Skia/Web showcase.
//! Direct manipulation stays on MotionValues. Only discrete state changes reconcile.

mod inbox;
mod photo;
mod sheet;
#[cfg(test)]
mod tests;

pub(crate) use inbox::inbox;
pub(crate) use photo::photo;
pub(crate) use sheet::sheet;

use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_motion::value::{
    Extrapolation, MotionValue, ScalarMapping, use_derived_scalar, with_spring,
};
use nativeview_motion::{MotionPreference, SpringSpec};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{Interaction, UserSelect};
use nativeview_ui::{Image, ImageSrc, use_theme};
use nativeview_view::{Node, View, table_fn, use_style_env, view};

const HEIGHT: f32 = 204.0;
const TARGET: f32 = 44.0;
const WHITE: ColorRgba = ColorRgba::rgb(255, 255, 255);
const BLACK: ColorRgba = ColorRgba::rgb(0, 0, 0);

fn frame() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::col()
        .position_relative()
        .width_pct(100.0)
        .height_px(HEIGHT)
        .flex_shrink(0.0)
        .radius(20.0)
        .overflow_clip()
        .user_select(UserSelect::None)
        .bg(theme.surface.sunken)
}

fn fill() -> TypedStyle {
    TypedStyle::col()
        .position_absolute()
        .inset_left_px(0.0)
        .inset_top_px(0.0)
        .width_pct(100.0)
        .height_pct(100.0)
}

fn interactive(style: TypedStyle) -> TypedStyle {
    let focus = use_theme().text.primary;
    style
        .cursor(CursorKind::Pointer)
        .on_focus_visible_with(move |p| p.outline(2.0, focus).outline_offset(-3.0))
}

fn keyboard(node: Node, action: impl Fn(&str) -> bool + 'static) -> Node {
    let focusable = table_fn(|tx, node| {
        tx.edit::<Interaction>(node)
            .focusable(true)
            .tab_index(Some(0));
    });
    on_keys(node.with(focusable), action)
}

/// Runs `action` with every key pressed on `node`. A key it returns `true` for goes no further.
fn on_keys(node: Node, action: impl Fn(&str) -> bool + 'static) -> Node {
    node.on_key(InteractionEvent::KeyDown, move |cx| {
        let ev = cx.event();
        if ev.repeat() && matches!(ev.key(), "Enter" | " ") {
            cx.prevent_default();
            return;
        }
        if action(ev.key()) {
            cx.stop_propagation();
            cx.prevent_default();
        }
    })
}

fn artwork(bytes: &'static [u8]) -> impl View {
    let src = ImageSrc::EncodedBytes(Arc::from(bytes));
    view! {
        Image(src: src, alt: "", nv_style: fill().pointer_events_none())
    }
}

fn caption() -> TypedStyle {
    TypedStyle::new()
        .font_size(12.0)
        .font_weight(600)
        .color(WHITE)
}

fn pill() -> TypedStyle {
    TypedStyle::row()
        .align(FlexAlign::Center)
        .justify(FlexJustify::Center)
        .height_px(32.0)
        .padding_x(12.0)
        .radius(16.0)
        .bg(ColorRgba::rgba(0, 0, 0, 172))
}

fn reduced(value: MotionValue) -> bool {
    use_style_env().reduced_motion
        || value
            .values()
            .with_arena_ref(|arena| arena.preference() == MotionPreference::Reduce)
}

fn settle(value: MotionValue, target: f32) {
    if reduced(value) {
        value.set(target);
    } else {
        value.animate(with_spring(target, SpringSpec::snappy()));
    }
}

fn mapped(source: MotionValue, domain: [f32; 2], range: [f32; 2]) -> MotionValue {
    use_derived_scalar(
        source,
        ScalarMapping::interpolate(&domain, &range, Extrapolation::Clamp),
    )
}
