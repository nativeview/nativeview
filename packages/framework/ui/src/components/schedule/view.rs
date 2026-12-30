//! Composable [`TimeGridScheduleView`] component supporting Month, Week, Day, and Agenda views,
//! multi-day spanning bars, overnight splits, side-by-side overlap columns, `+N more` overflow
//! popovers, drag-to-move / drag-to-resize with all-day ↔ timed conversion, time-slot selection,
//! availability shading overlays, RTL, reduced motion, Dynamic Type, and full ARIA semantics.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_i18n::{CalendarDate, NameWidth, month_name};
use nativeview_reactive::{Callback, LocalSignal, create_effect, untrack};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaLive, AriaRole, AriaTriState, Position};
use nativeview_view::{
    AnyView, AriaProps, IntoAnyView, Match, ModifierList, Node, OptProp, OptTextProp, Text, View,
    component,
};

use crate::components::interactive::{InteractionProps, with_pressable_states};
use crate::components::schedule::state::{
    ScheduleHandle, today_civil_date, try_today_civil_date, use_schedule_state,
};
use crate::components::schedule::time_grid::render_time_grid_view;
use crate::components::schedule::types::{
    ScheduleAction, ScheduleAvailabilityBand, ScheduleEvent, ScheduleTimeSlot, ScheduleViewMode,
};
use crate::components::schedule::views_extra::{
    render_agenda_view, render_month_view, render_overflow_popover,
};
use crate::parts::{use_is_rtl, use_reading_direction};
use crate::theme::use_theme;

/// Context passed to a custom [`TimeGridScheduleView`] `render_event` callback.
#[derive(Clone)]
pub struct ScheduleEventRenderContext {
    /// Event being rendered.
    pub event: ScheduleEvent,
    /// Whether this event is currently selected.
    pub selected: bool,
    /// Invoke to select this event.
    pub select: Callback<()>,
}

