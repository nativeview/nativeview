//! `module-notifications`: a reminder that arrives while the reader looks at something else.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::FlexAlign;
use nativeview_app::use_direct_host;
use nativeview_notifications::{
    DirectNotificationsClient, NotificationPermission, NotificationRequest, NotificationTrigger,
    NotificationsAsyncBackend,
};
use nativeview_reactive::{
    Callback, LocalSignal, SharedSignal, create_effect, on_cleanup, use_shared_signal,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaLive;
use nativeview_ui::{Button, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};

const TEA: &str = "tea";

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReminderState {
    Idle,
    Asking,
    Set(u32),
    Cancelled,
    Dismissed,
    Denied,
    Unavailable,
}

#[component]
pub fn TeaReminder() -> impl View {
    let host = use_direct_host();
    let state = LocalSignal::new(ReminderState::Idle);
    let arm_count = Rc::new(Cell::new(0_u32));
    let pending = Rc::new(Cell::new(None::<u64>));
    let generation = Rc::new(Cell::new(0_u64));

    let asked = host.clone();
    let answer = SharedSignal::new(None::<(u64, Option<NotificationPermission>)>);
    let answered = use_shared_signal(&answer);
    let arm_done = Rc::clone(&arm_count);
    let pending_done = Rc::clone(&pending);
    let gen_done = Rc::clone(&generation);
    create_effect(move || {
        let Some((reply_gen, permission)) = answered.get() else {
            return;
        };
        if reply_gen != gen_done.get() {
            return;
        }
        pending_done.set(None);
        state.set(match permission {
            Some(NotificationPermission::Granted | NotificationPermission::Provisional) => {
                let reminder = NotificationRequest::new(TEA, "Your tea is ready")
                    .body("Take the leaves out now.")
                    .trigger(NotificationTrigger::delay_secs(5));
                let scheduled = asked
                    .client::<DirectNotificationsClient>()
                    .is_some_and(|notifications| notifications.schedule_or_show(reminder).is_ok());
                if scheduled {
                    let count = arm_done.get().saturating_add(1);
                    arm_done.set(count);
                    ReminderState::Set(count)
                } else {
                    arm_done.set(0);
                    ReminderState::Unavailable
                }
            }
            Some(NotificationPermission::Denied) => {
                arm_done.set(0);
                ReminderState::Denied
            }
            Some(NotificationPermission::NotDetermined) => {
                arm_done.set(0);
                ReminderState::Dismissed
            }
            None => {
                arm_done.set(0);
                ReminderState::Unavailable
            }
        });
    });

    {
        let host = host.clone();
        let pending = Rc::clone(&pending);
        let generation = Rc::clone(&generation);
        on_cleanup(move || {
            generation.set(generation.get().wrapping_add(1));
            if let Some(id) = pending.take()
                && let Some(notifications) = host.client::<DirectNotificationsClient>()
            {
                NotificationsAsyncBackend::cancel(&*notifications, id);
            }
        });
    }

    let remind = {
        let host = host.clone();
        let arm_count = Rc::clone(&arm_count);
        let pending = Rc::clone(&pending);
        let generation = Rc::clone(&generation);
        let answer = answer.clone();
        move |()| {
            let Some(notifications) = host.client::<DirectNotificationsClient>() else {
                arm_count.set(0);
                state.set(ReminderState::Unavailable);
                return;
            };
            if let Some(id) = pending.take() {
                NotificationsAsyncBackend::cancel(&*notifications, id);
            }
            let next_gen = generation.get().wrapping_add(1);
            generation.set(next_gen);
            state.set(ReminderState::Asking);
            answer.set(None);
            let answer = answer.clone();
            // Asks once. After that, the system answers with what was chosen.
            let id = notifications.request_permission(Box::new(move |result| {
                _ = answer.set(Some((next_gen, result.ok())));
            }));
            pending.set(id);
        }
    };

    let cancel = {
        let host = host.clone();
        let arm_count = Rc::clone(&arm_count);
        Callback::new(move |()| {
            if let Some(notifications) = host.client::<DirectNotificationsClient>() {
                let _ = notifications.cancel_notification(TEA);
            }
            arm_count.set(0);
            state.set(ReminderState::Cancelled);
        })
    };

    view! {
        Node(
            style: move || TypedStyle::col()
                .width_px(300.0)
                .max_width_pct(100.0)
                .gap(16.0)
                .padding(18.0)
                .radius(16.0)
                .border(1.0, use_theme().border.default)
                .background(use_theme().surface.subtle),
        ) {
            Node(style: TypedStyle::col().gap(4.0)) {
                Text(
                    "Green tea",
                    style: move || TypedStyle::new().font_size(20.0).font_weight(600).color(use_theme().text.primary),
                )
                Text(
                    move || match state.get() {
                        ReminderState::Idle => "Takes 5 seconds in this demo",
                        ReminderState::Asking => "Waiting for permission…",
                        ReminderState::Set(1) => "Set. You can look at something else now.",
                        ReminderState::Set(_) => "Reset for 5 seconds from now.",
                        ReminderState::Cancelled => "Reminder cancelled.",
                        ReminderState::Dismissed => "Allow notifications when asked to get the reminder",
                        ReminderState::Denied => "Allow notifications in the settings to get the reminder",
                        ReminderState::Unavailable => "Reminders do not work here",
                    },
                    test_id: "tea-status",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || TypedStyle::new().font_size(15.0).color(use_theme().text.secondary),
                )
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(8.0)) {
                Button(
                    label: "Remind me",
                    test_id: "tea-remind",
                    disabled: move || state.get() == ReminderState::Asking,
                    on_press: remind,
                )
                if matches!(state.get(), ReminderState::Set(_)) {
                    Button(
                        label: "Cancel",
                        test_id: "tea-cancel",
                        variant: ButtonVariant::Secondary,
                        on_press: cancel.clone(),
                    )
                }
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("notifications.rs"), "demo")
}

#[component]
pub fn ModuleNotificationsDemo() -> impl View {
    DemoPanel::new("pg-mod-notifications-root")
        .demo(TeaReminder::new())
        .build()
}
