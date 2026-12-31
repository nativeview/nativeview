//! Issue Board view (`ActiveView::Board`) built on shared `nativeview-ui` primitives (`TabsRoot`,
//! `TabList`, `TabTrigger`, `Input`, `Button`, `Card`, `Badge`) with live search, custom issue
//! composer, and scrollable task cards with PNG avatar `Image`s.
//!
//! [`BoardView`] subscribes to the `board` domain and [`BoardComposer`] to `board_draft`, so
//! typing updates ONLY the composer; each [`TaskCard`] receives a fine-grained `ReadSignal` so a
//! status change updates one card without remounting siblings.

use nativeview_app::use_direct_host;
use nativeview_reactive::{Memo, ReadSignal};
use nativeview_style::{cn, tw, StyleSpec, TypedStyle};
use nativeview_ui::parts::InteractionProps;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Image, ImageFit,
    Input, TabList, TabTrigger, TabsRoot,
};
use nativeview_view::{For, Show, View, component, view};

use crate::assets::avatar_for_author;
use crate::direct_host;
use crate::routes::StudioRoute;
use crate::state::{BoardFilter, Priority, TaskItem, TaskStatus, filter_tasks};
use crate::theme::task_status_tone;
use crate::ui::store::use_studio;
use crate::ui::style::{pressable_mod, scroll_mod, studio_control_class, use_studio_style};

fn filter_key(filter: BoardFilter) -> &'static str {
    match filter {
        BoardFilter::All => "all",
        BoardFilter::Active => "active",
        BoardFilter::Done => "done",
    }
}

fn parse_filter(val: &str) -> BoardFilter {
    match val {
        "active" => BoardFilter::Active,
        "done" => BoardFilter::Done,
        _ => BoardFilter::All,
    }
}

fn priority_badge_variant(priority: Priority) -> BadgeVariant {
    [BadgeVariant::Danger, BadgeVariant::Warning, BadgeVariant::Accent][priority as usize]
}

fn board_button_class(active: bool) -> StyleSpec {
    cn((
        tw!("h-[34px] min-h-[34px] shrink-0 px-0.5"),
        studio_control_class(active, false),
    ))
}

/// New-issue composer: the only board part subscribed to `board_draft`.
#[component]
fn BoardComposer() -> impl View {
    let store = use_studio();
    let host = use_direct_host();
    let host_sub = host.clone();

    view! {
        Node(class: "w-full shrink-0 flex-row items-center gap-[5px]") {
            Node(class: "flex-1") {
                Input(
                    test_id: "board-new-task-input",
                    placeholder: "New custom issue title...",
                    value: move || store.board_draft.with(|d| d.new_task_draft.clone()),
                    accessibility_label: "New issue title",
                    on_change: move |txt: String| store.update(|st| st.set_new_task_draft(txt)),
                    on_submit: move |_: String| {
                        if store.update(|st| st.submit_new_task_draft()) {
                            let services = store.services();
                            direct_host::haptic_confirm_batch(
                                Some(&host_sub),
                                Some(services.slots()),
                            );
                        }
                    },
                )
            }
            Button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                test_id: "board-new-task-submit",
                class: cn((tw!("w-[56px]"), board_button_class(true))),
                nv_style: move || use_studio_style().xray_control(),
                on_press: move |()| {
                    if store.update(|st| st.submit_new_task_draft()) {
                        let services = store.services();
                        direct_host::haptic_confirm_batch(Some(&host), Some(services.slots()));
                    }
                },
            ) {
                Text("+ Add")
            }
        }
    }
}

#[component]
pub(crate) fn BoardView() -> impl View {
    let store = use_studio();
    let counts = Memo::new(move || {
        store.board.with(|b| {
            let total = b.tasks.len();
            let done = b
                .tasks
                .iter()
                .filter(|t| t.status == TaskStatus::Done)
                .count();
            (total, done)
        })
    });

    let tab_class = move |flt: BoardFilter| {
        let active = store.board.with(|b| b.board_filter == flt);
        cn((
            tw!("h-[26px] shrink-0 flex-col justify-center items-stretch px-2 py-0 rounded-full border"),
            if active {
                tw!("bg-accent border-accent-foreground")
            } else {
                tw!("bg-surface border-border")
            },
        ))
    };
    let tab_style = |pill_w: u32| {
        move || {
            let mut st = TypedStyle::new().min_width_px(pill_w as f32);
            st.merge(&use_studio_style().xray_control());
            st
        }
    };

    view! {
        TabsRoot(
            value: move || Some(filter_key(store.board.with(|b| b.board_filter))),
            id_prefix: "board-filter",
            class: "w-full shrink-0 gap-0",
            on_change: move |next: String| {
                let flt = parse_filter(&next);
                store.update(|st| st.set_board_filter(flt));
            },
        ) {
            TabList(
                accessibility_label: "Board issue filter",
                class: "w-full shrink-0 gap-1.5 p-0 bg-transparent rounded-none",
                nv_style: move || use_studio_style().xray_row(),
            ) {
                TabTrigger(
                    value: "all",
                    test_id: "filter-all",
                    class: move || tab_class(BoardFilter::All),
                    nv_style: tab_style(68),
                ) {
                    Text(move || format!("All ({})", counts.get().0))
                }
                TabTrigger(
                    value: "active",
                    test_id: "filter-active",
                    class: move || tab_class(BoardFilter::Active),
                    nv_style: tab_style(78),
                ) {
                    Text(move || {
                        let (total, done) = counts.get();
                        format!("Active ({})", total - done)
                    })
                }
                TabTrigger(
                    value: "done",
                    test_id: "filter-done",
                    class: move || tab_class(BoardFilter::Done),
                    nv_style: tab_style(70),
                ) {
                    Text(move || format!("Done ({})", counts.get().1))
                }
            }
        }

        Node(
            class: "w-full shrink-0 flex-col gap-[5px]",
            style: move || use_studio_style().xray_row(),
        ) {
            Node(class: "w-full shrink-0 flex-row items-center gap-[5px]") {
                Node(class: "flex-1") {
                    Input(
                        test_id: "board-search-input",
                        placeholder: "Filter issues...",
                        value: move || store.board.with(|b| b.board_search_query.clone()),
                        accessibility_label: "Filter board issues",
                        on_change: move |q: String| {
                            store.update(|st| st.set_board_search_query(q));
                        },
                    )
                }
                {Show::new(
                    move || store.board.with(|b| !b.board_search_query.is_empty()),
                    move || {
                        view! {
                            Button(
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                test_id: "board-search-clear",
                                with: || InteractionProps::new().keep_focus_on_press(true),
                                class: cn((tw!("w-[48px]"), board_button_class(false))),
                                nv_style: move || use_studio_style().xray_control(),
                                on_press: move |()| store.update(|st| st.set_board_search_query("")),
                            ) {
                                Text("Clear")
                            }
                        }
                    },
                )}
            }
            BoardComposer()
        }

        Node(
            with: scroll_mod(),
            class: "w-full flex-1 flex-col gap-2",
            style: move || use_studio_style().xray_row(),
        ) {
            {For::new(
                move || {
                    store.board.with(|b| {
                        filter_tasks(&b.tasks, b.board_filter, &b.board_search_query)
                            .cloned()
                            .collect::<Vec<TaskItem>>()
                    })
                },
                |task: &TaskItem| task.id,
                |task_sig| view! { TaskCard(task: task_sig) },
            )}
        }
    }
}