/// Composable scheduling calendar & time-grid view (`Month`, `Week`, `Day`, `Agenda`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn TimeGridScheduleView(
    /// Optional external [`ScheduleHandle`] from [`use_schedule_state`].
    #[prop(optional, strip_option)]
    handle: Option<ScheduleHandle>,
    /// Initial anchor civil date when `handle` is omitted (defaults to current host calendar date).
    #[prop(default)]
    anchor_date: OptProp<CalendarDate>,
    /// Optional explicit "today" civil date used by the `Today` jump button (defaults to current date).
    #[prop(default)]
    today: OptProp<CalendarDate>,
    /// Events rendered when `handle` is omitted (or reactively synced into the internal handle).
    #[prop(default)]
    events: OptProp<Vec<ScheduleEvent>>,
    /// Availability shading bands rendered behind timed events.
    #[prop(default)]
    availability: OptProp<Vec<ScheduleAvailabilityBand>>,
    /// Optional initial or controlled [`ScheduleViewMode`].
    #[prop(default)]
    mode: OptProp<ScheduleViewMode>,
    /// Optional explicit layout direction (`Ltr` / `Rtl`); inherits ambient locale when omitted.
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Optional reduced-motion override.
    #[prop(default)]
    reduced_motion: OptProp<bool>,
    /// Accessible label for the schedule region.
    #[prop(default)]
    aria_label: OptTextProp,
    /// Invoked whenever an event is selected.
    #[prop(optional, strip_option, into)]
    on_select_event: Option<Callback<ScheduleEvent>>,
    /// Invoked whenever a drag-to-move or all-day ↔ timed conversion commits.
    #[prop(optional, strip_option, into)]
    on_move_event: Option<Callback<ScheduleEvent>>,
    /// Invoked whenever a drag-to-resize commits.
    #[prop(optional, strip_option, into)]
    on_resize_event: Option<Callback<ScheduleEvent>>,
    /// Invoked whenever an empty time slot is selected.
    #[prop(optional, strip_option, into)]
    on_select_slot: Option<Callback<ScheduleTimeSlot>>,
    /// Invoked whenever the active view mode changes.
    #[prop(optional, strip_option, into)]
    on_mode_change: Option<Callback<ScheduleViewMode>>,
    /// Optional custom event chip/card renderer.
    #[prop(optional, strip_option, into)]
    render_event: Option<Callback<ScheduleEventRenderContext, AnyView>>,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let anchor_copy = anchor_date.into_copy();
    let today_copy = today.into_copy();
    let events_copy = events.into_copy();
    let avail_copy = availability.into_copy();
    let mode_copy = mode.into_copy();
    let dir_copy = direction.into_copy();
    let _ = reduced_motion;
    let aria_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let capture_target: LocalSignal<Option<(u32, NodeId)>> = LocalSignal::new(None);

    let owns_handle = handle.is_none();
    let sched = handle.unwrap_or_else(|| {
        untrack(|| {
            let anchor_opt = anchor_copy.get();
            let today_val = today_copy
                .get()
                .or_else(try_today_civil_date)
                .or(anchor_opt)
                .unwrap_or_else(today_civil_date);
            let anchor_val = anchor_opt.unwrap_or(today_val);
            let h = use_schedule_state(anchor_val, events_copy.get().unwrap_or_default());
            h.update(|s| s.today = today_val);
            if let Some(m) = mode_copy.get() {
                h.update(|s| s.mode = m);
            }
            if let Some(av) = avail_copy.get() {
                h.set_availability(av);
            }
            h
        })
    });

    if owns_handle && events_copy.is_reactive() {
        create_effect(move || {
            if let Some(ev) = events_copy.get() {
                sched.set_events(ev);
            }
        });
    }
    if owns_handle && avail_copy.is_reactive() {
        create_effect(move || {
            if let Some(av) = avail_copy.get() {
                sched.set_availability(av);
            }
        });
    }
    if mode_copy.is_reactive() {
        create_effect(move || {
            if let Some(m) = mode_copy.get() {
                sched.set_mode(m);
            }
        });
    }

    let root_label = OptTextProp::Derived(Box::new(move || {
        Some(
            aria_copy
                .get()
                .unwrap_or(Cow::Borrowed("Schedule calendar")),
        )
    }));

    let toolbar = render_toolbar(sched, on_mode_change);

    let body_content = move || {
        let is_rtl = use_is_rtl(dir_copy.get());
        match sched.mode() {
            ScheduleViewMode::Month => {
                render_month_view(sched, is_rtl, on_select_event, render_event).into_any_view()
            }
            ScheduleViewMode::Week | ScheduleViewMode::Day => render_time_grid_view(
                sched,
                is_rtl,
                capture_target,
                on_select_event,
                on_move_event,
                on_resize_event,
                on_select_slot,
                render_event,
            )
            .into_any_view(),
            ScheduleViewMode::Agenda => {
                render_agenda_view(sched, on_select_event, render_event).into_any_view()
            }
        }
    };

    let body_view = Match::new::<nativeview_view::markers::FnMarker>(
        move || {
            let is_rtl = use_is_rtl(dir_copy.get());
            sched.with_state(|s| {
                (
                    s.mode,
                    s.anchor_date,
                    s.content_version,
                    s.selected_event_id.clone(),
                    s.start_hour,
                    s.end_hour,
                    s.hour_height_px.to_bits(),
                    s.max_visible_lanes,
                    s.locale.clone(),
                    s.dst_overrides.clone(),
                    is_rtl,
                )
            })
        },
        move |_| body_content(),
    );

    let overflow_popover = Match::new(
        move || sched.with_state(|s| (s.overflow_popover_day, s.content_version)),
        move |(day_opt, _)| {
            if day_opt.is_some() {
                render_overflow_popover(sched, on_select_event).into_any_view()
            } else {
                Node::new().into_any_view()
            }
        },
    );

    let live_region = Node::new()
        .data_slot("schedule-live-region")
        .aria(
            AriaProps::new()
                .role(AriaRole::Status)
                .live(AriaLive::Polite),
        )
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .color(t.text.tertiary)
                .font_size(t.typography.caption.size)
                .line_height_ratio(t.typography.caption.line_height)
        })
        .child(Text(move || {
            sched.with_state(|s| s.last_announcement.clone())
        }));

    Node::new()
        .test_id(test_id)
        .data_slot("time-grid-schedule")
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Region).label(root_label))
        .with(InteractionProps::new().focusable(true))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.ctrl() || ev.meta() || ev.alt() {
                return;
            }
            if ev.in_text_input() {
                return;
            }
            let is_rtl = untrack(|| use_is_rtl(dir_copy.get()));
            let act = sched.handle_key(ev.key(), is_rtl);
            if matches!(act, ScheduleAction::DragCancelled)
                && let Some((_, cap_node)) = capture_target.peek()
            {
                let _ = capture_target.try_set(None);
                let _ = cx.release_pointer_capture(cap_node);
            }
            if !matches!(act, ScheduleAction::None) {
                cx.stop_propagation();
                if let ScheduleAction::ModeChanged(m) = act
                    && let Some(cb) = on_mode_change
                {
                    let _ = cb.try_call(m);
                }
            }
        })
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .position(Position::Relative)
                .direction(use_reading_direction(dir_copy.get()))
                .flex_direction(FlexDirection::Column)
                .width_pct(100.0)
                .min_width_px(0.0)
                .gap(t.spacing.sm)
                .padding(t.spacing.sm)
                .bg(t.surface.base)
                .border(1.0, t.border.subtle)
                .radius(t.radius.lg)
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .child(toolbar)
        .child(body_view)
        .child(overflow_popover)
        .child(live_region)
}

