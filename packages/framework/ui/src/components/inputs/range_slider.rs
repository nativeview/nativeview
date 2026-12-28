//! Accessible dual-thumb [`RangeSlider`]: two focusable `role="slider"` thumbs on one capturing
//! track with stacked-thumb tie-breaking, a grabbed-thumb lock, capture-owner `TARGET_LOCAL_NORM`,
//! AccessKit `setnumericvalue`, and two native form fields (`low_name` / `high_name` hidden
//! inputs pruned from the a11y tree, `[INV:slider-no-text-input]`).

use std::borrow::Cow;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Callback, CopyProp, StoredValue, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaOrientation, AriaRole};
use nativeview_view::{
    AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp, View,
    component,
};

use nativeview_primitives::slider::{
    SliderKeyStep, SliderRange, parse_slider_key, pick_range_thumb,
};

use crate::parts::{
    InteractionProps, SliderMetrics, TooltipTriggerContext, custom_event_f64, hidden_input_view,
    merge_aria_describedby, slider_fill_style, slider_rail_style, slider_thumb_style,
    slider_track_style, use_form_value_pair, use_instance_id, use_is_rtl, use_tooltip_trigger,
};
use crate::recipes::{
    SliderRecipe, SliderRecipeProps, SliderSlots, merge_slot_and_class, try_use_recipe_theme,
};
use crate::theme::use_theme;
use crate::{PanNodeExt, PanPhase, ScaledRow};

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
        let gap = if min_gap.is_finite() {
            min_gap.clamp(0.0, range.max() - range.min())
        } else {
            0.0
        };
        Self { range, gap }
    }

    fn low_bound(&self, high: f64) -> f64 {
        self.range.grid_floor(high - self.gap).max(self.range.min())
    }

    fn high_bound(&self, low: f64) -> f64 {
        self.range.grid_ceil(low + self.gap).min(self.range.max())
    }

    pub(crate) fn normalize(&self, low: f64, high: f64) -> (f64, f64) {
        let (lo, hi) = if low <= high {
            (low, high)
        } else {
            (high, low)
        };
        let hi = self
            .range
            .quantize(hi)
            .max(self.high_bound(self.range.min()));
        let lo = self.range.quantize(lo).min(self.low_bound(hi));
        (lo, hi)
    }

    pub(crate) fn with_thumb(&self, (l, h): (f64, f64), thumb: usize, raw: f64) -> (f64, f64) {
        if thumb == LOW {
            (self.range.quantize(raw).min(self.low_bound(h)), h)
        } else {
            (l, self.range.quantize(raw).max(self.high_bound(l)))
        }
    }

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
#[allow(clippy::too_many_arguments)]
pub fn RangeSlider(
    low: Prop<f64>,
    high: Prop<f64>,
    #[prop(default = 0.0)] min: Prop<f64>,
    #[prop(default = 100.0)] max: Prop<f64>,
    #[prop(default = 1.0)] step: Prop<f64>,
    #[prop(default = 0.0)] min_gap: Prop<f64>,
    #[prop(default = 10)] page_steps: Prop<i32>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<(f64, f64)>>,
    #[prop(default)] label: OptTextProp,
    #[prop(default = "Minimum")] low_label: TextProp,
    #[prop(default = "Maximum")] high_label: TextProp,
    #[prop(default = false)] show_value: Prop<bool>,
    #[prop(optional, strip_option, into)] low_name: Option<String>,
    #[prop(optional, strip_option, into)] high_name: Option<String>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: SliderSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let low_copy = low.into_copy();
    let high_copy = high.into_copy();
    let min_copy = min.into_copy();
    let max_copy = max.into_copy();
    let step_copy = step.into_copy();
    let min_gap_copy = min_gap.into_copy();
    let page_steps_copy = page_steps.into_copy();
    let label_copy = label.into_copy();
    let low_label_copy = low_label.into_copy();
    let high_label_copy = high_label.into_copy();
    let show_value_copy = show_value.into_copy();
    let direction_copy = direction.into_copy();
    let disabled_copy = disabled.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let SliderSlots {
        root: slot_root,
        label: slot_label,
        value: slot_value,
        track: slot_track,
        rail: slot_rail,
        fill: slot_fill,
        thumb: slot_thumb,
        ..
    } = slots;

    let resolve_slider = move || {
        let props = SliderRecipeProps {
            vertical: false,
            disabled: disabled_copy.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_slider(&props)),
            None => SliderRecipe.resolve_slots(&props),
        }
    };

    let id_init = untrack(|| id.get()).map(Cow::into_owned);
    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id(
        "nv-range-slider",
        id_init
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(tid_init.as_deref()),
    );
    let label_id_str = format!("{base_id}-label");
    let value_tid = format!("{base_id}-value");
    let track_tid = format!("{base_id}-track");
    let low_tid = format!("{base_id}-low");
    let high_tid = format!("{base_id}-high");

    let range = CopyProp::from_derived(move || {
        SliderRange::new(min_copy.get(), max_copy.get(), step_copy.get())
    });
    let pair = CopyProp::from_derived(move || RangePair::new(range.get(), min_gap_copy.get()));
    let normalized =
        CopyProp::from_derived(move || pair.get().normalize(low_copy.get(), high_copy.get()));

    // Claim both low_name and high_name drafts together so `on_change` fires once with the combined pair.
    use_form_value_pair(
        low_name.clone(),
        CopyProp::from_derived(move || Cow::Owned(range.get().format(normalized.get().0))),
        high_name.clone(),
        CopyProp::from_derived(move || Cow::Owned(range.get().format(normalized.get().1))),
        disabled_copy,
        move |draft_low, draft_high| {
            let dl = draft_low.and_then(|s| s.trim().parse::<f64>().ok());
            let dh = draft_high.and_then(|s| s.trim().parse::<f64>().ok());
            if (dl.is_some() || dh.is_some())
                && let Some(handler) = on_change
            {
                let (cur_l, cur_h) = untrack(|| normalized.get());
                let next = untrack(|| {
                    pair.get()
                        .normalize(dl.unwrap_or(cur_l), dh.unwrap_or(cur_h))
                });
                let _ = handler.try_call(next);
            }
        },
    );

    let active_thumb = StoredValue::new(Option::<usize>::None);

    let emit = move |next: (f64, f64)| {
        if let Some(handler) = on_change
            && next != untrack(|| normalized.get())
        {
            let _ = handler.try_call(next);
        }
    };

    let on_thumb_key =
        move |thumb: usize,
              cx: &mut nativeview_view::EventCx<'_, nativeview_abi::ValidatedEvent<'_>>| {
            let ev = cx.event();
            if untrack(|| disabled_copy.get())
                || ev.is_composing()
                || ev.meta()
                || ev.ctrl()
                || ev.alt()
            {
                return;
            }
            let is_rtl = untrack(|| use_is_rtl(direction_copy.get()));
            let ps = untrack(|| page_steps_copy.get());
            if let Some(action) = parse_slider_key(ev.key(), false, is_rtl, ps) {
                cx.stop_propagation();
                let next = untrack(|| pair.get().keyed(normalized.get(), thumb, action));
                emit(next);
            }
        };

    let label_id_header = label_id_str.clone();
    let header_view = Show::new(
        move || label_copy.get().is_some() || show_value_copy.get(),
        move || {
            let lid = label_id_header.clone();
            let vtid = value_tid.clone();
            let sl = slot_label.clone();
            let sv = slot_value.clone();
            ScaledRow::builder()
                .children((
                    Show::new(
                        move || label_copy.get().is_some(),
                        move || {
                            let lid = lid.clone();
                            let sl = sl.clone();
                            Text(move || label_copy.get().unwrap_or(Cow::Borrowed("")))
                                .debug_id(lid.clone())
                                .test_id(lid)
                                .data_slot("range-slider-label")
                                .class(move || resolve_slider().label.merge(sl.clone()))
                        },
                    ),
                    Show::new(show_value_copy, move || {
                        let vtid = vtid.clone();
                        let sv = sv.clone();
                        Text(move || {
                            let r = range.get();
                            let (lo, hi) = normalized.get();
                            format!("{} – {}", r.format_display(lo), r.format_display(hi))
                        })
                        .test_id(vtid)
                        .data_slot("range-slider-value")
                        .class(move || resolve_slider().value.merge(sv.clone()))
                    }),
                ))
                .build()
        },
    );

    let low_hidden = low_name.map(|field| {
        hidden_input_view(
            field,
            TextProp::Derived(Box::new(move || {
                Cow::Owned(range.get().format(normalized.get().0))
            })),
        )
    });
    let high_hidden = high_name.map(|field| {
        hidden_input_view(
            field,
            TextProp::Derived(Box::new(move || {
                Cow::Owned(range.get().format(normalized.get().1))
            })),
        )
    });

    let slot_thumb_high = slot_thumb.clone();
    Node::new()
        .test_id(base_id)
        .data_slot("range-slider")
        .with(with)
        .class(move || {
            merge_slot_and_class(resolve_slider().root, slot_root.clone(), class_copy.get())
        })
        .style(move || TypedStyle::new().merge_opt(nv_style_copy.get().as_ref()))
        .child(header_view)
        .child(
            Node::new()
                .test_id(track_tid)
                .data_slot("range-slider-track")
                .with(InteractionProps::new().disabled(disabled_copy))
                .class(move || resolve_slider().track.merge(slot_track.clone()))
                .style(move || {
                    let theme = use_theme();
                    let m = SliderMetrics::new(&theme);
                    slider_track_style(&theme, m, false, false, disabled_copy.get(), tip_ctx)
                })
                .on_pan(move |pan| match pan.phase {
                    PanPhase::Start => {
                        if untrack(|| disabled_copy.get()) {
                            return;
                        }
                        if let Some(norm) = pan.norm_x {
                            let is_rtl = untrack(|| use_is_rtl(direction_copy.get()));
                            let r = untrack(|| range.get());
                            let (cur_low, cur_high) = untrack(|| normalized.get());
                            let eps = r.scaled_span(1e-6).abs().max(1e-9);
                            let target = r.value_from_norm(norm, is_rtl);
                            let picked = pick_range_thumb(cur_low, cur_high, target, eps);
                            active_thumb.set(picked);
                            if let Some(thumb) = picked {
                                let next = untrack(|| {
                                    pair.get().with_thumb((cur_low, cur_high), thumb, target)
                                });
                                emit(next);
                            }
                        }
                    }
                    PanPhase::Move => {
                        if untrack(|| disabled_copy.get()) {
                            return;
                        }
                        let Some(norm) = pan.norm_x else {
                            return;
                        };
                        let is_rtl = untrack(|| use_is_rtl(direction_copy.get()));
                        let r = untrack(|| range.get());
                        let (cur_low, cur_high) = untrack(|| normalized.get());
                        let eps = r.scaled_span(1e-6).abs().max(1e-9);
                        let target = r.value_from_norm(norm, is_rtl);
                        let thumb = match active_thumb.get() {
                            Some(locked) => locked,
                            None if target > cur_high + eps => HIGH,
                            None if target < cur_low - eps => LOW,
                            None => return,
                        };
                        active_thumb.set(Some(thumb));
                        let next =
                            untrack(|| pair.get().with_thumb((cur_low, cur_high), thumb, target));
                        emit(next);
                    }
                    PanPhase::End | PanPhase::Cancel => active_thumb.set(None),
                })
                .child(
                    Node::new()
                        .data_slot("range-slider-rail")
                        .class(move || resolve_slider().rail.merge(slot_rail.clone()))
                        .style(move || {
                            let theme = use_theme();
                            let m = SliderMetrics::new(&theme);
                            slider_rail_style(&theme, m, false)
                        })
                        .child(
                            Node::new()
                                .data_slot("range-slider-fill")
                                .class(move || resolve_slider().fill.merge(slot_fill.clone()))
                                .style(move || {
                                    let theme = use_theme();
                                    let is_rtl = use_is_rtl(direction_copy.get());
                                    let r = range.get();
                                    let (lo, hi) = normalized.get();
                                    let low_pct = r.percent(lo);
                                    let high_pct = r.percent(hi);
                                    slider_fill_style(
                                        &theme,
                                        low_pct,
                                        (high_pct - low_pct).max(0.0),
                                        false,
                                        is_rtl,
                                    )
                                }),
                        ),
                )
                .child(
                    Node::new()
                        .test_id(low_tid.clone())
                        .data_slot("range-slider-thumb-low")
                        .class(move || resolve_slider().thumb.merge(slot_thumb.clone()))
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Slider)
                                .label(OptTextProp::Derived(Box::new(move || {
                                    let thumb = low_label_copy.get();
                                    Some(match label_copy.get() {
                                        Some(group) if !group.is_empty() => {
                                            Cow::Owned(format!("{group} — {thumb}"))
                                        }
                                        _ => thumb,
                                    })
                                })))
                                .described_by(OptTextProp::Derived(Box::new(move || {
                                    merge_aria_describedby(None, tip_ctx).map(Cow::Owned)
                                })))
                                .orientation(AriaOrientation::Horizontal)
                                .value_min(move || Some(range.get().min() as f32))
                                .value_max(move || {
                                    Some(pair.get().low_bound(normalized.get().1) as f32)
                                })
                                .value_now(move || Some(normalized.get().0 as f32)),
                        )
                        .with(
                            InteractionProps::new()
                                .disabled(disabled_copy)
                                .focusable(true)
                                .tab_index(move || {
                                    Some(if disabled_copy.get() { -1i16 } else { 0i16 })
                                }),
                        )
                        .style(move || {
                            let theme = use_theme();
                            let m = SliderMetrics::new(&theme);
                            let is_rtl = use_is_rtl(direction_copy.get());
                            let low_pct = range.get().percent(normalized.get().0);
                            let low_on_top = low_pct >= 50.0;
                            slider_thumb_style(
                                &theme,
                                m,
                                low_pct,
                                false,
                                is_rtl,
                                disabled_copy.get(),
                                tip_ctx,
                            )
                            .z_index(if low_on_top { 2 } else { 1 })
                        })
                        .on_focus({
                            let target = Some(low_tid);
                            move |_| {
                                TooltipTriggerContext::notify_focus_target(
                                    tip_ctx,
                                    untrack(|| disabled_copy.get()),
                                    target.clone(),
                                );
                            }
                        })
                        .on_blur(move |_| TooltipTriggerContext::notify_blur(tip_ctx))
                        .on_custom("setnumericvalue", move |cx| {
                            if !untrack(|| disabled_copy.get())
                                && let Some(v) = custom_event_f64(cx.event())
                            {
                                let next =
                                    untrack(|| pair.get().with_thumb(normalized.get(), LOW, v));
                                emit(next);
                            }
                        })
                        .on_key(InteractionEvent::KeyDown, move |cx| on_thumb_key(LOW, cx)),
                )
                .child(
                    Node::new()
                        .test_id(high_tid.clone())
                        .data_slot("range-slider-thumb-high")
                        .class(move || resolve_slider().thumb.merge(slot_thumb_high.clone()))
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Slider)
                                .label(OptTextProp::Derived(Box::new(move || {
                                    let thumb = high_label_copy.get();
                                    Some(match label_copy.get() {
                                        Some(group) if !group.is_empty() => {
                                            Cow::Owned(format!("{group} — {thumb}"))
                                        }
                                        _ => thumb,
                                    })
                                })))
                                .described_by(OptTextProp::Derived(Box::new(move || {
                                    merge_aria_describedby(None, tip_ctx).map(Cow::Owned)
                                })))
                                .orientation(AriaOrientation::Horizontal)
                                .value_min(move || {
                                    Some(pair.get().high_bound(normalized.get().0) as f32)
                                })
                                .value_max(move || Some(range.get().max() as f32))
                                .value_now(move || Some(normalized.get().1 as f32)),
                        )
                        .with(
                            InteractionProps::new()
                                .disabled(disabled_copy)
                                .focusable(true)
                                .tab_index(move || {
                                    Some(if disabled_copy.get() { -1i16 } else { 0i16 })
                                }),
                        )
                        .style(move || {
                            let theme = use_theme();
                            let m = SliderMetrics::new(&theme);
                            let is_rtl = use_is_rtl(direction_copy.get());
                            let r = range.get();
                            let (lo, hi) = normalized.get();
                            let low_pct = r.percent(lo);
                            let high_pct = r.percent(hi);
                            let low_on_top = low_pct >= 50.0;
                            slider_thumb_style(
                                &theme,
                                m,
                                high_pct,
                                false,
                                is_rtl,
                                disabled_copy.get(),
                                tip_ctx,
                            )
                            .z_index(if !low_on_top { 2 } else { 1 })
                        })
                        .on_focus({
                            let target = Some(high_tid);
                            move |_| {
                                TooltipTriggerContext::notify_focus_target(
                                    tip_ctx,
                                    untrack(|| disabled_copy.get()),
                                    target.clone(),
                                );
                            }
                        })
                        .on_blur(move |_| TooltipTriggerContext::notify_blur(tip_ctx))
                        .on_custom("setnumericvalue", move |cx| {
                            if !untrack(|| disabled_copy.get())
                                && let Some(v) = custom_event_f64(cx.event())
                            {
                                let next =
                                    untrack(|| pair.get().with_thumb(normalized.get(), HIGH, v));
                                emit(next);
                            }
                        })
                        .on_key(InteractionEvent::KeyDown, move |cx| on_thumb_key(HIGH, cx)),
                ),
        )
        .child(low_hidden)
        .child(high_hidden)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_pair_keeps_gap_on_grid_and_orders_swapped_props() {
        let p = RangePair::new(SliderRange::new(0.0, 100.0, 5.0), 12.0);
        assert_eq!(p.normalize(80.0, 20.0), (20.0, 80.0));
        assert_eq!(p.normalize(50.0, 55.0), (40.0, 55.0));
        assert_eq!(p.with_thumb((20.0, 50.0), LOW, 49.0), (35.0, 50.0));
        assert_eq!(p.with_thumb((20.0, 50.0), HIGH, 0.0), (20.0, 35.0));
        assert_eq!(
            p.keyed((20.0, 50.0), HIGH, SliderKeyStep::ToMax),
            (20.0, 100.0)
        );
        assert_eq!(
            p.keyed((20.0, 50.0), LOW, SliderKeyStep::ToMax),
            (35.0, 50.0)
        );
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
