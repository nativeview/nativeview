//! Accessible side-anchored slide-over [`Sheet`] (left or right drawer) built on native
//! `<dialog closedby="...">` + `OverlayLayer::Modal` + [`FocusTrap`].

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{create_effect, untrack, Callback, LocalSignal};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Display, ScrollAxes};
use nativeview_view::{
    component, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop,
    ScrollProps, Show, Text, TraitValueScope, View,
};

use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{use_instance_id, InteractionProps};
use crate::components::layout::safe_area::{use_safe_area_insets, SafeAreaEdges, SafeAreaInsets};
use crate::components::layout::Separator;
use crate::components::overlays::close::use_modal_close_latch_with;
use crate::components::overlays::{register_trap_cleanup, TrapCleanupState};
use crate::focus::{
    current_focused_id, notify_focus_scope, use_focus_scope, FocusTrap, FocusTrapAction,
    FocusableEntry,
};
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, SheetRecipe, SheetRecipeProps, SheetSlots,
};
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

/// Visual surface style for [`Sheet`] and [`crate::BottomSheet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SheetVariant {
    /// Standard popover sheet surface (default; automatically upgrades to Liquid Glass when
    /// `Theme::prefers_glass_chrome()` is `true`).
    #[default]
    Surface,
    /// Translucent Liquid Glass sheet (`nv.glass`) over backdrop content.
    Glass,
}

/// Accessible side-anchored modal sheet/drawer (`Left` or `Right`) sharing top-layer `<dialog>`
/// semantics on Web and [`FocusTrap`] + `OverlayLayer::Modal` on Skia/Headless.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Sheet(
    open: Prop<bool>,
    #[prop(default)] side: Prop<SheetSide>,
    #[prop(default)] variant: Prop<SheetVariant>,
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
    #[prop(default = SafeAreaEdges::ALL)] safe_area: Prop<SafeAreaEdges>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_close: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_focus_change: Option<Callback<Option<String>>>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: SheetSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let open_copy = open.into_copy();
    let side_copy = side.into_copy();
    let variant_copy = variant.into_copy();
    let width_copy = width_px.into_copy();
    let title_copy = title.into_copy();
    let close_copy = close_label.into_copy();
    let close_a11y_copy = close_accessibility_label.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let focusable_copy = focusable_ids.into_copy();
    let prev_focus_copy = previous_focus.into_copy();
    let close_esc_copy = close_on_escape.into_copy();
    let close_bd_copy = close_on_backdrop.into_copy();
    let safe_area_copy = safe_area.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let SheetSlots {
        root: slot_root,
        header: slot_header,
        title: slot_title,
        close: slot_close,
        close_label: slot_close_label,
        content: slot_content,
    } = slots;

    let is_glass = move || {
        variant_copy.get() == SheetVariant::Glass
            || (variant_copy.get() == SheetVariant::Surface && use_theme().prefers_glass_chrome())
    };
    let resolve_sheet = move || {
        let props = SheetRecipeProps {
            side: side_copy.get(),
            glass: is_glass(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_sheet(&props)),
            None => SheetRecipe.resolve_slots(&props),
        }
    };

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

        let sh_hdr = slot_header.clone();
        let st_hdr = slot_title.clone();
        let sc_hdr = slot_close.clone();
        let scl_hdr = slot_close_label.clone();
        let header_view = Show::new(
            move || title_copy.get().is_some() || close_copy.get().is_some(),
            move || {
                let tid = tid_str.clone();
                let c_tid = c_tid.clone();
                let sh_inner = sh_hdr.clone();
                let st_inner = st_hdr.clone();
                let sc_inner = sc_hdr.clone();
                let scl_inner = scl_hdr.clone();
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
                                    .class(move || {
                                        resolve_sheet().close_label.merge(scl.clone())
                                    }),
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
        );

        let sr = slot_root.clone();
        let scontent = slot_content.clone();
        let mut root_mods = ModifierList::new();
        root_mods.push(sheet_mod);
        #[cfg(feature = "glass")]
        root_mods.push(nativeview_glass::glass_modifier(move || {
            is_glass().then(|| nativeview_glass::GlassSpec::regular().continuous_corners(true))
        }));
        Node::new()
            .debug_id(dlg_id)
            .test_id(b_id)
            .data_slot("sheet")
            .with(root_mods)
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
            .class(move || {
                merge_slot_and_class(resolve_sheet().root, sr.clone(), class_copy.get())
            })
            .style(move || {
                let w = width_copy.get();
                let clamped_width = if w.is_finite() && w > 0.0 { w } else { 300.0 };
                let side = side_copy.get();
                let active_edges = match side {
                    SheetSide::Left => safe_area_copy.get().without(SafeAreaEdges::RIGHT),
                    SheetSide::Right => safe_area_copy.get().without(SafeAreaEdges::LEFT),
                };
                let safe = use_safe_area_insets().masked(active_edges);
                TypedStyle::new()
                    .width_px(clamped_width)
                    .z_index(Layer::Modal.z())
                    .merge_opt(nv_style_copy.get().as_ref())
                    .add_padding_insets(safe.to_edge_insets())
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
                    .data_slot("sheet-content")
                    .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                    .class(move || resolve_sheet().content.merge(scontent.clone()))
                    .child(TraitValueScope::<SafeAreaInsets, _>::new(
                        move || {
                            let active = match side_copy.get() {
                                SheetSide::Left => {
                                    safe_area_copy.get().without(SafeAreaEdges::RIGHT)
                                }
                                SheetSide::Right => {
                                    safe_area_copy.get().without(SafeAreaEdges::LEFT)
                                }
                            };
                            use_safe_area_insets().consuming(active)
                        },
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

#[cfg(all(test, feature = "web-html"))]
#[path = "sheet_tests.rs"]
mod tests;
