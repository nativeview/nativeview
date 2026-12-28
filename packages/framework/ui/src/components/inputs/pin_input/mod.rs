//! Styled, accessible [`PinInput`] (and [`OtpInput`] alias) composing
//! `nativeview_primitives::pin_input::{Root, Group, Separator, Slot, use_pin_input}` with
//! [`PinInputRecipe`], rolling digit animations, a gliding shared-element focus ring, and
//! verification status feedback (`Idle`, `Verifying`, `Error`, `Success`).

use std::borrow::Cow;

use nativeview_abi::FlexAlign;
use nativeview_primitives::pin_input::{
    Group as PrimitiveGroup, Root as PrimitiveRoot, Separator as PrimitiveSeparator,
    Slot as PrimitiveSlot, use_pin_input,
};
use nativeview_reactive::{Callback, CopyProp, LocalSignal, Memo, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaLive, AriaRole, Overflow};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, View,
    component, use_style_env,
};

use crate::parts::{
    FieldText, PinInputGroupSpec, PinInputSize, PinInputStatus, PinInputVariant,
    TooltipTriggerContext, apply_tooltip_disabled_pointer_events, field_base_id,
    pin_input_digit_cell, pin_input_fade_transition_mod, pin_input_focus_ring,
    pin_input_layout_group, pin_input_success_overlay, pin_input_surface_transition_mod,
    use_tooltip_trigger,
};
use crate::recipes::{
    PinInputRecipe, PinInputRecipeProps, PinInputSlots, RecipeTheme, merge_slot_and_class,
    try_use_recipe_theme,
};
use crate::theme::use_theme;

