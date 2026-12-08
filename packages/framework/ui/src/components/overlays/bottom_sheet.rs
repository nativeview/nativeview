//! Multi-snap-point, velocity-aware, drag-to-dismiss [`BottomSheet`] component backed by
//! [`BottomSheetState`], top-layer `<dialog>` + `OverlayLayer::Modal`, and pointer-captured drag
//! handle snapping.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, EdgeInsets, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{create_effect, untrack, Callback, LocalSignal, Signal, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, CursorKind, Display, Overflow, OverflowWrap, ScrollAxes, TextAlign,
};
use nativeview_view::{
    component, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop,
    ScrollProps, Show, Text, TraitValueScope, View,
};

use super::{register_trap_cleanup, TrapCleanupState};
pub use crate::components::bottom_sheet_state::{
    BottomSheetState, DragHandoff, SheetDetent, SheetSnapOutcome,
};
use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{
    active_bg, custom_event_f64, hover_bg, use_instance_id, InteractionProps,
};
use crate::components::layout::safe_area::{use_safe_area_insets, SafeAreaEdges, SafeAreaInsets};
use crate::components::overlays::close::use_modal_close_latch_with;
use crate::components::pan::{PanNodeExt, PanPhase};
use crate::focus::{current_focused_id, notify_focus_scope, use_focus_scope};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Layer};

