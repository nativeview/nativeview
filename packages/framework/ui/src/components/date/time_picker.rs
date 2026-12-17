//! Adaptive [`TimePicker`]: renders [`NativeTimePicker`] on native OS hosts under
//! [`PresentationPolicy::ADAPTIVE`] / [`PresentationPolicy::NATIVE`] (when the `time-picker`
//! feature is enabled), and a theme-styled accessible time control on Web, Skia, Headless, or
//! [`PresentationPolicy::CUSTOM`].

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_i18n::CalendarTime;
use nativeview_reactive::{untrack, Callback};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, CursorKind};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierFn, Node, OptProp, OptTextProp, Prop, Text, View,
};

use crate::components::interactive::{use_instance_id, InteractionProps};
#[cfg(feature = "time-picker")]
use crate::components::native_time_picker::NativeTimePicker;
use crate::presentation::PresentationPolicy;
use crate::theme::use_theme;

fn format_time(t: Option<CalendarTime>, use_24h: bool) -> String {
    let Some(t) = t else {
        return "--:--".to_owned();
    };
    if use_24h {
        format!("{:02}:{:02}", t.hour, t.minute)
    } else {
        let period = if t.hour >= 12 { "PM" } else { "AM" };
        let h12 = match t.hour % 12 {
            0 => 12,
            h => h,
        };
        format!("{h12}:{:02} {period}", t.minute)
    }
}

fn step_calendar_time(
    cur: Option<CalendarTime>,
    step_seconds: u32,
    delta: i32,
) -> Option<CalendarTime> {
    let step = i32::try_from(step_seconds.max(1)).unwrap_or(60);
    let base = cur.map_or(0, |t| {
        i32::from(t.hour) * 3600 + i32::from(t.minute) * 60 + i32::from(t.second)
    });
    let next = (base + delta * step).rem_euclid(86_400);
    let h = (next / 3600) as u8;
    let m = ((next % 3600) / 60) as u8;
    let s = (next % 60) as u8;
    CalendarTime::new(h, m, s).ok()
}

/// Adaptive time-of-day picker control.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn TimePicker(
    #[prop(default)] value: OptProp<CalendarTime>,
    #[prop(default)] min_time: OptProp<CalendarTime>,
    #[prop(default)] max_time: OptProp<CalendarTime>,
    #[prop(default = 60)] step_seconds: Prop<u32>,
    #[prop(default = false)] use_24h: Prop<bool>,
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<Option<CalendarTime>>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
) -> impl View {
    let value_copy = value.into_copy();
    let min_time = min_time.into_copy();
    let max_time = max_time.into_copy();
    let step_copy = step_seconds.into_copy();
    let use_24h_copy = use_24h.into_copy();
    let placeholder_copy = placeholder.into_copy();
    let disabled_copy = disabled.into_copy();
    let tint = tint.into_copy();
    let focusable = focusable.into_copy();
    let tab_index = tab_index.into_copy();
    let id = id.into_copy();
    let accessibility_label = accessibility_label.into_copy();
    let aria_describedby = aria_describedby.into_copy();
    let test_id = test_id.into_copy();
    let presentation = presentation.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();

    #[cfg(feature = "time-picker")]
    let native = {
        let with = with.clone();
        move || {
            let mut native = NativeTimePicker::builder()
                .value(value_copy)
                .min_time(min_time)
                .max_time(max_time)
                .step_seconds(step_copy)
                .use_24h(use_24h_copy)
                .placeholder(placeholder_copy)
                .disabled(disabled_copy)
                .tint(tint)
                .focusable(focusable)
                .tab_index(tab_index)
                .id(id)
                .accessibility_label(accessibility_label)
                .aria_describedby(aria_describedby)
                .test_id(test_id)
                .nv_style(nv_style_copy)
                .with(with.call());
            if let Some(n) = name.clone() {
                native = native.name(n);
            }
            if let Some(cb) = on_change {
                native = native.on_change(cb);
            }
            native.build()
        }
    };


    let drawn = move || {
        let with = with.call();
        let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
        let base_id = use_instance_id("nv-time-picker", tid_init.as_deref());
        let value_tid = format!("{base_id}-value");
        let dec_tid = format!("{base_id}-decrement");
        let inc_tid = format!("{base_id}-increment");

        let emit = move |delta: i32| {
            if untrack(|| disabled_copy.get()) {
                return;
            }
            let next = untrack(|| step_calendar_time(value_copy.get(), step_copy.get(), delta));
            if let Some(cb) = on_change {
                let _ = cb.try_call(next);
            }
        };

        let btn_style = move || {
            let theme = use_theme();
            let dis = disabled_copy.get();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .min_width_px(theme.scaled_control_px(24.0))
                .min_height_px(theme.scaled_control_px(24.0))
                .radius(theme.radius.sm)
                .bg(theme.surface.raised)
                .border(1.0, theme.border.default)
                .cursor(if dis {
                    CursorKind::Default
                } else {
                    CursorKind::Pointer
                })
                .opacity(if dis { 0.5 } else { 1.0 })
        };

        AnyView::new(
            Node::new()
                .debug_id(id)
                .test_id(test_id)
                .data_slot("time-picker")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Group)
                        .label(accessibility_label)
                        .described_by(aria_describedby),
                )
                .class(class_copy)
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(6.0)
                        .padding_xy(theme.spacing.sm, theme.spacing.xs)
                        .radius(theme.radius.md)
                        .bg(theme.surface.sunken)
                        .border(1.0, theme.border.subtle)
                        .merge_opt(nv_style_copy.get().as_ref())
                })
                .with(with)
                .child(
                    Text(move || {
                        if let Some(t) = value_copy.get() {
                            Cow::Owned(format_time(Some(t), use_24h_copy.get()))
                        } else if let Some(ph) = placeholder_copy.get() {
                            ph
                        } else {
                            Cow::Owned(format_time(None, use_24h_copy.get()))
                        }
                    })
                    .test_id(value_tid)
                    .data_slot("time-picker-value"),
                )
                .child(
                    Node::new()
                        .test_id(dec_tid)
                        .aria(AriaProps::new().role(AriaRole::Button).label("Previous time"))
                        .with(InteractionProps::new().disabled(disabled_copy).focusable(true))
                        .style(btn_style)
                        .on_press(move |_| emit(-1))
                        .child(Text("\u{2212}")),
                )
                .child(
                    Node::new()
                        .test_id(inc_tid)
                        .aria(AriaProps::new().role(AriaRole::Button).label("Next time"))
                        .with(InteractionProps::new().disabled(disabled_copy).focusable(true))
                        .style(btn_style)
                        .on_press(move |_| emit(1))
                        .child(Text("+")),
                ),
        )
    };

    #[cfg(feature = "time-picker")]
    return AnyView::new(crate::presentation::leaf_presentation::<
        nativeview_time_picker::TimePicker,
        _,
        _,
    >(presentation, native, drawn));
    #[cfg(not(feature = "time-picker"))]
    {
        let _ = (presentation, min_time, max_time, tint, focusable, tab_index, name);
        drawn()
    }
}
