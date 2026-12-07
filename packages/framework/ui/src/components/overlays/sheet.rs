//! Accessible side-anchored slide-over [`Sheet`] (left or right drawer) built on native
//! `<dialog closedby="...">` + `OverlayLayer::Modal` + [`FocusTrap`].

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{create_effect, untrack, Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Display, FlexWrap, OverflowWrap, ScrollAxes, TextAlign};
use nativeview_view::{
    component, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop,
    ScrollProps, Show, Text, View,
};

use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{use_instance_id, with_pressable_states, InteractionProps};
use crate::components::layout::Separator;
use crate::components::overlays::close::use_modal_close_latch_with;
use crate::components::overlays::{register_trap_cleanup, TrapCleanupState};
use crate::focus::{
    current_focused_id, notify_focus_scope, use_focus_scope, FocusTrap, FocusTrapAction,
    FocusableEntry,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Layer};

/// Viewport edge a [`Sheet`] anchors against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SheetSide {
    /// Anchored to the left viewport edge.
    #[default]
    Left,
    /// Anchored to the right viewport edge.
    Right,
}

impl SheetSide {
    /// Returns the lowercase side token (`"left"` or `"right"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// Accessible side-anchored modal sheet/drawer (`Left` or `Right`) sharing top-layer `<dialog>`
/// semantics on Web and [`FocusTrap`] + `OverlayLayer::Modal` on Skia/Headless.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Sheet(
    open: Prop<bool>,
    #[prop(default)] side: Prop<SheetSide>,
    #[prop(default = 300.0)] width_px: Prop<f32>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] title: OptTextProp,
    #[prop(default)] close_label: OptTextProp,
    #[prop(default)] close_accessibility_label: OptTextProp,
    #[prop(default)] close_test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] focusable_ids: Prop<Vec<String>>,
    #[prop(default)] previous_focus: OptTextProp,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = true)] close_on_backdrop: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_close: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_focus_change: Option<Callback<Option<String>>>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let open_copy = open.into_copy();
    let side_copy = side.into_copy();
    let width_copy = width_px.into_copy();
    let title_copy = title.into_copy();
    let close_copy = close_label.into_copy();
    let close_a11y_copy = close_accessibility_label.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let focusable_copy = focusable_ids.into_copy();
    let prev_focus_copy = previous_focus.into_copy();
    let close_esc_copy = close_on_escape.into_copy();
    let close_bd_copy = close_on_backdrop.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let id_init = untrack(|| id.get()).map(Cow::into_owned);
    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let close_tid_init = untrack(|| close_test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-sheet", tid_init.as_deref());
    let dialog_id = id_init
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&base_id)
        .to_owned();
    let title_id_str = format!("{base_id}-title");
    let scroll_id = format!("{base_id}-scroll");
    let resolved_close_tid = close_tid_init.unwrap_or_else(|| format!("{base_id}-close"));

    let focus_scope = use_focus_scope();
    let cleanup = Rc::new(RefCell::new(TrapCleanupState::default()));
    register_trap_cleanup(Rc::clone(&cleanup), focus_scope);

    let trap = LocalSignal::new(untrack(|| {
        focusable_copy.with(|ids| FocusTrap::from_ids(ids.iter().cloned()))
    }));

    create_effect(move || {
        focusable_copy.with(|ids| {
            let needs_sync = trap.with_untracked(|t| {
                let existing = t.scope().items();
                existing.len() != ids.len()
                    || existing
                        .iter()
                        .zip(ids.iter())
                        .any(|(entry, fid)| entry.disabled || entry.id != *fid)
            });
            if needs_sync {
                trap.with_mut(|t| {
                    t.scope_mut()
                        .set_items(ids.iter().cloned().map(FocusableEntry::new).collect());
                });
            }
        });
    });

    let cleanup_tr = Rc::clone(&cleanup);
    let latch = use_modal_close_latch_with(open_copy, move |is_open| {
        if is_open {
            let prev = untrack(|| prev_focus_copy.get())
                .map(Cow::into_owned)
                .or_else(current_focused_id);
            let initial_focus = trap.with_mut(|t| t.activate(prev.clone()).map(str::to_owned));
            {
                let mut c = cleanup_tr.borrow_mut();
                c.active = true;
                c.previous_focus = prev;
                c.active_focus = initial_focus.clone();
            }
            if let Some(ref fid) = initial_focus {
                notify_focus_scope(fid);
            }
            if let Some(handler) = on_focus_change {
                let _ = handler.try_call(initial_focus);
            }
        } else if trap.with_untracked(|t| t.is_open()) {
            let restored = trap.with_mut(|t| t.deactivate());
            {
                let mut c = cleanup_tr.borrow_mut();
                c.active = false;
                c.previous_focus = None;
                c.active_focus = None;
            }
            if let Some(ref fid) = restored {
                notify_focus_scope(fid);
            }
            if let Some(handler) = on_focus_change {
                let _ = handler.try_call(restored);
            }
        }
    });

