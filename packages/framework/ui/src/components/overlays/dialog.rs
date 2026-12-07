//! Accessible modal [`Dialog`] / [`Modal`] overlay emitting native HTML5 `<dialog closedby="...">`
//! and Invoker Commands on Web while preserving native Skia/Headless [`FocusTrap`]
//! (`Tab`/`Shift+Tab` wrap-around + focus restoration) and backdrop scrim dismissal.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_interop::traits::{use_trait, SizeClass};
use nativeview_reactive::{create_effect, untrack, Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Display, Overflow, OverflowWrap, TextAlign};
use nativeview_view::{
    component, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop,
    Show, Text, View,
};

use super::{register_trap_cleanup, TrapCleanupState};
use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{use_instance_id, with_pressable_states, InteractionProps};
use crate::components::overlays::close::use_modal_close_latch_with;
use crate::focus::{
    current_focused_id, notify_focus_scope, use_focus_scope, FocusTrap, FocusTrapAction,
    FocusableEntry,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Layer};

/// Accessible modal dialog emitting native HTML5 `<dialog closedby="...">` + Invoker Commands
/// on Web while preserving native Skia/Headless [`FocusTrap`] (`Tab`/`Shift+Tab` wrap-around +
/// focus restoration) and backdrop scrim dismissal.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Dialog(
    open: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] title: OptTextProp,
    #[prop(default)] description: OptTextProp,
    #[prop(default)] trigger_label: OptTextProp,
    #[prop(default)] close_label: OptTextProp,
    #[prop(default = false)] keep_mounted: bool,
    #[prop(default)] focusable_ids: Prop<Vec<String>>,
    #[prop(default)] previous_focus: OptTextProp,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = true)] close_on_backdrop: Prop<bool>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_close: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_focus_change: Option<Callback<Option<String>>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let open_copy = open.into_copy();
    let title_copy = title.into_copy();
    let desc_copy = description.into_copy();
    let trigger_copy = trigger_label.into_copy();
    let close_copy = close_label.into_copy();
    let focusable_copy = focusable_ids.into_copy();
    let prev_focus_copy = previous_focus.into_copy();
    let close_esc_copy = close_on_escape.into_copy();
    let close_bd_copy = close_on_backdrop.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let id_init = untrack(|| id.get()).map(Cow::into_owned);
    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-dialog", tid_init.as_deref());
    let dialog_id = id_init
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&base_id)
        .to_owned();
    let trigger_id = format!("{base_id}-trigger");
    let close_btn_id = format!("{base_id}-close");
    let title_id_str = format!("{base_id}-title");
    let desc_id_str = format!("{base_id}-description");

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

    let controlled = on_open_change.is_some();
    let has_invoker = untrack(|| trigger_copy.get()).is_some() || trigger_copy.is_reactive();

    let make_trigger_style = || {
        let theme = use_theme();
        with_pressable_states(
            TypedStyle::new()
                .flex_shrink(0.0)
                .min_width_px(0.0)
                .min_height_px(theme.scaled_control_px(36.0))
                .padding_xy(theme.spacing.md, theme.spacing.sm)
                .justify_content(FlexJustify::Center)
                .align_items(FlexAlign::Center)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.base,
                    border_width: 1.0,
                    border_color: theme.border.default,
                    border_radius: theme.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                }),
            &theme,
            theme.surface.base,
            false,
        )
    };
    let make_trigger_text_style = || {
        let theme = use_theme();
        TypedStyle::new()
            .flex_shrink(1.0)
            .min_width_px(0.0)
            .line_height_ratio(theme.typography.body.line_height)
            .text_style(TypedTextStyle {
                color: theme.text.primary,
                font_size: theme.typography.body.size,
                font_weight: 500,
                text_align: TextAlign::Center,
                opacity: 1.0,
            })
    };

    let dialog_id_for_node = dialog_id.clone();
    let build_dialog_node = move |extra_with: Option<ModifierList>| {
        let dlg_id = dialog_id_for_node.clone();
        let b_id = base_id.clone();
        let tid_str = title_id_str.clone();
        let did_str = desc_id_str.clone();
        let cbtn_id = close_btn_id.clone();
        let cleanup_key = Rc::clone(&cleanup);
        let children = children.clone();

        let dialog_mod = crate::components::html_tables::html_dialog_mod(move || {
            let theme = use_theme();
            let is_open = open_copy.get();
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
                Vec::new(),
            )
        });

        let tid_for_aria = tid_str.clone();
        let did_for_aria = did_str.clone();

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

        let desc_view = Show::new(
            move || desc_copy.get().is_some(),
            move || {
                let did = did_str.clone();
                Text(move || desc_copy.get().unwrap_or(Cow::Borrowed("")))
                    .debug_id(did.clone())
                    .test_id(did)
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .min_width_px(0.0)
                            .overflow_wrap(OverflowWrap::BreakWord)
                            .line_height_ratio(theme.typography.ui.line_height)
                            .text_style(TypedTextStyle {
                                color: theme.text.secondary,
                                font_size: theme.typography.ui.size,
                                font_weight: 400,
                                text_align: TextAlign::Left,
                                opacity: 1.0,
                            })
                    })
            },
        );

        let close_btn_view = Show::new(
            move || close_copy.get().is_some(),
            move || {
                let cbtn = cbtn_id.clone();
                let cinv = crate::components::html_tables::html_invoker_mod(
                    OptTextProp::Static(Some(Cow::Borrowed("button"))),
                    OptTextProp::default(),
                    OptTextProp::default(),
                    OptTextProp::Static((!controlled).then_some(Cow::Borrowed("close"))),
                    OptTextProp::Static((!controlled).then(|| Cow::Owned(dlg_id.clone()))),
                    OptTextProp::default(),
                    OptTextProp::default(),
                );
                crate::components::actions::Pressable::builder()
                    .test_id(cbtn)
                    .with(cinv)
                    .nv_style(OptProp::Derived(Box::new(move || Some(make_trigger_style()))))
                    .on_press(dismiss)
                    .children(
                        Text(move || close_copy.get().unwrap_or(Cow::Borrowed("")))
                            .style(make_trigger_text_style),
                    )
                    .build()
            },
        );

        let mut node = Node::new()
            .debug_id(dialog_id_for_node.clone())
            .test_id(b_id)
            .with(dialog_mod)
            .aria(
                AriaProps::new()
                    .role(AriaRole::Dialog)
                    .label(OptTextProp::Derived(Box::new(move || a11y_copy.get())))
                    .modal(true)
                    .labelled_by(OptTextProp::Derived(Box::new(move || {
                        title_copy.get().map(|_| Cow::Owned(tid_for_aria.clone()))
                    })))
                    .described_by(OptTextProp::Derived(Box::new(move || {
                        desc_copy.get().map(|_| Cow::Owned(did_for_aria.clone()))
                    })))
                    .controls(OptTextProp::Derived(Box::new(move || {
                        trap.with(|t| t.active().map(|s| Cow::Owned(s.to_owned())))
                    }))),
            )
            .with(InteractionProps::new().focusable(true).tab_index(-1i16))
            .style(move || {
                let theme = use_theme();
                let is_compact = matches!(use_trait::<SizeClass>(), SizeClass::Compact);
                let panel = TypedStyle::new()
                    .flex_col()
                    .max_width_px(520.0)
                    .max_height_pct(90.0)
                    .overflow_y(Overflow::Auto)
                    .overflow_wrap(OverflowWrap::BreakWord)
                    .padding(theme.spacing.xl)
                    .gap(theme.spacing.md)
                    .z_index(Layer::Modal.z() + 1)
                    .surface(TypedSurfaceStyle {
                        background: theme.surface.overlay,
                        border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
                        border_color: theme.border.default,
                        border_radius: theme.radius.lg,
                        opacity: 1.0,
                        box_shadow: theme.elevation.overlay,
                    });
                (if is_compact {
                    panel.min_width_px(0.0).width_pct(92.0)
                } else {
                    panel.min_width_px(260.0)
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
            .child(title_view)
            .child(desc_view)
            .child(children.call())
            .child(close_btn_view);
        if let Some(m) = extra_with {
            node = node.with(m);
        }
        node
    };

    if has_invoker || keep_mounted {
        let trig_view = Show::new(
            move || trigger_copy.get().is_some(),
            move || {
                let tid = trigger_id.clone();
                let tinv = crate::components::html_tables::html_invoker_mod(
                    OptTextProp::Static(Some(Cow::Borrowed("button"))),
                    OptTextProp::default(),
                    OptTextProp::default(),
                    OptTextProp::Static((!controlled).then_some(Cow::Borrowed("show-modal"))),
                    OptTextProp::Static((!controlled).then(|| Cow::Owned(dialog_id.clone()))),
                    OptTextProp::default(),
                    OptTextProp::default(),
                );
                let mut pb = crate::components::actions::Pressable::builder()
                    .id(tid.clone())
                    .test_id(tid)
                    .with(tinv)
                    .nv_style(OptProp::Derived(Box::new(move || Some(make_trigger_style()))))
                    .children(
                        Text(move || trigger_copy.get().unwrap_or(Cow::Borrowed("")))
                            .style(make_trigger_text_style),
                    );
                if let Some(handler) = on_open_change {
                    pb = pb.on_press(move |()| {
                        let _ = handler.try_call(true);
                    });
                }
                pb.build()
            },
        );
        let dlg = build_dialog_node(Some(with));
        AnyView::new(Node::new().child(trig_view).child(dlg))
    } else if with.is_empty() {
        // Zero in-flow backdrop wrapper: mount directly into region when `open` is true.
        AnyView::new(Show::new(open_copy, move || build_dialog_node(None)))
    } else {
        // Keep caller `with` modifiers on a non-unmounting `display: contents` host so repeated
        // open -> close -> open cycles preserve every modifier with zero extra layout boxes.
        AnyView::new(
            Node::new()
                .style(TypedStyle::new().display(Display::Contents))
                .with(with)
                .child(Show::new(open_copy, move || build_dialog_node(None))),
        )
    }
}

/// Alias for [`Dialog`] supporting modal dialog ergonomics (`Modal(open: ...)`).
pub use Dialog as Modal;
