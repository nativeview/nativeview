//! Sheet chrome builders: grab handles, header, scrollable content container, morph memo, and
//! body column assembly for [`crate::Sheet`].

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{EdgeInsets, InteractionEvent};
use nativeview_interop::traits::{HostToolkit, use_trait};
use nativeview_primitives::sheet::{
    KeyedSettledRect, ResolvedSheetMorph, SheetEdge, SheetSnapOutcome, SheetState,
    sheet_scrollbar_gutter_px,
};
use nativeview_reactive::{Callback, CopyProp, LocalSignal, Memo, StoredValue, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, Interaction, PointerEvents, ScrollAxes, Side,
};
use nativeview_view::{
    AriaProps, ChildrenFn, Node, OptTextProp, Prop, ScrollProps, Show, Text, View,
    use_browser_viewport_alignment, use_display_corner_radii, use_style_env,
};

use super::floating::{
    build_sheet_footer, effective_display_corners, keyboard_lift_for_sheet,
    resolve_floating_geometry, resolve_sheet_corner_specs, scope_consumed_sheet_insets,
    sheet_corner_defaults,
};
use crate::components::interactive::{InteractionProps, custom_event_f64};
use crate::components::layout::Separator;
use crate::components::layout::keyboard::avoiding::use_keyboard_insets;
use crate::components::layout::safe_area::SafeAreaEdges;
use crate::components::overlays::sheet::dock::SheetDockHandle;
use crate::components::overlays::sheet::dock::morph::eval_sheet_morph;
use crate::components::overlays::sheet::parts::resolve_layout_dir;
use crate::components::pan::{PanNodeExt, PanPhase};
use crate::recipes::SheetSlots;
use crate::theme::use_theme;

/// Builds the reactive memo resolving live dock-to-sheet morph geometry and corner radii.
#[allow(clippy::too_many_arguments)]
pub fn build_sheet_morph_memo(
    state: LocalSignal<SheetState>,
    dock: Option<SheetDockHandle>,
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    floating_copy: CopyProp<bool>,
    inset_copy: CopyProp<Option<f32>>,
    settled_open_rect: LocalSignal<Option<KeyedSettledRect>>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
) -> Memo<Option<ResolvedSheetMorph>> {
    Memo::new(move || {
        let theme = use_theme();
        let dir = resolve_layout_dir(dir_copy.get());
        let edge = edge_copy.get();
        let side = edge.resolve(dir);
        let geom = resolve_floating_geometry(floating_copy.get(), inset_copy.get());
        let ba = use_browser_viewport_alignment();
        let disp = effective_display_corners(use_display_corner_radii(), ba);
        let (inner_r, fallback_r) = sheet_corner_defaults(&theme, geom);
        let (kb_lifted, _) = keyboard_lift_for_sheet(side, geom, use_keyboard_insets());
        let open_corners =
            resolve_sheet_corner_specs(side, geom, disp, inner_r, fallback_r, kb_lifted);
        eval_sheet_morph(
            state,
            dock,
            use_native_docked(),
            edge,
            dir,
            geom,
            inner_r,
            open_corners,
            settled_open_rect.get(),
        )
    })
}

/// Builds the vertical flex column composing sheet header, scrollable content, and optional footer.
#[allow(clippy::too_many_arguments)]
pub fn build_sheet_body_column(
    header_view: impl View + 'static,
    content_node: Node,
    footer_opt: Option<ChildrenFn>,
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    floating_copy: CopyProp<bool>,
    inset_copy: CopyProp<Option<f32>>,
    under_toolbar_copy: CopyProp<bool>,
    safe_area_copy: CopyProp<SafeAreaEdges>,
    slot_footer: StyleSpec,
    resolve_sheet: impl Fn() -> SheetSlots + Copy + 'static,
    current_morph: impl Fn() -> Option<ResolvedSheetMorph> + Copy + 'static,
) -> Node {
    let mut body_column = Node::new()
        .style(move || {
            let mut s = TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .min_width_px(0.0)
                .min_height_px(0.0);
            if let Some(m) = current_morph()
                && m.frame.morphing
            {
                s = s.opacity(m.frame.content_opacity);
            }
            s
        })
        .child(header_view)
        .child(content_node);
    if let Some(footer_fn) = footer_opt {
        body_column = body_column.child(build_sheet_footer(
            footer_fn,
            edge_copy,
            dir_copy,
            floating_copy,
            inset_copy,
            under_toolbar_copy,
            safe_area_copy,
            slot_footer,
            resolve_sheet,
        ));
    }
    body_column
}

