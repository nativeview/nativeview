//! Themed layout-neutral, RTL-aware [`DropLine`] insertion indicator composing
//! `nativeview_primitives::dnd::DropIndicator`.
//!
//! Renders as an absolutely positioned hairline (`pointer-events: none`, zero layout shift)
//! along the `Before` (top / inline-start) or `After` (bottom / inline-end) edge, inferring
//! container axis and RTL direction from the enclosing `dnd::Container` when omitted.

use nativeview_primitives::dnd::{DndAxis, DropPosition, use_dnd_container_context};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::AlignSelf;
use nativeview_view::{OptProp, OptTextProp, Prop, View, component};

use crate::theme::use_theme;

/// Themed layout-neutral directional insertion indicator (`DropLine`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DropLine(
    /// Target container identifier.
    #[prop(into)]
    container_id: String,
    /// Optional target item identifier (`None` targets empty containers).
    #[prop(optional, strip_option, into)]
    item_id: Option<String>,
    /// Directional drop zone (`Before`, `On`, or `After`).
    #[prop(default = DropPosition::Before)]
    position: DropPosition,
    /// Optional layout axis override (inferred from enclosing container when omitted).
    #[prop(default)]
    axis: OptProp<DndAxis>,
    /// Optional explicit text direction (`Rtl` flips horizontal inline-start/end edges).
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let container_ctx = use_dnd_container_context();
    let axis_copy = axis.into_copy();
    let dir_copy = direction.into_copy();
    let nv_copy = nv_style.into_copy();

    let themed_style = OptProp::Derived(Box::new(move || {
        let theme = use_theme();
        let ax = axis_copy
            .get()
            .or_else(|| container_ctx.map(|c| c.axis.get()))
            .unwrap_or(DndAxis::Vertical);
        let dir = dir_copy
            .get()
            .or_else(|| container_ctx.and_then(|c| c.direction.get()))
            .unwrap_or(LayoutDirection::Ltr);
        let rtl = dir == LayoutDirection::Rtl;

        let st = match position {
            DropPosition::On => TypedStyle::new()
                .direction(dir)
                .position_absolute()
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .radius(theme.radius.md)
                .bg(theme.state.hover)
                .border(1.0, theme.border.focus)
                .pointer_events_none(),
            DropPosition::Before | DropPosition::After => match ax {
                DndAxis::Vertical => {
                    let base = TypedStyle::new()
                        .direction(dir)
                        .position_absolute()
                        .inset_left_px(0.0)
                        .inset_right_px(0.0)
                        .height_px(2.0)
                        .radius(theme.radius.full)
                        .bg(theme.status.accent.solid)
                        .pointer_events_none();
                    if position == DropPosition::Before {
                        base.inset_top_px(-1.0)
                    } else {
                        base.inset_bottom_px(-1.0)
                    }
                }
                DndAxis::Horizontal | DndAxis::Grid => {
                    let base = TypedStyle::new()
                        .direction(dir)
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_bottom_px(0.0)
                        .width_px(2.0)
                        .align_self(AlignSelf::Stretch)
                        .radius(theme.radius.full)
                        .bg(theme.status.accent.solid)
                        .pointer_events_none();
                    let on_left = (position == DropPosition::Before) ^ rtl;
                    if on_left {
                        base.inset_left_px(-1.0)
                    } else {
                        base.inset_right_px(-1.0)
                    }
                }
            },
        };
        Some(st.merge_opt(nv_copy.get().as_ref()))
    }));

    let mut b = nativeview_primitives::dnd::DropIndicator::builder()
        .container_id(container_id)
        .position(position)
        .test_id(test_id)
        .data_slot("ui-drop-line")
        .class(class)
        .nv_style(themed_style);
    if let Some(iid) = item_id {
        b = b.item_id(iid);
    }
    b.build()
}
