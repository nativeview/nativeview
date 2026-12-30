//! Accessible inline direct-manipulation [`InlineEdit`] primitive composed over
//! [`nativeview_primitives::craft::inline_edit`] with zero-shift layout reservation between read
//! and edit states, button ↔ input focus handoff and focus return, Escape cancel, Enter commit,
//! IME composition guard, configurable blur-commit/blur-cancel, and validation error feedback.

pub use nativeview_primitives::craft::inline_edit::{
    InlineEditAction, InlineEditBlurBehavior, InlineEditHandle, InlineEditState, use_inline_edit,
};

#[cfg(feature = "text-input")]
use std::borrow::Cow;
#[cfg(feature = "text-input")]
use std::rc::Rc;

#[cfg(feature = "text-input")]
use nativeview_abi::{ColorRgba, FlexAlign, InteractionEvent};
#[cfg(feature = "text-input")]
use nativeview_primitives::is_ime_composition_event;
#[cfg(feature = "text-input")]
use nativeview_reactive::{
    Callback, LocalSignal, StoredValue, create_effect, create_effect_with_payload_in_scope,
    current_scope_id, untrack,
};
#[cfg(feature = "text-input")]
use nativeview_style::{StyleSpec, TypedStyle, tw};
#[cfg(feature = "text-input")]
use nativeview_tables::tables::{AriaLive, AriaRole, CursorKind, TextAlign};
#[cfg(feature = "text-input")]
use nativeview_view::{
    AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp, View,
    component, use_node_ref, with_mount_cx,
};

#[cfg(feature = "text-input")]
use crate::components::inputs::text::NativeTextInput;
#[cfg(feature = "text-input")]
use crate::parts::{InteractionProps, request_host_focus, use_instance_id};
#[cfg(feature = "text-input")]
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
#[cfg(feature = "text-input")]
use crate::theme::use_theme;

