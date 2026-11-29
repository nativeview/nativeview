//! Accessible searchable single-select & multi-select [`Combobox`] RSX component backed by
//! [`ComboboxState`] (`role="combobox"`, `aria-expanded`, `aria-activedescendant`,
//! `role="listbox"`, `role="option"`) with top-layer anchored listbox (`popover="auto"` +
//! `OverlayLayer::Popover`).

use dioxus_core::{use_hook, EventHandler};
use dioxus_core_macro::Props;
use dioxus_signals::CopyValue;
use nve_abi::{ColorRgba, FlexAlign, FlexJustify};
use nve_dioxus::prelude::*;
use nve_tables::tables::OverlayLayer;

pub use crate::components::combobox_state::{
    default_combobox_filter, ComboboxAction, ComboboxOption, ComboboxState,
};
use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{use_instance_id, with_input_states, with_pressable_states};
use crate::components::roles::selected_text;
use crate::positioning::{Placement, PositionOptions};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Layer};

/// Accessible searchable single-select & multi-select combobox component with `role="combobox"`,
/// `aria-expanded`, `aria-activedescendant`, `role="listbox"`, and `role="option"`.
#[component]
pub fn Combobox(
    options: Vec<ComboboxOption>,
    #[props(default)] selected: Vec<String>,
    #[props(default)] multi: bool,
    #[props(default)] loading: bool,
    #[props(default)] composing: bool,
    #[props(default)] disabled: bool,
    #[props(default)] label: Option<String>,
    #[props(default)] placeholder: Option<String>,
    #[props(default = String::from("No matching options"))] empty_message: String,
    #[props(default = String::from("Loading..."))] loading_message: String,
    #[props(default)] on_change: Option<EventHandler<Vec<String>>>,
    #[props(default)] on_query_change: Option<EventHandler<String>>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
) -> Element {
    let theme = use_theme();
    let mut last_selected_prop = use_hook(|| CopyValue::new(selected.clone()));
    let mut pointer_down_on_input = use_hook(|| CopyValue::new(false));
    let mut suppress_next_focus_open = use_hook(|| CopyValue::new(false));
    let mut state = use_signal(|| {
        let mut s = ComboboxState::new(options.clone(), multi).with_selected(selected.clone());
        s.set_loading(loading);
        s.set_composing(composing);
        s
    });

    // Synchronize prop updates (options, external `selected`, loading, composing) without render loops.
    {
        let mut s = state.write_unchecked();
        if s.options() != options.as_slice() {
            s.set_options(options.clone());
        }
        if *last_selected_prop.peek() != selected {
            last_selected_prop.set(selected.clone());
            s.set_selected(selected.clone());
        }
        s.set_loading(loading);
        s.set_composing(composing);
    }

    let base_id = use_instance_id("nve-combobox", test_id.as_deref());
    let input_id = format!("{base_id}-input");
    let listbox_id = format!("{base_id}-listbox");
    let label_id = label.as_ref().map(|_| format!("{base_id}-label"));

    let (is_open, query_val, active_desc, selected_vals, is_empty, filtered_opts, active_val) = {
        let s = state.read();
        (
            s.is_open(),
            s.query().to_owned(),
            s.active_option_id(&base_id),
            s.selected().to_vec(),
            s.is_empty(),
            s.filtered_options().into_iter().cloned().collect::<Vec<_>>(),
            s.highlighted_option().map(|o| o.value.clone()),
        )
    };
    let display_value = if !multi && !is_open {
        selected_vals
            .first()
            .and_then(|v| options.iter().find(|o| o.value == *v))
            .map(|o| o.label.clone())
            .unwrap_or_else(|| query_val.clone())
    } else {
        query_val.clone()
    };

    let wrap_style = TypedStyle::new()
        .flex_col()
        .gap(theme.spacing.xs)
        .width_pct(100.0)
        .min_width_px(0.0)
        .merge_opt(nve_style.as_ref());

    let input_bg = if disabled {
        theme.surface.subtle
    } else {
        theme.surface.base
    };
    let input_style = with_input_states(
        TypedStyle::new()
            .width_pct(100.0)
            .min_width_px(0.0)
            .min_height_px(theme.scaled_control_px(38.0))
            .padding_xy(theme.spacing.md, theme.spacing.sm)
            .line_height_ratio(theme.typography.body.line_height)
            .surface(TypedSurfaceStyle {
                background: input_bg,
                border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
                border_color: theme.border.strong,
                border_radius: theme.radius.md,
                opacity: if disabled { 0.55 } else { 1.0 },
                box_shadow: None,
            })
            .text_style(TypedTextStyle {
                color: theme.text.primary,
                font_size: theme.typography.body.size,
                font_weight: 400,
                text_align: TextAlign::Left,
                opacity: if disabled { 0.55 } else { 1.0 },
            }),
        &theme,
        input_bg,
        false,
        disabled,
    );

    let listbox_style = TypedStyle::new()
        .flex_col()
        .min_width_px(180.0)
        .max_width_pct(100.0)
        .max_height_pct(80.0)
        .overflow_y(Overflow::Auto)
        .overflow_wrap(OverflowWrap::BreakWord)
        .padding(theme.spacing.xs)
        .gap(2.0)
        .z_index(Layer::Popover.z())
        .surface(TypedSurfaceStyle {
            background: theme.surface.overlay,
            border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
            border_color: theme.border.default,
            border_radius: theme.radius.md,
            opacity: 1.0,
            box_shadow: theme.elevation.overlay,
        });

    let label_style = TypedStyle::new()
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.ui.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.ui.size,
            font_weight: 600,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

    let muted_style = TypedStyle::new()
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.ui.line_height)
        .padding_xy(theme.spacing.md, theme.spacing.sm)
        .text_style(TypedTextStyle {
            color: theme.text.tertiary,
            font_size: theme.typography.ui.size,
            font_weight: 400,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

    let tags_row_style = TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .gap(theme.spacing.xs)
        .align_items(FlexAlign::Center);

    let tag_style = with_pressable_states(
        TypedStyle::new()
            .flex_row()
            .max_width_pct(100.0)
            .min_width_px(0.0)
            .align_items(FlexAlign::Center)
            .padding_xy(theme.spacing.sm, theme.spacing.xs)
            .surface(TypedSurfaceStyle {
                background: theme.surface.subtle,
                border_width: 1.0,
                border_color: theme.border.default,
                border_radius: theme.radius.full,
                opacity: 1.0,
                box_shadow: None,
            }),
        &theme,
        theme.surface.subtle,
        disabled,
    );

    let tag_text_style = TypedStyle::new()
        .flex_shrink(1.0)
        .min_width_px(0.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .line_height_ratio(theme.typography.caption.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.caption.size,
            font_weight: 500,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

    let rendered_tags: Vec<Element> = if multi {
        selected_vals
            .iter()
            .map(|val| {
                let tag_label = options
                    .iter()
                    .find(|o| o.value == *val)
                    .map(|o| o.label.clone())
                    .unwrap_or_else(|| val.clone());
                let remove_val = val.clone();
                let tag_tid = format!("{base_id}-tag-{val}");
                rsx! {
                    pressable {
                        key: "{val}",
                        test_id: "{tag_tid}",
                        accessibility_role: "button",
                        accessibility_label: format!("Remove {tag_label}"),
                        disabled: disabled,
                        nve_style: tag_style.clone(),
                        onpress: move |_| {
                            if !disabled {
                                let removed = state.write().remove_selected(&remove_val);
                                if removed && let Some(handler) = on_change {
                                    handler.call(state.read().selected().to_vec());
                                }
                            }
                        },
                        text {
                            nve_style: tag_text_style.clone(),
                            "{tag_label} ×"
                        }
                    }
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    let rendered_options: Vec<Element> = filtered_opts
        .into_iter()
        .map(|opt| {
            let is_hl = active_val.as_deref() == Some(opt.value.as_str()) && !opt.disabled;
            let is_sel = selected_vals.iter().any(|v| v == &opt.value);
            let opt_tid = format!("{base_id}-option-{}", opt.value);
            let opt_val = opt.value.clone();
            let opt_label = opt.label.clone();
            let opt_disabled = opt.disabled;
            let opt_bg = if is_hl {
                theme.surface.subtle
            } else {
                ColorRgba::TRANSPARENT
            };

            let opt_style = with_pressable_states(
                TypedStyle::new()
                    .flex_row()
                    .flex_shrink(0.0)
                    .min_width_px(0.0)
                    .min_height_px(theme.scaled_control_px(34.0))
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::Center)
                    .padding_xy(theme.spacing.md, theme.spacing.sm)
                    .surface(TypedSurfaceStyle {
                        background: opt_bg,
                        border_width: if is_hl { 1.0 } else { 0.0 },
                        border_color: if is_hl {
                            theme.border.focus
                        } else {
                            ColorRgba::TRANSPARENT
                        },
                        border_radius: theme.radius.sm,
                        opacity: if opt_disabled { 0.45 } else { 1.0 },
                        box_shadow: None,
                    }),
                &theme,
                opt_bg,
                opt_disabled,
            );

            let opt_text_style = TypedStyle::new()
                .flex_shrink(1.0)
                .min_width_px(0.0)
                .overflow_wrap(OverflowWrap::BreakWord)
                .line_height_ratio(theme.typography.ui.line_height)
                .text_style(TypedTextStyle {
                    color: if is_sel {
                        selected_text(&theme)
                    } else {
                        theme.text.primary
                    },
                    font_size: theme.typography.ui.size,
                    font_weight: if is_sel || is_hl { 600 } else { 400 },
                    text_align: TextAlign::Left,
                    opacity: 1.0,
                });

            let aria_sel = if is_sel { "true" } else { "false" };
            rsx! {
                pressable {
                    key: "{opt_val}",
                    id: "{opt_tid}",
                    test_id: "{opt_tid}",
                    accessibility_role: "option",
                    aria_selected: "{aria_sel}",
                    disabled: opt_disabled,
                    nve_style: opt_style,
                    onpress: move |_| {
                        if !disabled && !opt_disabled {
                            let act = state.write().select_value(&opt_val);
                            if !state.read().is_open() {
                                suppress_next_focus_open.set(true);
                            }
                            if matches!(
                                act,
                                ComboboxAction::Selected(_) | ComboboxAction::Deselected(_)
                            ) && let Some(handler) = on_change
                            {
                                handler.call(state.read().selected().to_vec());
                            }
                        }
                    },
                    text {
                        nve_style: opt_text_style,
                        "{opt_label}"
                    }
                }
            }
        })
        .collect();

    let aria_expanded = if is_open { "true" } else { "false" };
    let aria_multi = if multi { "true" } else { "false" };
    let listbox_table = super::html_tables::html_popover_table(
        "auto".to_owned(),
        is_open,
        OverlaySpec::anchored(
            OverlayLayer::Popover,
            input_id.clone(),
            is_open,
            PositionOptions::new(Placement::BottomStart)
                .with_offset(4.0)
                .with_auto_size(true),
        ),
        Vec::new(),
    );

    rsx! {
        view {
            test_id: "{base_id}",
            nve_style: wrap_style,
            if let Some(ref lbl) = label {
                text {
                    id: label_id.clone(),
                    test_id: label_id.clone(),
                    nve_style: label_style,
                    "{lbl}"
                }
            }
            if !rendered_tags.is_empty() {
                view {
                    test_id: format!("{base_id}-tags"),
                    nve_style: tags_row_style,
                    {rendered_tags.into_iter()}
                }
            }
            textinput {
                id: "{input_id}",
                test_id: "{input_id}",
                value: "{display_value}",
                placeholder: placeholder,
                disabled: disabled,
                tab_index: if disabled { -1 } else { 0 },
                accessibility_role: "combobox",
                aria_expanded: "{aria_expanded}",
                aria_controls: "{listbox_id}",
                aria_autocomplete: "list",
                aria_activedescendant: active_desc,
                aria_labelledby: label_id,
                nve_style: input_style,
                onpointerdown: move |_| {
                    if !disabled {
                        pointer_down_on_input.set(true);
                    }
                },
                onpointerup: move |_| {
                    pointer_down_on_input.set(false);
                },
                onpointercancel: move |_| {
                    pointer_down_on_input.set(false);
                },
                onpress: move |_| {
                    pointer_down_on_input.set(false);
                    suppress_next_focus_open.set(false);
                    if !disabled {
                        state.write().open();
                    }
                },
                onfocus: move |_| {
                    if *suppress_next_focus_open.peek() {
                        suppress_next_focus_open.set(false);
                        return;
                    }
                    if !disabled && !*pointer_down_on_input.peek() {
                        state.write().open();
                    }
                },
                onblur: move |_| {
                    pointer_down_on_input.set(false);
                    suppress_next_focus_open.set(false);
                },
                onchange: move |ev: TextEvent| {
                    pointer_down_on_input.set(false);
                    if !disabled {
                        let next_q = ev.data().value.clone();
                        state.write().set_query(next_q.clone());
                        if let Some(handler) = on_query_change {
                            handler.call(next_q);
                        }
                    }
                },
                onkeydown: move |ev: KeyEvent| {
                    pointer_down_on_input.set(false);
                    if disabled {
                        return;
                    }
                    let act = state.write().handle_key(ev.data().key.as_str());
                    if act != ComboboxAction::None {
                        ev.stop_propagation();
                    }
                    if matches!(
                        act,
                        ComboboxAction::Selected(_)
                            | ComboboxAction::Deselected(_)
                            | ComboboxAction::RemovedLastTag(_)
                    ) && let Some(handler) = on_change
                    {
                        handler.call(state.read().selected().to_vec());
                    }
                },
            }
            if is_open {
                view {
                    id: "{listbox_id}",
                    test_id: "{listbox_id}",
                    nve_table: listbox_table,
                    accessibility_role: "listbox",
                    aria_multiselectable: "{aria_multi}",
                    tab_index: -1,
                    nve_style: listbox_style,
                    onclose: move |_: CustomEvent| {
                        state.write().close();
                    },
                    if loading {
                        text {
                            test_id: format!("{base_id}-loading"),
                            aria_live: "polite",
                            nve_style: muted_style,
                            "{loading_message}"
                        }
                    } else if is_empty {
                        text {
                            test_id: format!("{base_id}-empty"),
                            aria_live: "polite",
                            nve_style: muted_style,
                            "{empty_message}"
                        }
                    } else {
                        {rendered_options.into_iter()}
                    }
                }
            }
        }
    }
}
