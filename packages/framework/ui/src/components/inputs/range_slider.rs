//! Accessible dual-thumb [`RangeSlider`]: two focusable `role="slider"` thumbs on one capturing
//! track with stacked-thumb tie-breaking, a grabbed-thumb lock, capture-owner `TARGET_LOCAL_NORM`,
//! AccessKit `onsetnumericvalue`, and two native form fields (`low_name` / `high_name` hidden
//! inputs pruned from the a11y tree, `[INV:slider-no-text-input]`).

use dioxus_core::{use_hook, EventHandler};
use dioxus_core_macro::Props;
use dioxus_signals::CopyValue;
use nativeview_dioxus::prelude::*;
use nativeview_tables::LayoutDirection;

use crate::components::control_chrome::{
    control_label_style, control_value_style, slider_fill_style, slider_rail_style,
    slider_thumb_style, slider_track_style, use_is_rtl, SliderMetrics,
};
use crate::components::form_view::{apply_restored_draft, use_form_value, HiddenInput};
use crate::components::interactive::use_instance_id;
use crate::components::layout::ScaledRow;
use crate::components::slider_state::{parse_slider_key, pick_range_thumb, SliderKeyStep, SliderRange};
use crate::components::tooltip::{merge_aria_describedby, use_tooltip_trigger, TooltipTriggerContext};
use crate::theme::use_theme;

/// Thumb index of the low / high value.
const LOW: usize = 0;
const HIGH: usize = 1;

/// Normalized `(low, high)` pair: both on the step grid, `low <= high - gap` (the gap rounded
/// outward to grid stops so it is never undershot), each inside `[min, max]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RangePair {
    range: SliderRange,
    gap: f64,
}

impl RangePair {
    pub(crate) fn new(range: SliderRange, min_gap: f64) -> Self {
        let gap = if min_gap.is_finite() { min_gap.clamp(0.0, range.max() - range.min()) } else { 0.0 };
        Self { range, gap }
    }

    /// Largest valid low for `high`.
    fn low_bound(&self, high: f64) -> f64 {
        self.range.grid_floor(high - self.gap).max(self.range.min())
    }

    /// Smallest valid high for `low`.
    fn high_bound(&self, low: f64) -> f64 {
        self.range.grid_ceil(low + self.gap).min(self.range.max())
    }

    /// Normalizes controlled props (swapped or gap-violating pairs keep `high`, then `low`).
    pub(crate) fn normalize(&self, low: f64, high: f64) -> (f64, f64) {
        let (lo, hi) = if low <= high { (low, high) } else { (high, low) };
        let hi = self.range.quantize(hi).max(self.high_bound(self.range.min()));
        let lo = self.range.quantize(lo).min(self.low_bound(hi));
        (lo, hi)
    }

    /// Moves one thumb to `raw` (quantized and clamped against the other thumb).
    pub(crate) fn with_thumb(&self, (l, h): (f64, f64), thumb: usize, raw: f64) -> (f64, f64) {
        if thumb == LOW {
            (self.range.quantize(raw).min(self.low_bound(h)), h)
        } else {
            (l, self.range.quantize(raw).max(self.high_bound(l)))
        }
    }

    /// Keyboard step of one thumb.
    pub(crate) fn keyed(&self, pair: (f64, f64), thumb: usize, step: SliderKeyStep) -> (f64, f64) {
        let cur = if thumb == LOW { pair.0 } else { pair.1 };
        let raw = match step {
            SliderKeyStep::Steps(d) => self.range.step_by(cur, d),
            SliderKeyStep::ToMin => self.range.min(),
            SliderKeyStep::ToMax => self.range.max(),
        };
        self.with_thumb(pair, thumb, raw)
    }
}