/// Accessible click/tap-to-edit inline text primitive with zero layout shift between read and
/// edit states, button → input focus handoff and return focus on commit/cancel, Escape cancel,
/// Enter commit, IME composition guard, configurable blur behavior, and inline validation feedback.
#[cfg(feature = "text-input")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn InlineEdit(
    /// Current committed value (reactive for controlled mode, static for initial value).
    value: TextProp,
    /// Optional external [`InlineEditHandle`] for imperative inspection/control.
    #[prop(optional)]
    handle: Option<InlineEditHandle>,
    /// Placeholder shown when the committed value is empty.
    #[prop(default = "Click to edit")]
    placeholder: TextProp,
    /// Policy when focus leaves the active inline input (`Commit` default, or `Cancel`).
    #[prop(default)]
    blur_behavior: Prop<InlineEditBlurBehavior>,
    /// Disables entering edit mode.
    #[prop(default = false)]
    disabled: Prop<bool>,
    /// Requires a double-click/double-tap on pointer press to enter edit mode (keyboard `Enter` /
    /// `Space` / `F2` remains single-action for accessibility).
    #[prop(default = false)]
    activate_on_double_click: Prop<bool>,
    /// Optional validation callback returning `Ok(())` to commit or `Err(message)` to reject.
    #[prop(optional, strip_option, into)]
    on_validate: Option<Callback<String, Result<(), String>>>,
    /// Fired with the committed value when an edit commits.
    #[prop(optional, strip_option, into)]
    on_commit: Option<Callback<String>>,
    /// Fired when an active edit is cancelled.
    #[prop(optional, strip_option, into)]
    on_cancel: Option<Callback<()>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default = "Edit value")] accessibility_label: TextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let value_copy = value.into_copy();
    let placeholder_copy = placeholder.into_copy();
    let blur_copy = blur_behavior.into_copy();
    let disabled_copy = disabled.into_copy();
    let dbl_click_copy = activate_on_double_click.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let edit_handle = handle.unwrap_or_else(|| {
        InlineEditHandle::new(
            InlineEditState::new(untrack(|| value_copy.get()).into_owned())
                .with_blur_behavior(untrack(|| blur_copy.get())),
        )
    });

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-inline-edit", tid_init.as_deref());
    let read_id = format!("{base_id}-read");
    let input_id = format!("{base_id}-input");
    let error_id = format!("{base_id}-error");

    let read_ref = use_node_ref();
    let input_ref = use_node_ref();
    let focus_read_seq = LocalSignal::new(0u32);
    let focus_input_seq = LocalSignal::new(0u32);
    let last_focus_seqs = StoredValue::new((0u32, 0u32));
    let keydown_committed = StoredValue::new(false);

    let is_editing = Prop::Derived(Box::new(move || edit_handle.is_editing())).into_copy();
    let has_error = Prop::Derived(Box::new(move || {
        edit_handle.with(|s| s.error().is_some()).unwrap_or(false)
    }))
    .into_copy();

    // Synchronize external controlled value and blur behavior.
    create_effect(move || {
        let next = value_copy.get();
        let blur_pol = blur_copy.get();
        let _ = edit_handle.write(|s| {
            s.sync_value(next.as_ref());
            s.set_blur_behavior(blur_pol);
        });
    });

    // Request focus handoff between read button and edit input once the target node mounts live.
    // Subscribing to `is_editing` ensures `last_focus_seqs` is committed ONLY after `Show` swaps
    // branches and `target_ref.get()` yields a live node in `NodeStore`.
    let scope = current_scope_id();
    create_effect_with_payload_in_scope(scope, move |payload| {
        let editing_now = is_editing.get();
        let pair = (
            focus_read_seq.try_with(|v| *v).unwrap_or(0),
            focus_input_seq.try_with(|v| *v).unwrap_or(0),
        );
        let prev = last_focus_seqs.try_with(|v| *v).unwrap_or((0, 0));
        if pair == prev {
            return;
        }
        let want_input = pair.1 != prev.1;
        if want_input != editing_now {
            return;
        }
        let target_ref = if want_input { input_ref } else { read_ref };
        let Some(node) = target_ref.get() else {
            return;
        };
        let mut applied = false;
        let _ = with_mount_cx(payload, |cx| {
            if cx.tx.store().is_live(node) {
                request_host_focus(&mut cx.tx, node);
                applied = true;
            }
        });
        if applied {
            let _ = last_focus_seqs.try_set(pair);
        }
    });

    let validate_fn = move |draft: &str| -> Result<(), String> {
        if let Some(cb) = on_validate {
            cb.try_call(draft.to_owned()).unwrap_or(Ok(()))
        } else {
            Ok(())
        }
    };

    let settle_action = move |action: InlineEditAction, restore_focus: bool| match action {
        InlineEditAction::Started => {
            let _ = keydown_committed.try_set(false);
            let _ = focus_input_seq.try_write(|n| *n = n.wrapping_add(1).max(1));
        }
        InlineEditAction::Committed => {
            if let Some(cb) = on_commit {
                let _ = cb.try_call(untrack(|| edit_handle.value()));
            }
            if restore_focus {
                let _ = focus_read_seq.try_write(|n| *n = n.wrapping_add(1).max(1));
            }
        }
        InlineEditAction::Cancelled => {
            if let Some(cb) = on_cancel {
                let _ = cb.try_call(());
            }
            if restore_focus {
                let _ = focus_read_seq.try_write(|n| *n = n.wrapping_add(1).max(1));
            }
        }
        InlineEditAction::None | InlineEditAction::Rejected => {}
    };

    // Shared zero-shift box geometry for both read and edit surfaces (identical padding, 1px
    // border width, min-height, and typography metrics so toggling causes 0.0 px layout reflow).
    let read_id_view = read_id.clone();
    let input_id_view = input_id.clone();
    let error_id_aria = error_id.clone();
    let error_id_node = error_id.clone();

    let field_view = Show::new(is_editing, move || {
        let iid = input_id_view.clone();
        let eid = error_id_aria.clone();
        let mut input_mods = ModifierList::new();
        input_mods.push(input_ref);
        NativeTextInput::builder()
            .id(iid.clone())
            .test_id(iid)
            .data_slot("inline-edit-input")
            .value(TextProp::Derived(Box::new(move || {
                Cow::Owned(edit_handle.draft())
            })))
            .placeholder(OptTextProp::Derived(Box::new(move || {
                Some(placeholder_copy.get())
            })))
            .autofocus(true)
            .disabled(disabled_copy)
            .accessibility_label(OptTextProp::Derived(Box::new(move || {
                Some(a11y_copy.get())
            })))
            .aria_invalid(has_error)
            .aria_describedby(OptTextProp::Derived(Box::new(move || {
                has_error.get().then(|| Cow::Owned(eid.clone()))
            })))
            .with(input_mods)
            .nv_style(OptProp::Derived(Box::new(move || {
                let theme = use_theme();
                let invalid = has_error.get();
                Some(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .min_height_px(theme.scaled_control_px(32.0))
                        .padding_xy(theme.spacing.sm, theme.spacing.xs)
                        .line_height_ratio(theme.typography.ui.line_height)
                        .surface(TypedSurfaceStyle {
                            background: theme.surface.base,
                            border_width: 1.0,
                            border_color: if invalid {
                                theme.status.danger.text
                            } else {
                                theme.border.focus
                            },
                            border_radius: theme.radius.sm,
                            opacity: 1.0,
                            box_shadow: None,
                        })
                        .text_style(TypedTextStyle {
                            color: theme.text.primary,
                            font_size: theme.typography.ui.size,
                            font_weight: 500,
                            text_align: TextAlign::Start,
                            opacity: 1.0,
                        }),
                )
            })))
            .on_composition_start(move |_: String| {
                let _ = edit_handle.write(|s| s.set_composing(true));
            })
            .on_composition_end(move |_: String| {
                // CompositionEnd carries only the composing/committed slice (or "" on cancel);
                // never overwrite `draft` with the slice — paired `Change` carries full text.
                let _ = edit_handle.write(|s| s.set_composing(false));
            })
            .on_change(move |next: String| {
                let _ = keydown_committed.try_set(false);
                let _ = edit_handle.write(|s| s.set_draft(next));
            })
            .on_submit(move |_: String| {
                if keydown_committed.try_with(|v| *v).unwrap_or(false) {
                    let _ = keydown_committed.try_set(false);
                    return;
                }
                let action = untrack(|| edit_handle.commit_with(validate_fn));
                settle_action(action, true);
            })
            .on_blur(move |()| {
                let _ = keydown_committed.try_set(false);
                let action = untrack(|| {
                    edit_handle
                        .write(|s| s.handle_blur_with(validate_fn))
                        .unwrap_or(InlineEditAction::None)
                });
                settle_action(action, false);
            })
            .on_key_down(Rc::new(move |cx| {
                let ev = cx.event();
                let composing = is_ime_composition_event(ev);
                let is_enter = ev.key() == "Enter";
                let action = untrack(|| {
                    edit_handle
                        .write(|s| s.handle_key_with(ev.key(), composing, validate_fn))
                        .unwrap_or(InlineEditAction::None)
                });
                if action != InlineEditAction::None {
                    if is_enter {
                        let _ = keydown_committed.try_set(true);
                        cx.prevent_default();
                    }
                    cx.stop_propagation();
                    settle_action(action, true);
                }
            }))
            .build()
    })
    .fallback(move || {
        let rid = read_id_view.clone();
        Node::new()
            .node_ref(read_ref)
            .debug_id(rid.clone())
            .test_id(rid)
            .data_slot("inline-edit-trigger")
            .aria(
                AriaProps::new()
                    .role(AriaRole::Button)
                    .label(OptTextProp::Derived(Box::new(move || {
                        let name = a11y_copy.get();
                        let value = edit_handle.value();
                        Some(if value.is_empty() {
                            name
                        } else {
                            Cow::Owned(format!("{name}, {value}"))
                        })
                    }))),
            )
            .with(
                InteractionProps::new()
                    .disabled(disabled_copy)
                    .focusable(move || !disabled_copy.get())
                    .tab_index(move || Some(if disabled_copy.get() { -1i16 } else { 0i16 })),
            )
            .style(move || {
                let theme = use_theme();
                let dis = disabled_copy.get();
                TypedStyle::row()
                    .align_items(FlexAlign::Center)
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .min_height_px(theme.scaled_control_px(32.0))
                    .padding_xy(theme.spacing.sm, theme.spacing.xs)
                    .cursor(if dis {
                        CursorKind::NotAllowed
                    } else {
                        CursorKind::Text
                    })
                    .surface(TypedSurfaceStyle {
                        background: ColorRgba::TRANSPARENT,
                        border_width: 1.0,
                        border_color: ColorRgba::TRANSPARENT,
                        border_radius: theme.radius.sm,
                        opacity: if dis { 0.55 } else { 1.0 },
                        box_shadow: None,
                    })
            })
            .on_press(move |cx| {
                if untrack(|| disabled_copy.get()) {
                    return;
                }
                if untrack(|| dbl_click_copy.get()) && cx.event().click_count() < 2 {
                    return;
                }
                let action = edit_handle.begin_edit();
                settle_action(action, false);
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if untrack(|| disabled_copy.get()) {
                    return;
                }
                let ev = cx.event();
                let composing = is_ime_composition_event(ev);
                let action = untrack(|| {
                    edit_handle
                        .write(|s| s.handle_key_with(ev.key(), composing, validate_fn))
                        .unwrap_or(InlineEditAction::None)
                });
                if action == InlineEditAction::Started {
                    cx.stop_propagation();
                    settle_action(action, false);
                }
            })
            .child(
                Text(move || {
                    let cur = edit_handle.value();
                    if cur.is_empty() {
                        placeholder_copy.get()
                    } else {
                        Cow::Owned(cur)
                    }
                })
                .data_slot("inline-edit-value")
                .style(move || {
                    let theme = use_theme();
                    let empty = edit_handle.with(|s| s.value().is_empty()).unwrap_or(true);
                    TypedStyle::new()
                        .min_width_px(0.0)
                        .line_height_ratio(theme.typography.ui.line_height)
                        .text_style(TypedTextStyle {
                            color: if empty {
                                theme.text.tertiary
                            } else {
                                theme.text.primary
                            },
                            font_size: theme.typography.ui.size,
                            font_weight: 500,
                            text_align: TextAlign::Start,
                            opacity: 1.0,
                        })
                }),
            )
    });

    let error_view = Show::new(has_error, move || {
        let eid = error_id_node.clone();
        Text(move || {
            edit_handle
                .with(|s| s.error().map(ToOwned::to_owned))
                .flatten()
                .unwrap_or_default()
        })
        .debug_id(eid.clone())
        .test_id(eid)
        .data_slot("inline-edit-error")
        .aria(
            AriaProps::new()
                .role(AriaRole::Alert)
                .live(AriaLive::Polite),
        )
        .class(tw!("text-xs font-medium text-destructive-text"))
    });

    Node::new()
        .test_id(base_id)
        .data_slot("inline-edit")
        .class(move || tw!("flex flex-col gap-1 w-full min-w-0").merge(class_copy.get()))
        .style_opt(nv_style_copy)
        .with(with)
        .child(field_view)
        .child(error_view)
}