#[allow(clippy::too_many_arguments)]
fn build_sheet_handle(
    handle_id: String,
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    draggable_copy: CopyProp<bool>,
    state: LocalSignal<SheetState>,
    body_owned: StoredValue<bool>,
    slot_handle: StyleSpec,
    slot_handle_bar: StyleSpec,
    resolve_sheet: impl Fn() -> SheetSlots + Copy + 'static,
    sync_presenter: impl Fn() + Copy + 'static,
    apply_outcome: Callback<SheetSnapOutcome>,
    handle_opacity: impl Fn() -> Option<f32> + Copy + 'static,
) -> Node {
    let val_now = Memo::new(move || (state.with(|s| s.extent_fraction()) * 100.0).round() as i32);
    let val_min = Memo::new(move || (state.with(|s| s.min_fraction()) * 100.0).round() as i32);
    let val_max = Memo::new(move || (state.with(|s| s.max_fraction()) * 100.0).round() as i32);
    Node::new()
        .test_id(handle_id)
        .data_slot("sheet-handle")
        .aria(
            AriaProps::new()
                .role(AriaRole::Slider)
                .label("Sheet size")
                .orientation(move || {
                    if edge_copy.get().is_vertical() {
                        AriaOrientation::Vertical
                    } else {
                        AriaOrientation::Horizontal
                    }
                })
                .value_now(move || Some(val_now.get() as f32))
                .value_min(move || Some(val_min.get() as f32))
                .value_max(move || Some(val_max.get() as f32)),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .class(move || resolve_sheet().handle.merge(slot_handle.clone()))
        .style(move || {
            let s = TypedStyle::new().capture_on_primary_down();
            if let Some(op) = handle_opacity() {
                s.opacity(op)
            } else {
                s
            }
        })
        // The handle owns its touches: the panel's body pan must neither start on them nor, with a
        // finger already resting on the body, keep driving the sheet.
        .on_event::<Interaction>(InteractionEvent::PointerDown, |cx| cx.stop_propagation())
        .on_pan(move |pan| {
            if !untrack(|| draggable_copy.get()) {
                return;
            }
            let dir = untrack(|| resolve_layout_dir(dir_copy.get()));
            let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
            match pan.phase {
                PanPhase::Start => {
                    body_owned.set(false);
                    state.with_mut(|s| s.begin_drag(true));
                }
                PanPhase::Move => {
                    if pan.dx.abs() > 1e-3 || pan.dy.abs() > 1e-3 {
                        state.with_mut(|s| {
                            let _ = s.update_drag_2d(dir, pan.total_dx, pan.total_dy, 0.0);
                        });
                        sync_presenter();
                    }
                }
                PanPhase::End if state.with_untracked(|s| s.is_dragging()) => {
                    let outcome = state.with_mut(|s| s.end_drag_2d(dir, pan.vx, pan.vy, is_live));
                    let _ = apply_outcome.try_call(outcome);
                }
                PanPhase::Cancel if state.with_untracked(|s| s.is_dragging()) => {
                    let outcome = state.with_mut(|s| s.end_drag_2d(dir, 0.0, 0.0, is_live));
                    let _ = apply_outcome.try_call(outcome);
                }
                _ => {}
            }
        })
        .on_custom("setnumericvalue", move |cx| {
            let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
            if let Some(pct) = custom_event_f64(cx.event())
                && let Some(outcome) = state.with_mut(|s| s.set_value_percent(pct, is_live))
            {
                let _ = apply_outcome.try_call(outcome);
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let key = cx.event().key().to_owned();
            let dir = untrack(|| resolve_layout_dir(dir_copy.get()));
            let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
            if let Some(outcome) = state.with_mut(|s| s.handle_key(&key, dir, is_live)) {
                cx.stop_propagation();
                let _ = apply_outcome.try_call(outcome);
            }
        })
        .child(
            Node::new()
                .data_slot("sheet-handle-bar")
                .class(move || resolve_sheet().handle_bar.merge(slot_handle_bar.clone())),
        )
}

/// Builds the sheet's optional title + close button header row and divider.
#[allow(clippy::too_many_arguments)]
pub fn build_sheet_header(
    title_id_str: String,
    close_tid: String,
    title_copy: CopyProp<Option<Cow<'static, str>>>,
    close_copy: CopyProp<Option<Cow<'static, str>>>,
    close_a11y_copy: CopyProp<Option<Cow<'static, str>>>,
    slot_header: StyleSpec,
    slot_title: StyleSpec,
    slot_close: StyleSpec,
    slot_close_label: StyleSpec,
    resolve_sheet: impl Fn() -> SheetSlots + Copy + 'static,
    dismiss: Callback<()>,
) -> impl View {
    Show::new(
        move || title_copy.get().is_some() || close_copy.get().is_some(),
        move || {
            let tid = title_id_str.clone();
            let c_tid = close_tid.clone();
            let sh_inner = slot_header.clone();
            let st_inner = slot_title.clone();
            let sc_inner = slot_close.clone();
            let scl_inner = slot_close_label.clone();
            let title_slot = Show::new(
                move || title_copy.get().is_some(),
                move || {
                    let tid = tid.clone();
                    let st = st_inner.clone();
                    Text(move || title_copy.get().unwrap_or(Cow::Borrowed("")))
                        .debug_id(tid.clone())
                        .test_id(tid)
                        .data_slot("sheet-title")
                        .class(move || resolve_sheet().title.merge(st.clone()))
                },
            )
            .fallback(Node::new);

            let close_slot = Show::new(
                move || close_copy.get().is_some(),
                move || {
                    let c_tid = c_tid.clone();
                    let sc = sc_inner.clone();
                    let scl = scl_inner.clone();
                    crate::components::actions::Pressable::builder()
                        .test_id(c_tid)
                        .data_slot("sheet-close")
                        .accessibility_label(OptTextProp::Derived(Box::new(move || {
                            close_a11y_copy.get().or_else(|| close_copy.get())
                        })))
                        .class(Prop::Derived(Box::new(move || {
                            resolve_sheet().close.merge(sc.clone())
                        })))
                        .on_press(dismiss)
                        .children(
                            Text(move || close_copy.get().unwrap_or(Cow::Borrowed("")))
                                .data_slot("sheet-close-label")
                                .class(move || resolve_sheet().close_label.merge(scl.clone())),
                        )
                        .build()
                },
            );

            (
                Node::new()
                    .data_slot("sheet-header")
                    .class(move || resolve_sheet().header.merge(sh_inner.clone()))
                    .child(title_slot)
                    .child(close_slot),
                Separator::builder().build(),
            )
        },
    )
}

/// Builds the leading and trailing sheet drag-handle views (including native decorative pill).
#[allow(clippy::too_many_arguments)]
pub fn build_sheet_handles(
    h_id: String,
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    show_handle_copy: CopyProp<Option<bool>>,
    draggable_copy: CopyProp<bool>,
    state: LocalSignal<SheetState>,
    body_owned: StoredValue<bool>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
    slot_handle: StyleSpec,
    slot_handle_bar: StyleSpec,
    resolve_sheet: impl Fn() -> SheetSlots + Copy + 'static,
    sync_presenter: impl Fn() + Copy + 'static,
    apply_outcome: Callback<SheetSnapOutcome>,
    handle_opacity: impl Fn() -> Option<f32> + Copy + 'static,
) -> (impl View, impl View) {
    let want_handle = move || {
        show_handle_copy
            .get()
            .unwrap_or_else(|| edge_copy.get().is_vertical())
    };
    let handle_after = move || {
        let side = edge_copy.get().resolve(resolve_layout_dir(dir_copy.get()));
        matches!(side, Side::Top | Side::Left)
    };
    // Native sheet: UIKit owns the drag and its accessibility, so the pill (which must match the
    // docked bar's across the transition) is decorative.
    let (native_id, native_handle, native_bar) =
        (h_id.clone(), slot_handle.clone(), slot_handle_bar.clone());
    let native_pill = Show::new(
        move || want_handle() && !handle_after() && use_native_docked(),
        move || {
            let (handle, bar) = (native_handle.clone(), native_bar.clone());
            Node::new()
                .test_id(native_id.clone())
                .data_slot("sheet-handle")
                .aria(AriaProps::new().hidden(true))
                .class(move || resolve_sheet().handle.merge(handle.clone()))
                .style(TypedStyle::new().pointer_events(PointerEvents::None))
                .child(
                    Node::new()
                        .data_slot("sheet-handle-bar")
                        .class(move || resolve_sheet().handle_bar.merge(bar.clone())),
                )
        },
    );
    let handle = Rc::new(move || {
        build_sheet_handle(
            h_id.clone(),
            edge_copy,
            dir_copy,
            draggable_copy,
            state,
            body_owned,
            slot_handle.clone(),
            slot_handle_bar.clone(),
            resolve_sheet,
            sync_presenter,
            apply_outcome,
            handle_opacity,
        )
    });
    let leading_build = Rc::clone(&handle);
    let leading = Show::new(
        move || want_handle() && !handle_after() && !use_native_docked(),
        move || leading_build(),
    );
    let trailing = Show::new(
        move || want_handle() && handle_after() && !use_native_docked(),
        move || handle(),
    );
    ((leading, native_pill), trailing)
}

/// `spec` with `insets` on top of its own padding. In a style of their own they would take the place of the padding of the class.
pub fn with_more_padding(spec: &StyleSpec, insets: EdgeInsets) -> StyleSpec {
    StyleSpec::from_owned(spec.resolve(&use_theme().to_theme_values(), &use_style_env()).add_padding_insets(insets))
}

/// Builds the scrollable sheet content. While it overflows, its inline-end padding also holds the
/// scrollbar gutter, on top of the padding the caller set.
#[allow(clippy::too_many_arguments)]
pub fn build_sheet_content_node(
    sc_id: String,
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    safe_area_copy: CopyProp<SafeAreaEdges>,
    inner_scroll: StoredValue<f32>,
    scontent: StyleSpec,
    resolve_sheet: impl Fn() -> SheetSlots + Copy + 'static,
    children: ChildrenFn,
) -> Node {
    let viewport_h = StoredValue::new(0.0f32);
    let content_h = StoredValue::new(0.0f32);
    let is_overflowing = LocalSignal::new(false);
    let measure = move || {
        let viewport = viewport_h.try_with(|h| *h).unwrap_or(0.0);
        let content = content_h.try_with(|h| *h).unwrap_or(0.0);
        is_overflowing.set_if_changed(content > viewport + 1.0);
    };
    Node::new()
        .test_id(sc_id)
        .data_slot("sheet-content")
        .with(ScrollProps::new().axes(ScrollAxes::Vertical))
        .class(move || {
            let content = resolve_sheet().content.merge(scontent.clone());
            if !is_overflowing.try_with(|v| *v).unwrap_or(false) {
                return content;
            }
            let theme = use_theme();
            let gutter = sheet_scrollbar_gutter_px(true, theme.text_scale);
            let is_rtl = resolve_layout_dir(dir_copy.get()) == LayoutDirection::Rtl;
            let (left, right) = if is_rtl { (gutter, 0.0) } else { (0.0, gutter) };
            with_more_padding(&content, EdgeInsets { left, right, ..EdgeInsets::default() })
        })
        .on_resize(move |cx| {
            let _ = viewport_h.try_set(cx.event().height());
            measure();
        })
        .on_scroll(move |cx| {
            let ev = cx.event();
            let _ = inner_scroll.try_set(ev.y().max(0.0));
            let _ = content_h.try_set(ev.height());
            measure();
        })
        .child(scope_consumed_sheet_insets(
            edge_copy,
            dir_copy,
            safe_area_copy,
            children.call(),
        ))
}