/// Styled, accessible PIN / one-time-passcode input composing `nativeview_primitives::pin_input`
/// with `Boxes` and `GroupedPills` presentations, rolling digits, a gliding shared-element focus
/// ring, and live verification status feedback.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn PinInput(
    #[prop(default = 6)] length: usize,
    #[prop(default)] groups: PinInputGroupSpec,
    #[prop(default)] variant: PinInputVariant,
    #[prop(default)] size: PinInputSize,
    #[prop(default = true)] numeric_only: bool,
    #[prop(default = false)] mask: bool,
    #[prop(default = '0')] placeholder_char: char,
    #[prop(default = true)] rolling: bool,
    #[prop(default)] value: OptTextProp,
    #[prop(default)] default_value: OptTextProp,
    #[prop(default)] status: Prop<PinInputStatus>,
    #[prop(default = false)] invalid: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = false)] read_only: Prop<bool>,
    #[prop(default = false)] autofocus: Prop<bool>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_complete: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_focus: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_blur: Option<Callback<()>>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] helper_text: OptTextProp,
    #[prop(default)] error: OptTextProp,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: PinInputSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();

    let effective_len = length.max(1);
    let id_copy = id.into_copy();
    let tid_copy = test_id.into_copy();
    let label_copy = label.into_copy();
    let helper_copy = helper_text.into_copy();
    let error_copy = error.into_copy();
    let status_copy = status.into_copy();
    let invalid_copy = invalid.into_copy();
    let disabled_copy = disabled.into_copy();
    let read_only_copy = read_only.into_copy();
    let a11y_label_copy = accessibility_label.into_copy();
    let class_copy = class.into_copy();
    let recipe_theme = try_use_recipe_theme();

    let PinInputSlots {
        root: slot_root,
        label: slot_label,
        groups: slot_groups,
        group: slot_group,
        slot: slot_slot,
        digit: slot_digit,
        placeholder: slot_placeholder,
        separator: slot_separator,
        focus_ring: slot_focus_ring,
        helper: slot_helper,
        error: slot_error,
    } = slots;

    let base_id = field_base_id("nv-pin-input", id_copy, tid_copy);
    let field = FieldText::new(&base_id, label_copy, a11y_label_copy)
        .with_messages(helper_copy, error_copy);

    let is_invalid = move || {
        invalid_copy.get()
            || error_copy.get().is_some()
            || status_copy.get() == PinInputStatus::Error
    };

    let resolve_slots = move || {
        let props = PinInputRecipeProps {
            variant,
            size,
            invalid: is_invalid(),
            success: status_copy.get() == PinInputStatus::Success,
            disabled: disabled_copy.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_pin_input(&props)),
            None => PinInputRecipe.resolve_slots(&props),
        }
    };

    let body_slots = PinInputSlots {
        root: StyleSpec::default(),
        label: StyleSpec::default(),
        groups: slot_groups,
        group: slot_group,
        slot: slot_slot,
        digit: slot_digit,
        placeholder: slot_placeholder,
        separator: slot_separator,
        focus_ring: slot_focus_ring,
        helper: StyleSpec::default(),
        error: StyleSpec::default(),
    };

    let body = PinInputBody::builder()
        .base_id(base_id.clone())
        .tid_prefix(untrack(|| tid_copy.get()).map(Cow::into_owned))
        .length(effective_len)
        .groups(groups)
        .variant(variant)
        .size(size)
        .placeholder_char(placeholder_char)
        .rolling(rolling)
        .status(status_copy)
        .invalid(CopyProp::from_derived(is_invalid))
        .disabled(disabled_copy)
        .recipe_theme(recipe_theme)
        .slots(body_slots)
        .build();

    let mut root_builder = PrimitiveRoot::builder()
        .length(effective_len)
        .numeric_only(numeric_only)
        .mask(mask)
        .disabled(disabled_copy)
        .read_only(read_only_copy)
        .value(value)
        .default_value(default_value)
        .status(status_copy)
        .invalid(Prop::Derived(Box::new(move || {
            invalid_copy.get() || error_copy.get().is_some()
        })))
        .autofocus(autofocus)
        .id(OptTextProp::Derived(Box::new(move || id_copy.get())))
        .test_id(OptTextProp::Derived(Box::new(move || tid_copy.get())))
        .accessibility_label(field.name())
        .aria_labelledby(field.labelled_by())
        .aria_describedby(field.described_by(None, tip_ctx))
        .nv_style(move || {
            Some(apply_tooltip_disabled_pointer_events(
                TypedStyle::new(),
                disabled_copy.get(),
                tip_ctx,
            ))
        })
        .on_focus({
            let target = Some(base_id.clone());
            move |()| {
                TooltipTriggerContext::notify_focus_target(
                    tip_ctx,
                    untrack(|| disabled_copy.get()),
                    target.clone(),
                );
                if let Some(cb) = on_focus {
                    let _ = cb.try_call(());
                }
            }
        })
        .on_blur(move |()| {
            TooltipTriggerContext::notify_blur(tip_ctx);
            if let Some(cb) = on_blur {
                let _ = cb.try_call(());
            }
        })
        .children(AnyView::new(body));

    if let Some(cb) = on_value_change {
        root_builder = root_builder.on_value_change(cb);
    }
    if let Some(cb) = on_complete {
        root_builder = root_builder.on_complete(cb);
    }

    let scoped_root =
        pin_input_layout_group(format!("{base_id}-lg"), AnyView::new(root_builder.build()));

    let label_view = field.label_view(
        "pin-input-label",
        move || resolve_slots().label.merge(slot_label.clone()),
        None,
    );
    let msg_view = field.message_view(
        ["pin-input-error", "pin-input-helper"],
        move || resolve_slots().error.merge(slot_error.clone()),
        move || resolve_slots().helper.merge(slot_helper.clone()),
    );

    let live_status = Node::new()
        .data_slot("pin-input-status")
        .aria(
            AriaProps::new()
                .role(AriaRole::Status)
                .live(AriaLive::Polite),
        )
        .style(
            TypedStyle::new()
                .position_absolute()
                .width_px(1.0)
                .height_px(1.0)
                .opacity(0.0)
                .overflow(Overflow::Hidden)
                .pointer_events_none(),
        )
        .child(Text(move || match status_copy.get() {
            PinInputStatus::Verifying => "Verifying code",
            PinInputStatus::Success => "Code verified",
            PinInputStatus::Idle | PinInputStatus::Error => "",
        }));

    let root_class = Prop::Derived(Box::new(move || {
        merge_slot_and_class(resolve_slots().root, slot_root.clone(), class_copy.get())
    }));

    Node::new()
        .data_slot("pin-input-field")
        .with(with)
        .class(root_class)
        .style_opt(nv_style)
        .child(label_view)
        .child(scoped_root)
        .child(live_status)
        .child(msg_view)
}