/// One issue card; updates reactively when its task, focus, or the style changes.
#[component]
fn TaskCard(task: ReadSignal<TaskItem>) -> impl View {
    let store = use_studio();
    let initial = task.peek();
    let tid = initial.id;
    let avatar_src = avatar_for_author(&initial.assignee);

    view! {
        Card(
            variant: CardVariant::Elevated,
            padding: move || use_studio_style().m.card_pad as f32,
            gap: move || use_studio_style().m.card_gap as f32,
            class: move || {
                let focused = store.board.with(|b| b.focused_task_id == Some(tid));
                cn((
                    tw!("w-full shrink-0 bg-card rounded-lg"),
                    if focused {
                        tw!("border-2 border-accent-foreground")
                    } else {
                        tw!("border border-border")
                    },
                ))
            },
            nv_style: move || {
                let focused = store.board.with(|b| b.focused_task_id == Some(tid));
                if focused {
                    TypedStyle::new()
                } else {
                    use_studio_style().xray_card()
                }
            },
        ) {
            Node(
                class: "w-full shrink-0 flex-row justify-between items-center",
                style: move || use_studio_style().xray_row(),
            ) {
                Node(
                    test_id: format!("task-open-{tid}"),
                    with: pressable_mod(),
                    class: "flex-row items-center gap-1.5",
                    on_press: move |_| {
                        store.update(|st| {
                            let _ = st.navigate_to(StudioRoute::Task { id: tid });
                        });
                    },
                ) {
                    Badge(
                        label: move || task.with(|t| t.priority.label()),
                        variant: move || task.with(|t| priority_badge_variant(t.priority)),
                        class: "w-[30px] h-5 shrink-0 flex-col justify-center items-stretch px-0.5 py-0 rounded-full",
                    )
                    Text(
                        move || task.with(|t| t.key.clone()),
                        class: "text-[11px] text-muted-foreground",
                    )
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: format!("task-status-{tid}"),
                    class: "w-[92px] h-6 min-h-6 shrink-0 flex-col justify-center items-stretch px-0.5 py-0 rounded-full",
                    nv_style: move || {
                        let s = use_studio_style();
                        let status = task.with(|t| t.status);
                        let tone = task_status_tone(&s.t, status);
                        let st_border = if s.xray() {
                            s.row().color
                        } else {
                            tone.border
                        };
                        TypedStyle::new()
                            .bg(tone.subtle)
                            .border(1.0, st_border)
                    },
                    on_press: move |()| store.update(|st| st.cycle_task_status(tid)),
                ) {
                    Text(move || task.with(|t| t.status.label()))
                }
            }
            Text(
                move || task.with(|t| t.title.clone()),
                class: "text-[12px] text-foreground",
            )
            Node(class: "w-full shrink-0 flex-row items-center gap-1.5") {
                Image(
                    test_id: format!("task-avatar-{tid}"),
                    src: avatar_src,
                    alt: move || Some(task.with(|t| t.assignee.clone())),
                    fit: ImageFit::Cover,
                    accessibility_label: move || {
                        Some(task.with(|t| format!("Assignee avatar {}", t.assignee)))
                    },
                    nv_style: move || {
                        let s = use_studio_style();
                        TypedStyle::new()
                            .width_px(18.0)
                            .height_px(18.0)
                            .flex_shrink(0.0)
                            .radius(9.0)
                            .border(1.0, s.t.border.default)
                    },
                )
                Text(
                    move || task.with(|t| format!("{} | {}", t.assignee, t.tag)),
                    class: "text-[11px] text-muted-foreground",
                )
            }
        }
    }
}