fn render_toolbar(
    sched: ScheduleHandle,
    on_mode_change: Option<Callback<ScheduleViewMode>>,
) -> impl View {
    let nav_btn = move |tid: &'static str, lbl: &'static str, on_click: Callback<()>| {
        Node::new()
            .test_id(tid)
            .aria(AriaProps::new().role(AriaRole::Button).label(lbl))
            .with(InteractionProps::new().focusable(true))
            .on_press(move |_| {
                let _ = on_click.try_call(());
            })
            .style(move || {
                let t = use_theme();
                let min_h = t.scaled_control_px(30.0);
                with_pressable_states(
                    TypedStyle::new()
                        .min_height_px(min_h)
                        .padding_xy(t.spacing.sm, t.spacing.xs)
                        .radius(t.radius.sm)
                        .bg(t.surface.sunken)
                        .border(1.0, t.border.default)
                        .justify_content(FlexJustify::Center)
                        .align_items(FlexAlign::Center),
                    &t,
                    t.surface.sunken,
                    false,
                )
            })
            .child(Text(lbl).style(move || {
                let t = use_theme();
                TypedStyle::new()
                    .color(t.text.primary)
                    .font_size(t.typography.ui.size)
                    .line_height_ratio(t.typography.ui.line_height)
                    .font_weight(500)
            }))
    };

    let modes = [
        ScheduleViewMode::Month,
        ScheduleViewMode::Week,
        ScheduleViewMode::Day,
        ScheduleViewMode::Agenda,
    ];
    let mut mode_row = Node::new()
        .data_slot("schedule-mode-tabs")
        .aria(
            AriaProps::new()
                .role(AriaRole::TabList)
                .label("Schedule view modes"),
        )
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .gap(t.spacing.xs)
        });

    for m in modes {
        let tid = match m {
            ScheduleViewMode::Month => "schedule-mode-month",
            ScheduleViewMode::Week => "schedule-mode-week",
            ScheduleViewMode::Day => "schedule-mode-day",
            ScheduleViewMode::Agenda => "schedule-mode-agenda",
        };
        mode_row = mode_row.child(
            Node::new()
                .test_id(tid)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Tab)
                        .label(m.label())
                        .selected(move || {
                            Some(if sched.mode() == m {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }),
                )
                .with(InteractionProps::new().focusable(true))
                .on_press(move |_| {
                    if let ScheduleAction::ModeChanged(next) = sched.set_mode(m)
                        && let Some(cb) = on_mode_change
                    {
                        let _ = cb.try_call(next);
                    }
                })
                .style(move || {
                    let t = use_theme();
                    let active = sched.mode() == m;
                    let bg = if active {
                        t.status.accent.subtle
                    } else {
                        t.surface.base
                    };
                    let border = if active {
                        crate::components::roles::accent_indicator(&t)
                    } else {
                        t.border.default
                    };
                    with_pressable_states(
                        TypedStyle::new()
                            .min_height_px(t.scaled_control_px(30.0))
                            .padding_xy(t.spacing.sm, t.spacing.xs)
                            .radius(t.radius.sm)
                            .bg(bg)
                            .border(1.0, border)
                            .justify_content(FlexJustify::Center)
                            .align_items(FlexAlign::Center),
                        &t,
                        bg,
                        false,
                    )
                })
                .child(Text(m.label()).style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.primary)
                        .font_size(t.typography.ui.size)
                        .line_height_ratio(t.typography.ui.line_height)
                        .font_weight(if sched.mode() == m { 600 } else { 500 })
                })),
        );
    }

    let period_title = Text(move || {
        sched.with_state(|s| {
            let mname = month_name(&s.locale, s.anchor_date.month, NameWidth::Wide);
            format!("{mname} {}", s.anchor_date.year)
        })
    })
    .style(move || {
        let t = use_theme();
        TypedStyle::new()
            .color(t.text.primary)
            .font_size(t.typography.heading.size)
            .line_height_ratio(t.typography.heading.line_height)
            .font_weight(600)
    });

    Node::new()
        .data_slot("schedule-toolbar")
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(t.spacing.sm)
        })
        .child(
            Node::new()
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .gap(t.spacing.xs)
                })
                .child(nav_btn(
                    "schedule-prev",
                    "Prev",
                    Callback::new(move |()| {
                        let _ = sched.step_period(-1);
                    }),
                ))
                .child(nav_btn(
                    "schedule-today",
                    "Today",
                    Callback::new(move |()| {
                        let _ = sched.go_today();
                    }),
                ))
                .child(nav_btn(
                    "schedule-next",
                    "Next",
                    Callback::new(move |()| {
                        let _ = sched.step_period(1);
                    }),
                ))
                .child(period_title),
        )
        .child(mode_row)
}
