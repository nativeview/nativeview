//! Accessible themed text [`Input`] with optional label, helper/error text (`aria-describedby`),
//! `secure`, `multiline`, `read_only`, `disabled`, and explicit focus/error ring styling.

use std::borrow::Cow;

use nativeview_reactive::{untrack, Callback};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, TextAlign};
use nativeview_view::{
    component, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp,
    View,
};

use crate::components::inputs::text::{AutofillHint, InputMode, TextInput, TextInputSpans};
use crate::components::interactive::{use_instance_id, with_input_states};
use crate::components::roles::{error_indicator, error_text};
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
    TooltipTriggerContext,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

/// Accessible text input with optional label, helper/error text (`aria-describedby`),
/// `secure`, `multiline`, `read_only`, `disabled`, and explicit focus/error ring styling.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Input(
    #[prop(default)] value: TextProp,
    #[prop(default = 0)] value_gen: Prop<u32>,
    #[prop(default)] spans: OptProp<TextInputSpans>,
    #[prop(default)] name: OptTextProp,
    #[prop(default)] input_type: OptTextProp,
    #[prop(default = false)] required: Prop<bool>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_submit: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_blur: Option<Callback<()>>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default)] helper_text: OptTextProp,
    #[prop(default)] error: OptTextProp,
    #[prop(default = false)] secure: Prop<bool>,
    #[prop(default = false)] multiline: Prop<bool>,
    #[prop(default = false)] read_only: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] autocomplete: OptProp<AutofillHint>,
    #[prop(default)] input_mode: OptProp<InputMode>,
    #[prop(default)] max_length: OptProp<u16>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] accessibility_role: OptProp<AriaRole>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();

    let id_copy = id.into_copy();
    let tid_copy = test_id.into_copy();
    let id_init = untrack(|| id_copy.get()).map(Cow::into_owned);
    let tid_init = untrack(|| tid_copy.get()).map(Cow::into_owned);
    let base_id = use_instance_id(
        "nv-input",
        id_init
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(tid_init.as_deref()),
    );
    let label_id_str = format!("{base_id}-label");
    let error_id_str = format!("{base_id}-error");
    let helper_id_str = format!("{base_id}-helper");

    let label_copy = label.into_copy();
    let helper_copy = helper_text.into_copy();
    let error_copy = error.into_copy();
    let multiline_copy = multiline.into_copy();
    let read_only_copy = read_only.into_copy();
    let disabled_copy = disabled.into_copy();
    let a11y_label_copy = accessibility_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let label_id_for_aria = label_id_str.clone();
    let error_id_for_aria = error_id_str.clone();
    let helper_id_for_aria = helper_id_str.clone();

    let aria_labelledby = OptTextProp::Derived(Box::new(move || {
        label_copy
            .get()
            .map(|_| Cow::Owned(label_id_for_aria.clone()))
    }));
    let merged_described_by = OptTextProp::Derived(Box::new(move || {
        let own = if error_copy.get().is_some() {
            Some(error_id_for_aria.clone())
        } else if helper_copy.get().is_some() {
            Some(helper_id_for_aria.clone())
        } else {
            None
        };
        merge_aria_describedby(own, tip_ctx).map(Cow::Owned)
    }));

    let a11y_label_prop = OptTextProp::Derived(Box::new(move || {
        a11y_label_copy.get().or_else(|| label_copy.get())
    }));

    let mut ti = TextInput::builder()
        .id(OptTextProp::Derived(Box::new(move || id_copy.get())))
        .test_id(OptTextProp::Derived(Box::new(move || tid_copy.get())))
        .with(crate::components::html_tables::html_form_control_name_mod(
            name,
        ))
        .input_type(input_type)
        .required(required)
        .value(value)
        .value_gen(value_gen)
        .spans(spans)
        .placeholder(placeholder)
        .multiline(multiline_copy)
        .secure(secure)
        .read_only(read_only_copy)
        .disabled(disabled_copy)
        .autocomplete(autocomplete)
        .input_mode(input_mode)
        .max_length(max_length)
        .tab_index(move || Some(if disabled_copy.get() { -1i16 } else { 0i16 }))
        .accessibility_role(accessibility_role)
        .accessibility_label(a11y_label_prop)
        .aria_labelledby(aria_labelledby)
        .aria_describedby(merged_described_by)
        .aria_invalid(move || error_copy.get().is_some())
        .nv_style(move || {
            let theme = use_theme();
            let has_error = error_copy.get().is_some();
            let dis = disabled_copy.get();
            let ro = read_only_copy.get();
            let ml = multiline_copy.get();
            let border_width = if theme.is_high_contrast() { 2.0 } else { 1.0 };
            let border_color = if has_error {
                error_indicator(&theme)
            } else {
                theme.border.strong
            };
            let field_bg = if dis || ro {
                theme.surface.subtle
            } else {
                theme.surface.base
            };
            let input_min_h = theme.scaled_control_px(if ml { 88.0 } else { 38.0 });
            apply_tooltip_disabled_pointer_events(
                with_input_states(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .min_height_px(input_min_h)
                        .padding_xy(theme.spacing.md, theme.spacing.sm)
                        .line_height_ratio(theme.typography.body.line_height)
                        .surface(TypedSurfaceStyle {
                            background: field_bg,
                            border_width,
                            border_color,
                            border_radius: theme.radius.md,
                            opacity: if dis { 0.55 } else { 1.0 },
                            box_shadow: None,
                        })
                        .text_style(TypedTextStyle {
                            color: theme.text.primary,
                            font_size: theme.typography.body.size,
                            font_weight: 400,
                            text_align: TextAlign::Left,
                            opacity: if dis { 0.55 } else { 1.0 },
                        }),
                    &theme,
                    field_bg,
                    has_error,
                    dis,
                ),
                dis,
                tip_ctx,
            )
        })
        .on_focus(move |()| {
            TooltipTriggerContext::notify_focus(tip_ctx, untrack(|| disabled_copy.get()))
        })
        .on_blur(move |()| {
            TooltipTriggerContext::notify_blur(tip_ctx);
            if let Some(handler) = on_blur {
                let _ = handler.try_call(());
            }
        });

    if let Some(handler) = on_change {
        ti = ti.on_change(move |next: String| {
            if !untrack(|| disabled_copy.get()) && !untrack(|| read_only_copy.get()) {
                let _ = handler.try_call(next);
            }
        });
    }
    if let Some(handler) = on_submit {
        ti = ti.on_submit(move |next: String| {
            if !untrack(|| disabled_copy.get()) && !untrack(|| read_only_copy.get()) {
                let _ = handler.try_call(next);
            }
        });
    }

    let label_view = Show::new(
        move || label_copy.get().is_some(),
        move || {
            let lid = label_id_str.clone();
            Text(move || label_copy.get().unwrap_or(Cow::Borrowed("")))
                .debug_id(lid.clone())
                .test_id(lid)
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .min_width_px(0.0)
                        .line_height_ratio(theme.typography.ui.line_height)
                        .text_style(TypedTextStyle {
                            color: theme.text.primary,
                            font_size: theme.typography.ui.size,
                            font_weight: 600,
                            text_align: TextAlign::Left,
                            opacity: if disabled_copy.get() { 0.6 } else { 1.0 },
                        })
                })
        },
    );

    let err_view = Show::new(
        move || error_copy.get().is_some(),
        move || {
            let eid = error_id_str.clone();
            Text(move || error_copy.get().unwrap_or(Cow::Borrowed("")))
                .debug_id(eid.clone())
                .test_id(eid)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Alert)
                        .live(AriaLive::Assertive),
                )
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .min_width_px(0.0)
                        .line_height_ratio(theme.typography.caption.line_height)
                        .text_style(TypedTextStyle {
                            color: error_text(&theme),
                            font_size: theme.typography.caption.size,
                            font_weight: 500,
                            text_align: TextAlign::Left,
                            opacity: 1.0,
                        })
                })
        },
    )
    .fallback(move || {
        let hid = helper_id_str.clone();
        Show::new(
            move || helper_copy.get().is_some(),
            move || {
                let hid = hid.clone();
                Text(move || helper_copy.get().unwrap_or(Cow::Borrowed("")))
                    .debug_id(hid.clone())
                    .test_id(hid)
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .min_width_px(0.0)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .text_style(TypedTextStyle {
                                color: theme.text.tertiary,
                                font_size: theme.typography.caption.size,
                                font_weight: 400,
                                text_align: TextAlign::Left,
                                opacity: 1.0,
                            })
                    })
            },
        )
    });

    Node::new()
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.xs)
                .width_pct(100.0)
                .min_width_px(0.0)
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .child(label_view)
        .child(ti.build())
        .child(err_view)
}
