//! Horizontal multi-pane stack ([`SlidingPanes`]) showing 1–3 fixed-measure panes side-by-side
//! while collapsing overflowed ancestor panes into clickable vertical spines (`44 dp` default)
//! with rotated labels, overflow counter spine, horizontal scroll-snap, RTL mirroring, reduced
//! motion, and keyboard index/prev/next focus navigation.

pub mod layout;
pub mod pane;
pub mod spine;

use std::borrow::Cow;
use std::collections::HashMap;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_reactive::{Callback, Memo, ReadSignal, provide_context, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{
    AriaRole, Overflow, OverscrollBehavior, ScrollAxes, ScrollSnapAxis, ScrollSnapStrictness,
    Scrollbars,
};
use nativeview_view::{
    AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, RetainPolicy, ScrollProps,
    View, component, use_node_rect_when, use_node_ref,
};

use crate::components::interactive::use_instance_id;
use crate::parts::use_is_rtl;
use crate::theme::use_theme;

pub use self::layout::{
    DEFAULT_ACTIVE_MIN_WIDTH_PX, DEFAULT_MAX_SPINES, DEFAULT_MAX_VISIBLE_PANES,
    DEFAULT_PANE_WIDTH_PX, DEFAULT_SPINE_WIDTH_PX, SlidingPanesLayout, SpineAccent,
};
pub use self::pane::{
    SlidingPaneContext, SlidingPaneItem, VisiblePaneRow, build_visible_pane_node,
    resolve_container_width, target_captures_text_keys, use_sliding_panes, valid_positive,
};
pub use self::spine::{
    SpineDescriptor, build_overflow_spine_view, build_spine_view, spine_accessible_label,
};

/// Horizontal multi-pane stack showing 1–3 fixed-measure panes side-by-side while collapsing
/// overflowed ancestor panes into clickable `44 dp` vertical spines with rotated labels,
/// horizontal snap scrolling, RTL mirroring, reduced-motion support, and keyboard navigation.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SlidingPanes(
    panes: Prop<Vec<SlidingPaneItem>>,
    #[prop(default = 0)] active_index: Prop<usize>,
    #[prop(default = DEFAULT_PANE_WIDTH_PX)] pane_width_px: Prop<f32>,
    /// Optional external per-pane width overrides in dp keyed by [`SlidingPaneItem::id`],
    /// enabling reactive divider resizing without rebuilding `panes` and preserving widths across
    /// drag-and-drop reordering. Takes precedence over [`SlidingPaneItem::width_px`].
    #[prop(default)] pane_widths: OptProp<HashMap<Cow<'static, str>, f32>>,
    #[prop(default = DEFAULT_ACTIVE_MIN_WIDTH_PX)] active_min_width_px: Prop<f32>,
    #[prop(default)] solo_max_width_px: OptProp<f32>,
    #[prop(default = DEFAULT_SPINE_WIDTH_PX)] spine_width_px: Prop<f32>,
    #[prop(default = DEFAULT_MAX_VISIBLE_PANES)] max_visible_panes: Prop<usize>,
    #[prop(default = DEFAULT_MAX_SPINES)] max_spines: Prop<usize>,
    #[prop(default)] container_width: OptProp<f32>,
    #[prop(default = true)] snap: Prop<bool>,
    #[prop(default = true)] keyboard_nav: Prop<bool>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(optional, strip_option, into)] on_active_change: Option<Callback<usize>>,
    #[prop(optional, strip_option, into)] on_overflow_press: Option<Callback<usize>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let panes_copy = panes.into_copy();
    let active_copy = active_index.into_copy();
    let pane_w_copy = pane_width_px.into_copy();
    let pane_widths_copy = pane_widths.into_copy();
    let active_min_copy = active_min_width_px.into_copy();
    let solo_max_copy = solo_max_width_px.into_copy();
    let spine_w_copy = spine_width_px.into_copy();
    let max_vis_copy = max_visible_panes.into_copy();
    let max_spines_copy = max_spines.into_copy();
    let cw_copy = container_width.into_copy();
    let snap_copy = snap.into_copy();
    let kb_copy = keyboard_nav.into_copy();
    let dir_copy = direction.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-sliding-panes", tid_init.as_deref());

    let root_ref = use_node_ref();
    let measured_rect = use_node_rect_when(root_ref, move || {
        valid_positive(cw_copy.get()).is_none()
    });

    let pane_count = Memo::new(move || panes_copy.with(Vec::len));
    let clamped_active = Memo::new(move || {
        let len = pane_count.get();
        if len == 0 {
            0
        } else {
            active_copy.get().min(len - 1)
        }
    });

    let layout = Memo::new(move || {
        let overrides: Vec<Option<f32>> = panes_copy.with(|items| {
            pane_widths_copy.with(|map_opt| {
                items
                    .iter()
                    .map(|item| {
                        map_opt
                            .as_ref()
                            .and_then(|m| m.get(&item.id).copied())
                            .and_then(|w| valid_positive(Some(w)))
                            .or_else(|| valid_positive(item.width_px))
                    })
                    .collect()
            })
        });
        SlidingPanesLayout::compute_with_widths(
            overrides.len(),
            clamped_active.get(),
            resolve_container_width(cw_copy.get(), measured_rect.get()),
            &overrides,
            pane_w_copy.get(),
            active_min_copy.get(),
            spine_w_copy.get(),
            max_vis_copy.get(),
            max_spines_copy.get(),
        )
    });

    // What the spines leave for the panes. Nothing is measured at first and in a page from the server: one pane is there then,
    // and takes what it gets.
    let room = Memo::new(move || {
        let width = resolve_container_width(cw_copy.get(), measured_rect.get());
        let spines = layout.with(|l| l.leading_spine_slots() + l.trailing_spine_slots()) as f32;
        if width > 0.0 { (width - spines * spine_w_copy.get()).max(1.0) } else { 0.0 }
    });

    let is_rtl = move || use_is_rtl(dir_copy.get());
    let resolved_spine_w = move || {
        valid_positive(Some(spine_w_copy.get())).unwrap_or(DEFAULT_SPINE_WIDTH_PX)
    };

    let select_cb = Callback::new(move |next: usize| {
        let len = untrack(|| pane_count.get());
        if len == 0 {
            return;
        }
        if let Some(cb) = on_active_change {
            let _ = cb.try_call(next.min(len - 1));
        }
    });

    provide_context(SlidingPaneContext::new(clamped_active, pane_count, select_cb));

    let leading_overflow_cb = Callback::new(move |overflow_count: usize| {
        if let Some(cb) = on_overflow_press {
            let _ = cb.try_call(overflow_count);
        } else if overflow_count > 0 {
            let _ = select_cb.try_call(overflow_count - 1);
        }
    });

    let trailing_overflow_cb = Callback::new(move |overflow_count: usize| {
        if let Some(cb) = on_overflow_press {
            let _ = cb.try_call(overflow_count);
        } else {
            let start = untrack(|| layout.get().trailing_end);
            let _ = select_cb.try_call(start);
        }
    });

    let leading_spines_each = Prop::Derived(Box::new(move || {
        let l = layout.get();
        panes_copy.with(|items| {
            items
                .get(l.spine_start..l.spine_end)
                .unwrap_or(&[])
                .iter()
                .enumerate()
                .map(|(offset, item)| SpineDescriptor {
                    id: item.id.clone(),
                    index: l.spine_start + offset,
                    title: item.title.clone(),
                    kicker: item.kicker.clone(),
                    status_label: item.status_label.clone(),
                    href: item.href.clone(),
                    accent: item.accent,
                    trailing: false,
                })
                .collect::<Vec<_>>()
        })
    }));

    let trailing_spines_each = Prop::Derived(Box::new(move || {
        let l = layout.get();
        panes_copy.with(|items| {
            items
                .get(l.trailing_start..l.trailing_end)
                .unwrap_or(&[])
                .iter()
                .enumerate()
                .map(|(offset, item)| SpineDescriptor {
                    id: item.id.clone(),
                    index: l.trailing_start + offset,
                    title: item.title.clone(),
                    kicker: item.kicker.clone(),
                    status_label: item.status_label.clone(),
                    href: item.href.clone(),
                    accent: item.accent,
                    trailing: true,
                })
                .collect::<Vec<_>>()
        })
    }));

    let visible_panes_each = Prop::Derived(Box::new(move || {
        let l = layout.get();
        let active = clamped_active.get();
        let total = pane_count.get();
        panes_copy.with(|items| {
            items
                .get(l.visible_start..l.visible_end)
                .unwrap_or(&[])
                .iter()
                .enumerate()
                .map(|(offset, item)| {
                    let index = l.visible_start + offset;
                    VisiblePaneRow {
                        item: item.clone(),
                        index,
                        is_active: index == active,
                        is_solo: total == 1,
                        is_last_visible: index + 1 == l.visible_end,
                    }
                })
                .collect::<Vec<_>>()
        })
    }));

    let leading_overflow_view = build_overflow_spine_view(
        move || layout.get().overflow_count,
        resolved_spine_w,
        is_rtl,
        false,
        format!("{base_id}-overflow-leading"),
        leading_overflow_cb,
    );

    let trailing_overflow_view = build_overflow_spine_view(
        move || layout.get().trailing_overflow,
        resolved_spine_w,
        is_rtl,
        true,
        format!("{base_id}-overflow-trailing"),
        trailing_overflow_cb,
    );

    let base_for_leading = base_id.clone();
    let leading_spines_view = For::new(
        leading_spines_each,
        |d: &SpineDescriptor| d.id.clone(),
        move |sig: ReadSignal<SpineDescriptor>| {
            build_spine_view(sig, resolved_spine_w, is_rtl, base_for_leading.clone(), select_cb)
        },
    );

    let base_for_trailing = base_id.clone();
    let trailing_spines_view = For::new(
        trailing_spines_each,
        |d: &SpineDescriptor| d.id.clone(),
        move |sig: ReadSignal<SpineDescriptor>| {
            build_spine_view(sig, resolved_spine_w, is_rtl, base_for_trailing.clone(), select_cb)
        },
    );

    let base_for_panes = base_id.clone();
    let visible_panes_view = For::new_uncompared(
        visible_panes_each,
        |row: &VisiblePaneRow| row.item.id.clone(),
        move |sig: ReadSignal<VisiblePaneRow>| {
            build_visible_pane_node(
                sig,
                base_for_panes.clone(),
                snap_copy,
                solo_max_copy,
                active_min_copy,
                pane_w_copy,
                pane_widths_copy,
                room,
                is_rtl,
                select_cb,
            )
        },
    )
    .retain(RetainPolicy::new(8));

    let panes_viewport = Node::new()
        .test_id(format!("{base_id}-viewport"))
        .data_slot("sliding-panes-viewport")
        .with(
            ScrollProps::new()
                .axes(move || {
                    if snap_copy.get() {
                        ScrollAxes::Horizontal
                    } else {
                        ScrollAxes::None
                    }
                })
                .scrollbars(Scrollbars::Never)
                .overscroll_behavior_x(OverscrollBehavior::Contain)
                .scroll_snap_axis(move || {
                    if snap_copy.get() {
                        ScrollSnapAxis::X
                    } else {
                        ScrollSnapAxis::None
                    }
                })
                .scroll_snap_strictness(ScrollSnapStrictness::Proximity),
        )
        .style(move || {
            let theme = use_theme();
            let mut s = TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Stretch)
                .flex_grow(1.0)
                .min_width_px(0.0)
                .height_pct(100.0)
                .bg(theme.surface.canvas);
            if is_rtl() {
                s = s.flex_row_reverse();
            }
            s
        })
        .child(visible_panes_view);

    let root_label = OptTextProp::Derived(Box::new(move || {
        Some(a11y_copy.get().unwrap_or(Cow::Borrowed("Sliding panes")))
    }));

    Node::new()
        .node_ref(root_ref)
        .test_id(base_id)
        .data_slot("sliding-panes")
        .aria(AriaProps::new().role(AriaRole::Region).label(root_label))
        .class(class_copy)
        .with(with)
        .style(move || {
            let theme = use_theme();
            let mut s = TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Stretch)
                .height_pct(100.0)
                .min_width_px(0.0)
                .overflow(Overflow::Hidden)
                .bg(theme.surface.canvas);
            if is_rtl() {
                s = s.flex_row_reverse();
            }
            match valid_positive(cw_copy.get()) {
                Some(w) => s = s.width_px(w),
                None => s = s.width_pct(100.0),
            }
            s.merge_opt(nv_style_copy.get().as_ref())
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if !untrack(|| kb_copy.get()) {
                return;
            }
            let ev = cx.event();
            if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                return;
            }
            if target_captures_text_keys(cx.store(), cx.target(), cx.current_target()) {
                return;
            }
            let len = untrack(|| pane_count.get());
            if len == 0 {
                return;
            }
            let cur = untrack(|| clamped_active.get());
            let rtl = untrack(is_rtl);
            let next = match ev.key() {
                "[" => cur.checked_sub(1),
                "]" => (cur + 1 < len).then_some(cur + 1),
                "ArrowLeft" => {
                    if rtl {
                        (cur + 1 < len).then_some(cur + 1)
                    } else {
                        cur.checked_sub(1)
                    }
                }
                "ArrowRight" => {
                    if rtl {
                        cur.checked_sub(1)
                    } else {
                        (cur + 1 < len).then_some(cur + 1)
                    }
                }
                "Home" => (cur != 0).then_some(0),
                "End" => (cur + 1 < len).then_some(len - 1),
                key if key.len() == 1 => {
                    let b = key.as_bytes()[0];
                    if (b'1'..=b'9').contains(&b) {
                        let idx = usize::from(b - b'1');
                        (idx < len && idx != cur).then_some(idx)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(target) = next {
                cx.prevent_default();
                cx.stop_propagation();
                let _ = select_cb.try_call(target);
            }
        })
        .child(leading_overflow_view)
        .child(leading_spines_view)
        .child(panes_viewport)
        .child(trailing_spines_view)
        .child(trailing_overflow_view)
}