/// Accessible dual-thumb range slider.
#[component]
pub fn RangeSlider(
    low: f64,
    high: f64,
    #[props(default = 0.0)] min: f64,
    #[props(default = 100.0)] max: f64,
    #[props(default = 1.0)] step: f64,
    #[props(default = 0.0)] min_gap: f64,
    #[props(default = 10)] page_steps: i32,
    #[props(default)] on_change: Option<EventHandler<(f64, f64)>>,
    #[props(default)] label: Option<String>,
    #[props(default = String::from("Minimum"))] low_label: String,
    #[props(default = String::from("Maximum"))] high_label: String,
    #[props(default)] show_value: bool,
    /// Form field of the low value (`<input type=hidden name=low_name>`).
    #[props(default)] low_name: Option<String>,
    /// Form field of the high value.
    #[props(default)] high_name: Option<String>,
    #[props(default)] direction: Option<LayoutDirection>,
    #[props(default)] disabled: bool,
    #[props(default)] id: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
) -> Element {
    let theme = use_theme();
    let tip_ctx = use_tooltip_trigger();
    let is_rtl = use_is_rtl(direction);
    let range = SliderRange::new(min, max, step);
    let pair = RangePair::new(range, min_gap);

    let base_id = use_instance_id(
        "nv-range-slider",
        id.as_deref()
            .filter(|s| !s.is_empty())
            .or(test_id.as_deref()),
    );
    let label_id = label.as_ref().map(|_| format!("{base_id}-label"));

    let (cur_low, cur_high) = pair.normalize(low, high);
    let fmt_low = range.format(cur_low);
    let fmt_high = range.format(cur_high);
    let parse = |d: Option<String>| d.and_then(|s| s.trim().parse::<f64>().ok());
    let draft_low = parse(use_form_value(low_name.as_deref(), &fmt_low, false));
    let draft_high = parse(use_form_value(high_name.as_deref(), &fmt_high, false));
    apply_restored_draft(
        (draft_low.is_some() || draft_high.is_some()).then(|| {
            pair.normalize(draft_low.unwrap_or(cur_low), draft_high.unwrap_or(cur_high))
        }),
        on_change,
    );

    let mut active_thumb = use_hook(|| CopyValue::new(Option::<usize>::None));
    let low_pct = range.percent(cur_low);
    let high_pct = range.percent(cur_high);
    let m = SliderMetrics::new(&theme);
    let wrap_style = TypedStyle::new()
        .flex_col()
        .gap(theme.spacing.xs)
        .width_pct(100.0)
        .min_width_px(0.0)
        .merge_opt(nv_style.as_ref());
    // Stacked at the top end, the low thumb must paint (and hit-test) above the high thumb so it
    // stays reachable; everywhere else the high thumb is on top.
    let low_on_top = low_pct >= 50.0;
    let thumb_style = |pct: f32, top: bool| {
        slider_thumb_style(&theme, m, pct, false, is_rtl, disabled, tip_ctx).z_index(if top { 2 } else { 1 })
    };
    let merged_desc = merge_aria_describedby(None, tip_ctx);
    let eps = ((range.max() - range.min()).abs() * 1e-6).max(1e-9);

    let emit = move |next: (f64, f64)| {
        if let Some(handler) = on_change
            && next != (cur_low, cur_high)
        {
            handler.call(next);
        }
    };
    let on_thumb_key = move |thumb: usize, ev: KeyEvent| {
        let data = ev.data();
        if disabled || data.is_composing || data.meta || data.ctrl || data.alt {
            return;
        }
        if let Some(action) = parse_slider_key(data.key.as_str(), false, is_rtl, page_steps) {
            ev.stop_propagation();
            emit(pair.keyed((cur_low, cur_high), thumb, action));
        }
    };

    rsx! {
        view {
            test_id: "{base_id}",
            nv_style: wrap_style,
            if label.is_some() || show_value {
                ScaledRow {
                    if let Some(ref lbl) = label {
                        text {
                            id: label_id.clone(),
                            test_id: label_id.clone(),
                            nv_style: control_label_style(&theme, disabled),
                            "{lbl}"
                        }
                    }
                    if show_value {
                        text {
                            test_id: format!("{base_id}-value"),
                            nv_style: control_value_style(&theme, disabled),
                            "{fmt_low} – {fmt_high}"
                        }
                    }
                }
            }
            view {
                test_id: format!("{base_id}-track"),
                nv_style: slider_track_style(&theme, m, false, disabled, tip_ctx),
                onpointerdown: move |ev: PointerEvent| {
                    let data = ev.data();
                    if disabled || data.button != 0 {
                        return;
                    }
                    if let Some(norm) = data.norm_x {
                        let target = range.value_from_norm(norm, is_rtl);
                        let picked = pick_range_thumb(cur_low, cur_high, target, eps);
                        active_thumb.set(picked);
                        if let Some(thumb) = picked {
                            emit(pair.with_thumb((cur_low, cur_high), thumb, target));
                        }
                    }
                },
                onpointermove: move |ev: PointerEvent| {
                    let data = ev.data();
                    if disabled || !data.captured {
                        return;
                    }
                    let Some(norm) = data.norm_x else { return };
                    let target = range.value_from_norm(norm, is_rtl);
                    let thumb = match *active_thumb.peek() {
                        Some(locked) => locked,
                        // Stacked press: the first directional move decides the thumb.
                        None if target > cur_high + eps => HIGH,
                        None if target < cur_low - eps => LOW,
                        None => return,
                    };
                    active_thumb.set(Some(thumb));
                    emit(pair.with_thumb((cur_low, cur_high), thumb, target));
                },
                onpointerup: move |_| active_thumb.set(None),
                onpointercancel: move |_| active_thumb.set(None),
                view {
                    nv_style: slider_rail_style(&theme, m, false),
                    view { nv_style: slider_fill_style(&theme, low_pct, (high_pct - low_pct).max(0.0), false, is_rtl) }
                }
                pressable {
                    test_id: format!("{base_id}-low"),
                    accessibility_role: "slider",
                    accessibility_label: low_label,
                    aria_labelledby: label_id.clone(),
                    aria_describedby: merged_desc.clone(),
                    aria_orientation: "horizontal",
                    aria_valuemin: range.min(),
                    aria_valuemax: pair.low_bound(cur_high),
                    aria_valuenow: cur_low,
                    disabled: disabled,
                    tab_index: if disabled { -1 } else { 0 },
                    nv_style: thumb_style(low_pct, low_on_top),
                    onfocus: move |_| TooltipTriggerContext::notify_focus(tip_ctx, disabled),
                    onblur: move |_| TooltipTriggerContext::notify_blur(tip_ctx),
                    onsetnumericvalue: move |ev: CustomEvent| {
                        if !disabled && let Some(v) = ev.data().as_f64() {
                            emit(pair.with_thumb((cur_low, cur_high), LOW, v));
                        }
                    },
                    onkeydown: move |ev: KeyEvent| on_thumb_key(LOW, ev),
                }
                pressable {
                    test_id: format!("{base_id}-high"),
                    accessibility_role: "slider",
                    accessibility_label: high_label,
                    aria_labelledby: label_id,
                    aria_describedby: merged_desc,
                    aria_orientation: "horizontal",
                    aria_valuemin: pair.high_bound(cur_low),
                    aria_valuemax: range.max(),
                    aria_valuenow: cur_high,
                    disabled: disabled,
                    tab_index: if disabled { -1 } else { 0 },
                    nv_style: thumb_style(high_pct, !low_on_top),
                    onfocus: move |_| TooltipTriggerContext::notify_focus(tip_ctx, disabled),
                    onblur: move |_| TooltipTriggerContext::notify_blur(tip_ctx),
                    onsetnumericvalue: move |ev: CustomEvent| {
                        if !disabled && let Some(v) = ev.data().as_f64() {
                            emit(pair.with_thumb((cur_low, cur_high), HIGH, v));
                        }
                    },
                    onkeydown: move |ev: KeyEvent| on_thumb_key(HIGH, ev),
                }
            }
            if let Some(field) = low_name {
                HiddenInput { name: field, value: fmt_low.clone() }
            }
            if let Some(field) = high_name {
                HiddenInput { name: field, value: fmt_high.clone() }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_pair_keeps_gap_on_grid_and_orders_swapped_props() {
        let p = RangePair::new(SliderRange::new(0.0, 100.0, 5.0), 12.0);
        assert_eq!(p.normalize(80.0, 20.0), (20.0, 80.0));
        // A gap-violating pair keeps high and pushes low down to the grid stop below high - gap.
        assert_eq!(p.normalize(50.0, 55.0), (40.0, 55.0));
        assert_eq!(p.with_thumb((20.0, 50.0), LOW, 49.0), (35.0, 50.0));
        assert_eq!(p.with_thumb((20.0, 50.0), HIGH, 0.0), (20.0, 35.0));
        assert_eq!(p.keyed((20.0, 50.0), HIGH, SliderKeyStep::ToMax), (20.0, 100.0));
        assert_eq!(p.keyed((20.0, 50.0), LOW, SliderKeyStep::ToMax), (35.0, 50.0));
        // Pinned at the top end the pair stays valid.
        assert_eq!(p.normalize(100.0, 100.0), (85.0, 100.0));
    }

    #[test]
    fn range_pair_zero_gap_allows_stacking_and_clamps_oversized_gap() {
        let p = RangePair::new(SliderRange::new(0.0, 10.0, 1.0), 0.0);
        assert_eq!(p.with_thumb((3.0, 7.0), LOW, 9.0), (7.0, 7.0));
        let huge = RangePair::new(SliderRange::new(0.0, 10.0, 1.0), 99.0);
        assert_eq!(huge.normalize(4.0, 6.0), (0.0, 10.0));
        let nan = RangePair::new(SliderRange::new(0.0, 10.0, 1.0), f64::NAN);
        assert_eq!(nan.normalize(4.0, 6.0), (4.0, 6.0));
    }
}