/// Idiomatic alias for [`PinInput`] in one-time-passcode verification flows.
pub use PinInput as OtpInput;

#[component]
#[allow(clippy::too_many_arguments)]
fn PinInputBody(
    base_id: String,
    tid_prefix: Option<String>,
    length: usize,
    groups: PinInputGroupSpec,
    variant: PinInputVariant,
    size: PinInputSize,
    placeholder_char: char,
    rolling: bool,
    status: CopyProp<PinInputStatus>,
    invalid: CopyProp<bool>,
    disabled: CopyProp<bool>,
    recipe_theme: Option<LocalSignal<RecipeTheme>>,
    slots: PinInputSlots,
) -> impl View {
    let ctx = use_pin_input();
    let ranges = groups.resolve_ranges(length);
    let ring_layout_id = format!("{base_id}-focus-ring");

    let PinInputSlots {
        groups: slot_groups,
        group: slot_group,
        slot: slot_slot,
        digit: slot_digit,
        placeholder: slot_placeholder,
        separator: slot_separator,
        focus_ring: slot_focus_ring,
        ..
    } = slots;

    let resolve_slots = move || {
        let props = PinInputRecipeProps {
            variant,
            size,
            invalid: invalid.get(),
            success: status.get() == PinInputStatus::Success,
            disabled: disabled.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_pin_input(&props)),
            None => PinInputRecipe.resolve_slots(&props),
        }
    };

    let ring_style_memo = Memo::new(move || {
        let spec = resolve_slots().focus_ring.merge(slot_focus_ring.clone());
        let tv = use_theme().to_theme_values();
        let env = use_style_env();
        spec.resolve(&tv, &env)
    });
    let digit_style_memo = Memo::new(move || {
        let spec = resolve_slots().digit.merge(slot_digit.clone());
        let tv = use_theme().to_theme_values();
        let env = use_style_env();
        spec.resolve(&tv, &env)
    });
    let placeholder_style_memo = Memo::new(move || {
        let spec = resolve_slots().placeholder.merge(slot_placeholder.clone());
        let tv = use_theme().to_theme_values();
        let env = use_style_env();
        spec.resolve(&tv, &env)
    });

    let mut container = Node::new()
        .data_slot("pin-input-groups")
        .class(move || resolve_slots().groups.merge(slot_groups.clone()));

    for (group_idx, &(start, end)) in ranges.iter().enumerate() {
        if variant == PinInputVariant::Boxes && group_idx > 0 && groups != PinInputGroupSpec::None {
            let sep_override = slot_separator.clone();
            let sep_tid = tid_prefix
                .as_ref()
                .map(|p| format!("{p}-separator-{group_idx}"));
            container = container.child(
                PrimitiveSeparator::builder()
                    .test_id(sep_tid)
                    .class(move || resolve_slots().separator.merge(sep_override.clone()))
                    .build(),
            );
        }

        let group_tid = tid_prefix
            .as_ref()
            .map(|p| format!("{p}-group-{group_idx}"));
        let group_override = slot_group.clone();

        match variant {
            PinInputVariant::GroupedPills => {
                let mut slot_row = Node::new()
                    .data_slot("pin-input-group-slots")
                    .with(pin_input_fade_transition_mod(
                        (group_idx as u32).saturating_mul(55),
                    ))
                    .style(move || {
                        let is_success = ctx.is_some_and(|c| c.status() == PinInputStatus::Success);
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(2.0)
                            .opacity(if is_success { 0.0 } else { 1.0 })
                    });

                for i in start..end {
                    let slot_override = slot_slot.clone();
                    let slot_tid = tid_prefix.as_ref().map(|p| format!("{p}-slot-{i}"));
                    let cell = pin_input_digit_cell(
                        i,
                        placeholder_char,
                        rolling,
                        Prop::Signal(digit_style_memo.read_only()),
                        Prop::Signal(placeholder_style_memo.read_only()),
                    );
                    slot_row = slot_row.child(
                        PrimitiveSlot::builder()
                            .index(i)
                            .test_id(slot_tid)
                            .class(move || resolve_slots().slot.merge(slot_override.clone()))
                            .children(cell)
                            .build(),
                    );
                }

                let ring_id = ring_layout_id.clone();
                let focus_ring_view = Show::new(
                    move || {
                        ctx.is_some_and(|c| {
                            c.is_group_active(start, end)
                                && matches!(
                                    c.status(),
                                    PinInputStatus::Idle | PinInputStatus::Error
                                )
                        })
                    },
                    move || {
                        pin_input_focus_ring(
                            ring_id.clone(),
                            Prop::Signal(ring_style_memo.read_only()),
                        )
                    },
                );

                let success_view = Show::new(
                    move || ctx.is_some_and(|c| c.status() == PinInputStatus::Success),
                    move || {
                        let badge_px = match size {
                            PinInputSize::Sm => 24.0,
                            PinInputSize::Md => 28.0,
                            PinInputSize::Lg => 32.0,
                        };
                        let badge_bg_fn = move || use_theme().status.success.solid;
                        pin_input_success_overlay(
                            group_idx,
                            Prop::Derived(Box::new(badge_bg_fn)),
                            Prop::Derived(Box::new(move || use_theme().status.success.on_solid)),
                            Prop::Static(badge_px),
                        )
                    },
                );

                let group_node = PrimitiveGroup::builder()
                    .start(start)
                    .end(end)
                    .test_id(group_tid)
                    .class(move || resolve_slots().group.merge(group_override.clone()))
                    .with(pin_input_surface_transition_mod(
                        (group_idx as u32).saturating_mul(65),
                    ))
                    .nv_style(move || {
                        let theme = use_theme();
                        let st = ctx.map_or(PinInputStatus::Idle, |c| c.status());
                        if st == PinInputStatus::Success {
                            return None;
                        }
                        let active = ctx.is_some_and(|c| c.is_group_active(start, end));
                        if active {
                            let mut st = TypedStyle::new().bg(theme.surface.base);
                            if let Some(shadow) = theme.elevation.raised {
                                st = st.box_shadows([shadow]);
                            }
                            Some(st)
                        } else {
                            None
                        }
                    })
                    .children(AnyView::new((focus_ring_view, slot_row, success_view)))
                    .build();

                container = container.child(group_node);
            }
            PinInputVariant::Boxes => {
                let mut slot_views: Vec<AnyView> = Vec::with_capacity(end.saturating_sub(start));
                for i in start..end {
                    let slot_override = slot_slot.clone();
                    let slot_tid = tid_prefix.as_ref().map(|p| format!("{p}-slot-{i}"));
                    let ring_id = ring_layout_id.clone();

                    let focus_ring_view = Show::new(
                        move || {
                            ctx.is_some_and(|c| {
                                c.focused()
                                    && c.active_index() == i
                                    && matches!(
                                        c.status(),
                                        PinInputStatus::Idle | PinInputStatus::Error
                                    )
                            })
                        },
                        move || {
                            pin_input_focus_ring(
                                ring_id.clone(),
                                Prop::Signal(ring_style_memo.read_only()),
                            )
                        },
                    );

                    let cell = pin_input_digit_cell(
                        i,
                        placeholder_char,
                        rolling,
                        Prop::Signal(digit_style_memo.read_only()),
                        Prop::Signal(placeholder_style_memo.read_only()),
                    );

                    slot_views.push(AnyView::new(
                        PrimitiveSlot::builder()
                            .index(i)
                            .test_id(slot_tid)
                            .class(move || resolve_slots().slot.merge(slot_override.clone()))
                            .with(pin_input_surface_transition_mod(0))
                            .children(AnyView::new((focus_ring_view, cell)))
                            .build(),
                    ));
                }

                container = container.child(
                    PrimitiveGroup::builder()
                        .start(start)
                        .end(end)
                        .test_id(group_tid)
                        .class(move || resolve_slots().group.merge(group_override.clone()))
                        .children(AnyView::new(slot_views))
                        .build(),
                );
            }
        }
    }

    container
}