/// Accessible multi-detent bottom sheet component rendered in the top layer (`<dialog>` +
/// `OverlayLayer::Modal`) with pointer-captured velocity drag handle, backdrop dismissal,
/// keyboard handle controls, and inner scroll tracking.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn BottomSheet(
    open: Prop<bool>,
    #[prop(default = vec![SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full])]
    detents: Prop<Vec<SheetDetent>>,
    #[prop(default = 1)] initial_detent: Prop<usize>,
    #[prop(default = 800.0)] viewport_height: Prop<f32>,
    #[prop(default = true)] dismissible: Prop<bool>,
    #[prop(default = SafeAreaEdges::BOTTOM | SafeAreaEdges::HORIZONTAL)] safe_area: Prop<SafeAreaEdges>,
    #[prop(default)] title: OptTextProp,
    #[prop(default)] previous_focus: OptTextProp,
    #[prop(optional, strip_option, into)] on_dismiss: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_detent_change: Option<Callback<SheetDetent>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let open_copy = open.into_copy();
    let detents_copy = detents.into_copy();
    let initial_detent_copy = initial_detent.into_copy();
    let viewport_h_copy = viewport_height.into_copy();
    let dismissible_copy = dismissible.into_copy();
    let safe_area_copy = safe_area.into_copy();
    let title_copy = title.into_copy();
    let prev_focus_copy = previous_focus.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let focus_scope = use_focus_scope();
    let cleanup = Rc::new(RefCell::new(TrapCleanupState::default()));
    register_trap_cleanup(Rc::clone(&cleanup), focus_scope);

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-bottom-sheet", tid_init.as_deref());
    let handle_id = format!("{base_id}-handle");
    let scroll_id = format!("{base_id}-scroll");
    let title_id_str = format!("{base_id}-title");

    let inner_scroll_top = Signal::new(0.0f32);
    let start_fraction = StoredValue::new(0.0f32);
    let state = LocalSignal::new(untrack(|| {
        BottomSheetState::new(
            detents_copy.get(),
            initial_detent_copy.get(),
            viewport_h_copy.get(),
        )
        .with_dismissible(dismissible_copy.get())
        .with_open(open_copy.get())
    }));

    create_effect(move || {
        let vh = viewport_h_copy.get();
        let dis = dismissible_copy.get();
        detents_copy.with(|d| {
            state.with_mut(|s| s.sync_config(d, vh, dis));
        });
    });

    let cleanup_tr = Rc::clone(&cleanup);
    let latch = use_modal_close_latch_with(open_copy, move |is_open| {
        if is_open {
            let prev = untrack(|| prev_focus_copy.get())
                .filter(|pf| !pf.is_empty())
                .map(Cow::into_owned)
                .or_else(current_focused_id);
            {
                let mut c = cleanup_tr.borrow_mut();
                c.active = true;
                c.previous_focus = prev;
            }
            let init_idx = untrack(|| initial_detent_copy.get());
            state.with_mut(|s| s.open_at(init_idx));
            let _ = inner_scroll_top.try_set(0.0);
        } else {
            let restored = {
                let mut c = cleanup_tr.borrow_mut();
                c.active = false;
                c.active_focus = None;
                c.previous_focus.take()
            };
            state.with_mut(|s| {
                s.open = false;
                s.dragging = false;
            });
            if let Some(ref fid) = restored {
                notify_focus_scope(fid);
            }
        }
    });

    let restore_if_still_open = move || {
        if untrack(|| open_copy.get()) {
            state.with_mut(|s| {
                let idx = s.active_index();
                s.open_at(idx);
            });
        }
    };

    let emit_dismiss = Callback::new(move |()| {
        if !latch.is_open() {
            restore_if_still_open();
            return;
        }
        let _ = latch.close(None);
        if let Some(handler) = on_dismiss {
            let _ = handler.try_call(());
        }
        restore_if_still_open();
    });

    let apply_outcome = Callback::new(move |outcome: SheetSnapOutcome| match outcome {
        SheetSnapOutcome::Snapped { detent, .. } => {
            if let Some(handler) = on_detent_change {
                let _ = handler.try_call(detent);
            }
        }
        SheetSnapOutcome::Dismissed => {
            let _ = emit_dismiss.try_call(());
        }
    });

    let sheet_show = Show::new(open_copy, move || {
        let b_id = base_id.clone();
        let h_id = handle_id.clone();
        let sc_id = scroll_id.clone();
        let tid_str = title_id_str.clone();
        let tid_for_aria = title_id_str.clone();
        let children = children.clone();

        let sheet_mod = crate::components::html_tables::html_dialog_mod(move || {
            let theme = use_theme();
            let is_open = open_copy.get();
            let dis = dismissible_copy.get();
            let frac = state.with(|s| s.height_fraction());
            let return_focus = prev_focus_copy
                .get()
                .filter(|pf| !pf.is_empty())
                .map(Cow::into_owned);
            (
                is_open,
                OverlaySpec::modal(is_open, dis, dis, theme.scrim)
                    .with_return_focus_id(return_focus),
                vec![("detent-fraction".to_owned(), format!("{frac:.2}"))],
            )
        });

        let title_view = Show::new(
            move || title_copy.get().is_some(),
            move || {
                let tid = tid_str.clone();
                Text(move || title_copy.get().unwrap_or(Cow::Borrowed("")))
                    .debug_id(tid.clone())
                    .test_id(tid)
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .min_width_px(0.0)
                            .overflow_wrap(OverflowWrap::BreakWord)
                            .line_height_ratio(theme.typography.title.line_height)
                            .text_style(TypedTextStyle {
                                color: theme.text.primary,
                                font_size: theme.typography.title.size,
                                font_weight: 700,
                                text_align: TextAlign::Left,
                                opacity: 1.0,
                            })
                    })
            },
        );

        let handle_node = Node::new()
            .test_id(h_id)
            .aria(
                AriaProps::new()
                    .role(AriaRole::Slider)
                    .label("Sheet height")
                    // Up / Down snap the detents (a slider is horizontal by default).
                    .orientation(AriaOrientation::Vertical)
                    .value_now(move || Some((state.with(|s| s.height_fraction()) * 100.0).round()))
                    .value_min(move || Some((state.with(|s| s.min_fraction()) * 100.0).round()))
                    .value_max(move || Some((state.with(|s| s.max_fraction()) * 100.0).round())),
            )
            .with(InteractionProps::new().focusable(true).tab_index(0i16))
            .style(move || {
                let theme = use_theme();
                let handle_hover = hover_bg(&theme, ColorRgba::TRANSPARENT);
                let handle_active = active_bg(&theme, ColorRgba::TRANSPARENT);
                let focus_border = theme.border.focus;
                TypedStyle::new()
                    .width_pct(100.0)
                    .padding_xy(0.0, theme.spacing.xs)
                    .justify_content(FlexJustify::Center)
                    .align_items(FlexAlign::Center)
                    .radius(theme.radius.sm)
                    .capture_on_primary_down()
                    .cursor(CursorKind::Grab)
                    .on_hover_with(|p| p.bg(handle_hover))
                    .on_active_with(|p| p.bg(handle_active).cursor(CursorKind::Grabbing))
                    .on_focus_visible_with(|p| p.outline(2.0, focus_border).outline_offset(2.0))
            })
            .on_pan(move |pan| match pan.phase {
                PanPhase::Start => {
                    start_fraction.set(state.with_untracked(|s| s.height_fraction()));
                }
                PanPhase::Move => {
                    if pan.dy.abs() > 1e-3 {
                        let scroll_top = inner_scroll_top.peek();
                        state.with_mut(|s| {
                            let _ = s.set_drag_from_start(
                                start_fraction.get(),
                                pan.total_dy,
                                scroll_top,
                            );
                        });
                    }
                }
                PanPhase::End => {
                    let outcome = state.with_mut(|s| s.end_drag(pan.vy));
                    let _ = apply_outcome.try_call(outcome);
                }
                PanPhase::Cancel => {
                    let outcome = state.with_mut(|s| s.end_drag(0.0));
                    let _ = apply_outcome.try_call(outcome);
                }
            })
            .on_custom("setnumericvalue", move |cx| {
                if let Some(pct) = custom_event_f64(cx.event())
                    && let Some(outcome) = state.with_mut(|s| s.set_value_percent(pct))
                {
                    let _ = apply_outcome.try_call(outcome);
                }
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                let key = cx.event().key().to_owned();
                if let Some(outcome) = state.with_mut(|s| s.handle_key(&key)) {
                    cx.stop_propagation();
                    let _ = apply_outcome.try_call(outcome);
                }
            })
            .child({
                let handle_bar_style = move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_px(44.0)
                        .height_px(4.0)
                        .surface(TypedSurfaceStyle {
                            background: theme.border.strong,
                            border_width: 0.0,
                            border_color: ColorRgba::TRANSPARENT,
                            border_radius: theme.radius.full,
                            opacity: 1.0,
                            box_shadow: None,
                        })
                };
                Node::new().style(handle_bar_style)
            });

        let sheet_style = move || {
            let theme = use_theme();
            let sheet_h = state.with(|s| s.sheet_height_px());
            let safe = use_safe_area_insets().masked(safe_area_copy.get());
            TypedStyle::new()
                .position_fixed()
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .width_pct(100.0)
                .height_px(sheet_h)
                .flex_col()
                .padding_insets(EdgeInsets::all(theme.spacing.lg))
                .gap(theme.spacing.md)
                .z_index(Layer::Modal.z() + 1)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.overlay,
                    border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
                    border_color: theme.border.default,
                    border_radius: theme.radius.lg,
                    opacity: 1.0,
                    box_shadow: theme.elevation.overlay,
                })
                .merge_opt(nv_style_copy.get().as_ref())
                .add_padding_insets(safe.to_edge_insets())
        };

        Node::new()
            .debug_id(b_id.clone())
            .test_id(b_id)
            .with(sheet_mod)
            .aria(
                AriaProps::new()
                    .role(AriaRole::Dialog)
                    .modal(true)
                    .labelled_by(OptTextProp::Derived(Box::new(move || {
                        title_copy.get().map(|_| Cow::Owned(tid_for_aria.clone()))
                    }))),
            )
            .with(InteractionProps::new().focusable(true).tab_index(-1i16))
            .style(sheet_style)
            .on_press(move |cx| cx.stop_propagation())
            .on_custom("close", move |_| {
                if untrack(|| dismissible_copy.get()) {
                    let _ = emit_dismiss.try_call(());
                }
            })
            .child(handle_node)
            .child(title_view)
            .child(
                Node::new()
                    .test_id(sc_id)
                    .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                    .style(
                        TypedStyle::new()
                            .flex_grow(1.0)
                            .flex_shrink(1.0)
                            .min_height_px(0.0)
                            .width_pct(100.0)
                            .overflow_mode(Overflow::Scroll),
                    )
                    .on_scroll(move |cx| {
                        let _ = inner_scroll_top.try_set(cx.event().y().max(0.0));
                    })
                    .child(TraitValueScope::<SafeAreaInsets, _>::new(
                        move || use_safe_area_insets().consuming(safe_area_copy.get()),
                        children.call(),
                    )),
            )
    });

    if with.is_empty() {
        AnyView::new(sheet_show)
    } else {
        AnyView::new(
            Node::new()
                .style(TypedStyle::new().display(Display::Contents))
                .with(with)
                .child(sheet_show),
        )
    }
}