    let dismiss = Callback::new(move |()| {
        if !latch.is_open() {
            return;
        }
        let _ = latch.close(on_open_change);
        if let Some(handler) = on_close {
            let _ = handler.try_call(());
        }
    });

    let sheet_show = Show::new(open_copy, move || {
        let dlg_id = dialog_id.clone();
        let b_id = base_id.clone();
        let tid_str = title_id_str.clone();
        let tid_for_aria = title_id_str.clone();
        let sc_id = scroll_id.clone();
        let c_tid = resolved_close_tid.clone();
        let cleanup_key = Rc::clone(&cleanup);
        let children = children.clone();

        let sheet_mod = crate::components::html_tables::html_dialog_mod(move || {
            let theme = use_theme();
            let is_open = open_copy.get();
            let sheet_data = vec![("sheet-side".to_owned(), side_copy.get().as_str().to_owned())];
            let return_focus = prev_focus_copy
                .get()
                .filter(|pf| !pf.is_empty())
                .map(Cow::into_owned);
            (
                is_open,
                OverlaySpec::modal(
                    is_open,
                    close_bd_copy.get(),
                    close_esc_copy.get(),
                    theme.scrim,
                )
                .with_return_focus_id(return_focus),
                sheet_data,
            )
        });

        let header_view = Show::new(
            move || title_copy.get().is_some() || close_copy.get().is_some(),
            move || {
                let tid = tid_str.clone();
                let c_tid = c_tid.clone();
                let title_slot = Show::new(
                    move || title_copy.get().is_some(),
                    move || {
                        let tid = tid.clone();
                        Text(move || title_copy.get().unwrap_or(Cow::Borrowed("")))
                            .debug_id(tid.clone())
                            .test_id(tid)
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .flex_shrink(1.0)
                                    .min_width_px(0.0)
                                    .overflow_wrap(OverflowWrap::BreakWord)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .text_style(TypedTextStyle {
                                        color: theme.text.primary,
                                        font_size: theme.typography.ui.size,
                                        font_weight: 700,
                                        text_align: TextAlign::Left,
                                        opacity: 1.0,
                                    })
                            })
                    },
                )
                .fallback(Node::new);

                let close_slot = Show::new(
                    move || close_copy.get().is_some(),
                    move || {
                        let c_tid = c_tid.clone();
                        crate::components::actions::Pressable::builder()
                            .test_id(c_tid)
                            .accessibility_label(OptTextProp::Derived(Box::new(move || {
                                close_a11y_copy.get().or_else(|| close_copy.get())
                            })))
                            .nv_style(OptProp::Derived(Box::new(move || {
                                let theme = use_theme();
                                Some(with_pressable_states(
                                    TypedStyle::new()
                                        .flex_shrink(0.0)
                                        .min_height_px(theme.scaled_control_px(30.0))
                                        .padding_xy(theme.spacing.sm, theme.spacing.xs)
                                        .justify_content(FlexJustify::Center)
                                        .align_items(FlexAlign::Center)
                                        .surface(TypedSurfaceStyle {
                                            background: theme.surface.subtle,
                                            border_width: 1.0,
                                            border_color: theme.border.default,
                                            border_radius: theme.radius.md,
                                            opacity: 1.0,
                                            box_shadow: None,
                                        }),
                                    &theme,
                                    theme.surface.subtle,
                                    false,
                                ))
                            })))
                            .on_press(dismiss)
                            .children(
                                Text(move || close_copy.get().unwrap_or(Cow::Borrowed(""))).style(
                                    move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .line_height_ratio(theme.typography.label.line_height)
                                            .text_style(TypedTextStyle {
                                                color: theme.text.secondary,
                                                font_size: theme.typography.label.size,
                                                font_weight: 600,
                                                text_align: TextAlign::Center,
                                                opacity: 1.0,
                                            })
                                    },
                                ),
                            )
                            .build()
                    },
                );

                (
                    Node::new()
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_shrink(0.0)
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .justify_content(FlexJustify::SpaceBetween)
                                .align_items(FlexAlign::Center)
                                .gap(theme.spacing.xs)
                                .padding_xy(theme.spacing.lg, theme.spacing.md)
                        })
                        .child(title_slot)
                        .child(close_slot),
                    Separator::builder().build(),
                )
            },
        );

        Node::new()
            .debug_id(dlg_id)
            .test_id(b_id)
            .with(sheet_mod)
            .aria(
                AriaProps::new()
                    .role(AriaRole::Dialog)
                    .label(OptTextProp::Derived(Box::new(move || a11y_copy.get())))
                    .modal(true)
                    .labelled_by(OptTextProp::Derived(Box::new(move || {
                        title_copy.get().map(|_| Cow::Owned(tid_for_aria.clone()))
                    })))
                    .controls(OptTextProp::Derived(Box::new(move || {
                        trap.with(|t| t.active().map(|s| Cow::Owned(s.to_owned())))
                    }))),
            )
            .with(InteractionProps::new().focusable(true).tab_index(-1i16))
            .style(move || {
                let theme = use_theme();
                let w = width_copy.get();
                let clamped_width = if w.is_finite() && w > 0.0 { w } else { 300.0 };
                let base = TypedStyle::new()
                    .position_fixed()
                    .inset_top_px(0.0)
                    .inset_bottom_px(0.0)
                    .width_px(clamped_width)
                    .max_width_pct(88.0)
                    .height_pct(100.0)
                    .flex_col()
                    .z_index(Layer::Modal.z())
                    .surface(TypedSurfaceStyle {
                        background: theme.surface.overlay,
                        border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
                        border_color: theme.border.default,
                        border_radius: 0.0,
                        opacity: 1.0,
                        box_shadow: theme.elevation.modal,
                    });
                (match side_copy.get() {
                    SheetSide::Left => base.inset_left_px(0.0),
                    SheetSide::Right => base.inset_right_px(0.0),
                })
                .merge_opt(nv_style_copy.get().as_ref())
            })
            .on_press(move |cx| cx.stop_propagation())
            .on_custom("close", move |_| {
                let _ = dismiss.try_call(());
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if !latch.is_open() {
                    return;
                }
                let ev = cx.event();
                if ev.key() == "Tab" {
                    let shift = ev.shift();
                    let outcome = trap.with_mut(|t| t.handle_key("Tab", shift));
                    if let FocusTrapAction::FocusChanged(next_id) = outcome {
                        cx.stop_propagation();
                        cleanup_key.borrow_mut().active_focus = Some(next_id.clone());
                        notify_focus_scope(&next_id);
                        if let Some(handler) = on_focus_change {
                            let _ = handler.try_call(Some(next_id));
                        }
                    }
                }
            })
            .child(header_view)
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
                            .flex_col(),
                    )
                    .child(children.call()),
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

