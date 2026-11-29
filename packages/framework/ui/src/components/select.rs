//! Accessible single-select [`Select`]: the APG select-only combobox (`role="combobox"`,
//! `aria-haspopup="listbox"`, `aria-expanded`, `aria-controls` while open,
//! `aria-activedescendant`) over an `OverlayLayer::Popover` listbox whose options keep focus on
//! the combobox (`keep_focus_on_press`), Unicode typeahead, and a native form field.
//!
//! The parent's `value` prop is the single source of truth for the displayed value; the
//! component owns only the transient popup state ([`SelectState`]). Key handling reads the props
//! through `CopyValue`s and allocates only when a different option is committed.

use dioxus_core::{use_hook, EventHandler};
use dioxus_core_macro::Props;
use dioxus_signals::CopyValue;
use nve_abi::{FlexAlign, FlexJustify};
use nve_dioxus::prelude::*;

use crate::components::control_chrome::{control_desc_style, control_label_style, join_describedby};
use crate::components::form_view::{use_choice_form_value, HiddenInput};
use crate::components::interactive::{monotonic_now_ms, use_instance_id, with_pressable_states};
use crate::components::listbox::{
    listbox_option_style, listbox_option_text_style, listbox_popover_style, listbox_popover_table,
    ListOption,
};
use crate::components::roles::select_colors;
use crate::components::select_state::{enabled_index_of, SelectAction, SelectState};
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
    TooltipTriggerContext,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Theme};

/// Latest props the event handlers read without cloning them per event.
#[derive(Clone, Copy)]
struct LiveProps {
    options: CopyValue<Vec<ListOption>>,
    value: CopyValue<Option<String>>,
}

impl LiveProps {
    fn sync(&mut self, options: &[ListOption], value: Option<&str>) {
        if self.options.peek().as_slice() != options {
            self.options.set(options.to_vec());
        }
        if self.value.peek().as_deref() != value {
            self.value.set(value.map(str::to_owned));
        }
    }

    /// Calls `on_change` with option `idx` unless it is already the selected value.
    fn commit(&self, idx: usize, on_change: Option<EventHandler<String>>) {
        let options = self.options.peek();
        let Some(opt) = options.get(idx) else { return };
        if self.value.peek().as_deref() != Some(opt.value.as_str())
            && let Some(handler) = on_change
        {
            handler.call(opt.value.clone());
        }
    }
}

fn chevron_style(theme: &Theme) -> TypedStyle {
    TypedStyle::new()
        .flex_shrink(0.0)
        .line_height_ratio(1.0)
        .text_style(TypedTextStyle {
            color: theme.text.secondary,
            font_size: theme.typography.ui.size,
            font_weight: 600,
            text_align: TextAlign::Center,
            opacity: 1.0,
        })
}

