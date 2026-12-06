//! Issue Board view (`ActiveView::Board`) built on shared `nativeview-ui` primitives (`TabsRoot`,
//! `TabList`, `TabTrigger`, `Input`, `Button`, `Card`, `Badge`) with live search, custom issue
//! composer, and scrollable task cards with PNG avatar `Image`s.
//!
//! [`BoardView`] subscribes to the `board` domain and [`BoardComposer`] to `board_draft`, so
//! typing updates ONLY the composer; each [`TaskCard`] receives a fine-grained `ReadSignal` so a
//! status change updates one card without remounting siblings.

use nativeview_abi::ColorRgba;
use nativeview_app::use_direct_host;
use nativeview_reactive::{Memo, ReadSignal};
use nativeview_style::TypedStyle;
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
use crate::ui::style::{
    StudioStyle, StudioStyleExt, fixed_dims, pressable_mod, row_between, row_center, scroll_mod,
    text_style, use_studio_style,
};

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

/// Typed style of a 34px board action button.
fn board_button_style(s: &StudioStyle, width: u32, active: bool) -> TypedStyle {
    s.compact_control(
        fixed_dims(width as f32, 34.0),
        2,
        s.m.button_radius,
        Some(active),
    )
}

/// New-issue composer: the only board part subscribed to `board_draft`.
#[component]
fn BoardComposer() -> impl View {
    let store = use_studio();
    let host = use_direct_host();
    let host_sub = host.clone();

    view! {
        Node(style: row_center(5.0).width_pct(100.0).flex_shrink(0.0)) {
            Node(style: TypedStyle::new().flex_1()) {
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
                nv_style: move || board_button_style(&use_studio_style(), 56, true),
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

    let tab_style = move |flt: BoardFilter, pill_w: u32| {
        let s = use_studio_style();
        let active = store.board.with(|b| b.board_filter == flt);
        TypedStyle::new()
            .width_px(pill_w as f32)
            .height_px(26.0)
            .flex_shrink(0.0)
            .stretch_col()
            .padding_xy(2.0, 0.0)
            .bg(if active {
                s.t.status.accent.subtle
            } else {
                s.t.surface.base
            })
            .radius(s.m.pill_radius as f32)
            .outline(s.control(active))
    };

    view! {
        TabsRoot(
            value: move || Some(filter_key(store.board.with(|b| b.board_filter))),
            id_prefix: "board-filter",
            nv_style: TypedStyle::new().width_pct(100.0).flex_shrink(0.0).gap(0.0),
            on_change: move |next: String| {
                let flt = parse_filter(&next);
                store.update(|st| st.set_board_filter(flt));
            },
        ) {
            TabList(
                accessibility_label: "Board issue filter",
                nv_style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_shrink(0.0)
                        .gap(6.0)
                        .padding(0.0)
                        .bg(ColorRgba::TRANSPARENT)
                        .radius(0.0)
                        .outline(s.row())
                },
            ) {
                TabTrigger(
                    value: "all",
                    test_id: "filter-all",
                    nv_style: move || tab_style(BoardFilter::All, 68),
                ) {
                    Text(move || format!("All ({})", counts.get().0))
                }
                TabTrigger(
                    value: "active",
                    test_id: "filter-active",
                    nv_style: move || tab_style(BoardFilter::Active, 78),
                ) {
                    Text(move || {
                        let (total, done) = counts.get();
                        format!("Active ({})", total - done)
                    })
                }
                TabTrigger(
                    value: "done",
                    test_id: "filter-done",
                    nv_style: move || tab_style(BoardFilter::Done, 70),
                ) {
                    Text(move || format!("Done ({})", counts.get().1))
                }
            }
        }

        Node(
            style: move || {
                let s = use_studio_style();
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_shrink(0.0)
                    .flex_col()
                    .gap(5.0)
                    .outline(s.row())
            },
        ) {
            Node(style: row_center(5.0).width_pct(100.0).flex_shrink(0.0)) {
                Node(style: TypedStyle::new().flex_1()) {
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
                                nv_style: move || board_button_style(&use_studio_style(), 48, false),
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
            style: move || {
                let s = use_studio_style();
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_1()
                    .flex_col()
                    .gap(s.m.list_gap as f32)
                    .outline(s.row())
            },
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
            nv_style: move || {
                let s = use_studio_style();
                let focused = store.board.with(|b| b.focused_task_id == Some(tid));
                let card = s.card();
                let (border_w, border_c) = if focused {
                    (2.0, s.t.status.accent.text)
                } else {
                    (card.width as f32, card.color)
                };
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_shrink(0.0)
                    .padding(s.m.card_pad as f32)
                    .gap(s.m.card_gap as f32)
                    .bg(s.t.surface.raised)
                    .radius(s.m.card_radius as f32)
                    .border(border_w, border_c)
            },
        ) {
            Node(style: move || row_between().outline(use_studio_style().row())) {
                Node(
                    test_id: format!("task-open-{tid}"),
                    with: pressable_mod(),
                    style: row_center(6.0),
                    on_press: move |_| {
                        store.update(|st| {
                            let _ = st.navigate_to(StudioRoute::Task { id: tid });
                        });
                    },
                ) {
                    Badge(
                        label: move || task.with(|t| t.priority.label()),
                        variant: move || task.with(|t| priority_badge_variant(t.priority)),
                        nv_style: move || {
                            let s = use_studio_style();
                            TypedStyle::new()
                                .width_px(30.0)
                                .height_px(20.0)
                                .flex_shrink(0.0)
                                .stretch_col()
                                .padding_xy(2.0, 0.0)
                                .radius(s.m.pill_radius as f32)
                        },
                    )
                    Text(
                        move || task.with(|t| t.key.clone()),
                        style: move || text_style(use_studio_style().t.text.tertiary, 11.0),
                    )
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: format!("task-status-{tid}"),
                    nv_style: move || {
                        let s = use_studio_style();
                        let status = task.with(|t| t.status);
                        let tone = task_status_tone(&s.t, status);
                        let st_border = if s.xray() {
                            s.row().color
                        } else {
                            tone.border
                        };
                        s.compact_control(fixed_dims(92.0, 24.0), 2, s.m.pill_radius, None)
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
                style: move || text_style(use_studio_style().t.text.primary, 12.0),
            )
            Node(style: row_center(6.0).width_pct(100.0).flex_shrink(0.0)) {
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
                    style: move || text_style(use_studio_style().t.text.tertiary, 11.0),
                )
            }
        }
    }
}