#[cfg(all(test, feature = "web-html"))]
mod tests {
    use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_reactive::{LocalSignal, Signal};
    use nativeview_store::Length;
    use nativeview_tables::tables::{
        Accessibility, Layout, Overlay, OverlayFlags, OverlayLayer, Position,
    };
    use nativeview_tables::TestIdExt;
    use nativeview_view::{view, Node, ReactiveSurface, Text};
    use nativeview_web_html_web::register_web_html_systems;

    use super::{Sheet, SheetSide};
    use crate::theme::{AppBrand, Polarity, Theme, ThemeProvider};

    #[test]
    fn sheet_emits_fixed_side_anchored_modal_dialog_and_closes_on_escape() {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            let open = Signal::new(true);
            view! {
                ThemeProvider(theme: Theme::preset(Polarity::Dark, AppBrand::Docs)) {
                    Sheet(
                        open: open,
                        side: SheetSide::Left,
                        width_px: 300.0,
                        title: "Navigation",
                        close_label: "Close",
                        test_id: "test-sheet",
                        on_close: move |()| open.set(false),
                    ) {
                        Text("Drawer content")
                    }
                }
            }
        });
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let sheet_id = surface
            .store()
            .find_by_test_id("test-sheet")
            .expect("sheet mounted");
        let layout = surface
            .store()
            .try_row::<Layout>(sheet_id)
            .expect("layout row");
        assert_eq!(layout.position(), Position::Fixed);
        assert_eq!(layout.inset_top(), Length::points(0.0));
        assert_eq!(layout.inset_bottom(), Length::points(0.0));
        assert_eq!(layout.inset_left(), Length::points(0.0));
        assert!(layout.inset_right().is_auto());
        assert_eq!(layout.width(), Length::points(300.0));
        assert_eq!(layout.max_width(), Length::percent(88.0));
        assert_eq!(layout.height(), Length::percent(100.0));

        let ov = surface
            .store()
            .try_row::<Overlay>(sheet_id)
            .expect("overlay row");
        assert_eq!(ov.layer(), OverlayLayer::Modal);
        assert!(ov.options().contains(OverlayFlags::OPEN));
        assert!(ov.options().contains(OverlayFlags::BACKDROP_SCRIM));

        let mut web = WebBackend::new();
        register_web_html_systems(web.table_registry_mut());
        web.commit(surface.store(), surface.last_changes()).unwrap();
        let ssr = web.render_ssr(surface.store());
        assert!(
            ssr.html.contains("<dialog "),
            "expected semantic <dialog>: {}",
            ssr.html
        );
        assert!(
            ssr.html.contains("closedby=\"any\""),
            "expected closedby=any: {}",
            ssr.html
        );
        assert!(
            ssr.html.contains("data-sheet-side=\"left\""),
            "expected side attr: {}",
            ssr.html
        );
        assert!(
            !ssr.style_css.contains("inset:16px;margin:auto;"),
            "side sheet must not get centered modal fallback"
        );

        let close_btn = surface
            .store()
            .find_by_test_id("test-sheet-close")
            .expect("close button");
        let close_a11y = surface
            .store()
            .try_row::<Accessibility>(close_btn)
            .expect("close a11y");
        assert_eq!(close_a11y.label(), "Close");

        let mut batch = EventBatchBuf::new();
        batch.push_key_down(
            SurfaceId::ROOT,
            sheet_id,
            TimestampUs(1000),
            "Escape",
            "Escape",
            EventFlags::EMPTY,
            27,
        );
        let mut close = EventBatchBuf::new();
        let mut results = Vec::new();
        assert!(headless.scene().dispatch_routing_close_request(
            batch.as_validated(),
            &mut close,
            |ev| {
                let r = nativeview_abi::DispatchResult::new(
                    surface.dispatch_events(ev),
                    surface.take_close_request(),
                );
                results.push(r);
                r
            },
        ));
        assert!(
            results[0].is_close_request(),
            "unconsumed Escape is a close request"
        );
        assert_eq!(results.len(), 2, "the open sheet owns the close request");
        surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert!(surface.store().find_by_test_id("test-sheet").is_none());
    }

    #[test]
    fn sheet_close_button_supports_custom_a11y_label_and_enter_keydown() {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            let open = Signal::new(true);
            view! {
                ThemeProvider(theme: Theme::preset(Polarity::Dark, AppBrand::Docs)) {
                    Sheet(
                        open: open,
                        side: SheetSide::Right,
                        close_label: "×",
                        close_accessibility_label: "Dismiss navigation drawer",
                        test_id: "right-sheet",
                        on_close: move |()| open.set(false),
                    ) {
                        Text("Right drawer")
                    }
                }
            }
        });
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let close_btn = surface
            .store()
            .find_by_test_id("right-sheet-close")
            .expect("close btn");
        let close_a11y = surface
            .store()
            .try_row::<Accessibility>(close_btn)
            .expect("close a11y");
        assert_eq!(close_a11y.label(), "Dismiss navigation drawer");

        let mut batch = EventBatchBuf::new();
        batch.push_key_down(
            SurfaceId::ROOT,
            close_btn,
            TimestampUs(2000),
            "Enter",
            "Enter",
            EventFlags::EMPTY,
            13,
        );
        assert!(surface.dispatch_events(batch.as_validated()));
        surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert!(surface.store().find_by_test_id("right-sheet").is_none());
    }

    #[test]
    fn dialog_keep_mounted_clearing_previous_focus_clears_overlay_return_focus_id() {
        use crate::components::overlays::Dialog;
        use nativeview_web_html::HtmlDataAttrs;

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            let prev = LocalSignal::new(Some("trigger-btn".to_owned()));
            let clear_btn = Node::new()
                .test_id("clear-prev")
                .on_press(move |_| prev.set(None))
                .child(Text("Clear"));
            view! {
                ThemeProvider(theme: Theme::preset(Polarity::Dark, AppBrand::Docs)) {
                    {clear_btn}
                    Dialog(
                        open: true,
                        keep_mounted: true,
                        previous_focus: prev.read_only(),
                        test_id: "km-dialog",
                    ) {
                        "Body"
                    }
                }
            }
        });
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let dlg = surface
            .store()
            .find_by_test_id("km-dialog")
            .expect("dialog");
        assert!(
            !surface.store().has::<HtmlDataAttrs>(dlg),
            "Dialog must not attach Web-only HtmlDataAttrs for return focus"
        );
        assert_eq!(
            surface.store().try_row::<Overlay>(dlg).map(|o| o.return_focus_id()),
            Some("trigger-btn"),
        );

        let clear_btn = surface
            .store()
            .find_by_test_id("clear-prev")
            .expect("clear-prev");
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, clear_btn, TimestampUs(100), 1.0, 1.0);
        assert!(surface.dispatch_events(batch.as_validated()));
        surface.commit_to(FrameId(2), &mut headless).unwrap();

        let dlg = surface
            .store()
            .find_by_test_id("km-dialog")
            .expect("dialog still mounted");
        assert_eq!(
            surface.store().try_row::<Overlay>(dlg).map(|o| o.return_focus_id()),
            Some(""),
            "clearing previous_focus on keep_mounted Dialog must clear Overlay::return_focus_id"
        );
    }
}