/// Accessible single-select dropdown.
#[component]
pub fn Select(
    options: Vec<ListOption>,
    #[props(default)] value: Option<String>,
    #[props(default)] on_change: Option<EventHandler<String>>,
    #[props(default)] label: Option<String>,
    #[props(default = String::from("Select an option"))] placeholder: String,
    #[props(default)] helper_text: Option<String>,
    #[props(default)] error: Option<String>,
    #[props(default)] name: Option<String>,
    #[props(default)] disabled: bool,
    #[props(default)] id: Option<String>,
    #[props(default)] aria_describedby: Option<String>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
) -> Element {
    let theme = use_theme();
    let tip_ctx = use_tooltip_trigger();
    let mut state = use_signal(SelectState::new);
    let mut props = use_hook(|| LiveProps {
        options: CopyValue::new(Vec::new()),
        value: CopyValue::new(None),
    });
    props.sync(&options, value.as_deref());
    use_choice_form_value(name.as_deref(), value.as_deref(), &options, on_change);

    let base_id = use_instance_id(
        "nve-select",
        id.as_deref()
            .filter(|s| !s.is_empty())
            .or(test_id.as_deref()),
    );
    let trigger_id = id
        .as_deref()
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("{base_id}-trigger"), str::to_owned);
    let listbox_id = format!("{base_id}-listbox");
    let label_id = label.as_ref().map(|_| format!("{base_id}-label"));
    let desc_id = if error.is_some() {
        Some(format!("{base_id}-error"))
    } else if helper_text.is_some() {
        Some(format!("{base_id}-helper"))
    } else {
        None
    };

    // Display always follows the prop: an unknown or disabled value shows its label if present.
    let selected_label = value
        .as_deref()
        .and_then(|v| options.iter().find(|o| o.value == v))
        .map(|o| o.label.clone());
    let (is_open, highlighted) = {
        let s = state.read();
        (s.is_open(), s.highlighted(&options))
    };

    let has_error = error.is_some();
    let sc = select_colors(&theme, is_open, has_error);
    let trigger_bg = if disabled { theme.surface.subtle } else { sc.bg };
    let wrap_style = TypedStyle::new()
        .flex_col()
        .gap(theme.spacing.xs)
        .width_pct(100.0)
        .min_width_px(0.0)
        .merge_opt(nve_style.as_ref());
    let trigger_style = apply_tooltip_disabled_pointer_events(
        with_pressable_states(
            TypedStyle::new()
                .flex_row()
                .width_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(theme.scaled_control_px(38.0))
                .justify_content(FlexJustify::SpaceBetween)
                .align_items(FlexAlign::Center)
                .gap(theme.spacing.sm)
                .padding_xy(theme.spacing.md, theme.spacing.sm)
                .surface(TypedSurfaceStyle {
                    background: trigger_bg,
                    border_width: sc.border_width,
                    border_color: sc.border,
                    border_radius: theme.radius.md,
                    opacity: if disabled { 0.55 } else { 1.0 },
                    box_shadow: None,
                }),
            &theme,
            trigger_bg,
            disabled,
        ),
        disabled,
        tip_ctx,
    );
    let trigger_text_style = TypedStyle::new()
        .flex_shrink(1.0)
        .min_width_px(0.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .line_height_ratio(theme.typography.body.line_height)
        .text_style(TypedTextStyle {
            color: if selected_label.is_some() { sc.fg } else { theme.text.tertiary },
            font_size: theme.typography.body.size,
            font_weight: 400,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

    let rendered_options: Vec<Element> = if is_open {
        options
            .iter()
            .enumerate()
            .map(|(idx, opt)| {
                let is_hl = highlighted == Some(idx);
                let is_sel = value.as_deref() == Some(opt.value.as_str());
                let opt_disabled = opt.disabled;
                rsx! {
                    pressable {
                        key: "{opt.value}",
                        id: format!("{base_id}-opt{idx}"),
                        test_id: format!("{base_id}-option-{}", opt.value),
                        accessibility_role: "option",
                        aria_selected: if is_sel { "true" } else { "false" },
                        disabled: opt_disabled,
                        keep_focus_on_press: true,
                        nve_style: listbox_option_style(&theme, is_hl, opt_disabled),
                        onpointerenter: move |_| {
                            if !disabled {
                                let _ = state.write().hover(&props.options.peek(), idx);
                            }
                        },
                        onpress: move |_| {
                            if disabled {
                                return;
                            }
                            if let SelectAction::Commit(i) = state.write().commit(&props.options.peek(), idx) {
                                props.commit(i, on_change);
                            }
                        },
                        text {
                            nve_style: listbox_option_text_style(&theme, is_sel, is_hl),
                            "{opt.label}"
                        }
                        if is_sel {
                            text { nve_style: chevron_style(&theme), "\u{2713}" }
                        }
                    }
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    let display_text = selected_label.unwrap_or(placeholder);
    let merged_desc = merge_aria_describedby(join_describedby(aria_describedby, desc_id.clone()), tip_ctx);
    let a11y_label = accessibility_label.or_else(|| label.clone());
    let listbox_labelledby = label_id.clone();

    rsx! {
        view {
            test_id: "{base_id}",
            nve_style: wrap_style,
            if let Some(ref lbl) = label {
                text {
                    id: label_id.clone(),
                    test_id: label_id.clone(),
                    nve_style: control_label_style(&theme, disabled),
                    "{lbl}"
                }
            }
            pressable {
                id: "{trigger_id}",
                test_id: "{trigger_id}",
                accessibility_role: "combobox",
                accessibility_label: a11y_label,
                aria_haspopup: "listbox",
                aria_expanded: if is_open { "true" } else { "false" },
                aria_controls: is_open.then(|| listbox_id.clone()),
                aria_activedescendant: highlighted.map(|i| format!("{base_id}-opt{i}")),
                aria_labelledby: label_id.clone(),
                aria_describedby: merged_desc,
                aria_invalid: if has_error { Some("true") } else { None },
                disabled: disabled,
                tab_index: if disabled { -1 } else { 0 },
                nve_style: trigger_style,
                onfocus: move |_| TooltipTriggerContext::notify_focus(tip_ctx, disabled),
                onblur: move |_| {
                    TooltipTriggerContext::notify_blur(tip_ctx);
                    let _ = state.write().close();
                },
                onpress: move |_| {
                    if !disabled {
                        let selected = enabled_index_of(&props.options.peek(), props.value.peek().as_deref());
                        let _ = state.write().toggle(&props.options.peek(), selected);
                    }
                },
                onkeydown: move |ev: KeyEvent| {
                    let data = ev.data();
                    if disabled || data.is_composing || data.meta || data.ctrl {
                        return;
                    }
                    let options = props.options.peek();
                    let selected = enabled_index_of(&options, props.value.peek().as_deref());
                    let act = state
                        .write()
                        .handle_key(&options, selected, data.key.as_str(), data.alt, monotonic_now_ms() as u64);
                    drop(options);
                    // Tab commits (APG) but keeps its default focus move.
                    if act.consumed() && data.key != "Tab" {
                        ev.stop_propagation();
                    }
                    if let SelectAction::Commit(i) = act {
                        props.commit(i, on_change);
                    }
                },
                text {
                    test_id: format!("{base_id}-value"),
                    nve_style: trigger_text_style,
                    "{display_text}"
                }
                text {
                    nve_style: chevron_style(&theme),
                    if is_open { "\u{25B4}" } else { "\u{25BE}" }
                }
            }
            if is_open {
                view {
                    id: "{listbox_id}",
                    test_id: "{listbox_id}",
                    nve_table: listbox_popover_table(trigger_id.clone(), true),
                    accessibility_role: "listbox",
                    aria_labelledby: listbox_labelledby,
                    nve_style: listbox_popover_style(&theme),
                    onclose: move |_: CustomEvent| {
                        let _ = state.write().close();
                    },
                    {rendered_options.into_iter()}
                }
            }
            if let (Some(field), Some(v)) = (name, value) {
                HiddenInput { name: field, value: v }
            }
            if let Some(ref err_msg) = error {
                text {
                    id: desc_id.clone(),
                    test_id: desc_id.clone(),
                    accessibility_role: "alert",
                    aria_live: "assertive",
                    nve_style: control_desc_style(&theme, true),
                    "{err_msg}"
                }
            } else if let Some(ref help_msg) = helper_text {
                text {
                    id: desc_id.clone(),
                    test_id: desc_id.clone(),
                    nve_style: control_desc_style(&theme, false),
                    "{help_msg}"
                }
            }
        }
    }
}
