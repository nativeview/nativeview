//! Compiled source for the code blocks on `docs/content/guides/ui-components.mdx`.

use nativeview_motion::content::{ContentTransition, TransitionText};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::media::MediaQuery;
use nativeview_ui::components::passage_links::{LinkSide, PassageLinks, use_passage_links};
use nativeview_ui::prelude::*;
use nativeview_ui::{AutoResizeTextarea, Avatar, AvatarGroup, Dial, DialMarker, DialPaint, ScrollAway};
use nativeview_view::{AnyView, Node, ScrollProps, Text, View, component, view};

// region: mount_surface
#[component]
pub fn ActionBarApp() -> impl View {
    view! {
        UiProvider {
            Row(gap: 8.0) {
                Button(label: "Save", variant: ButtonVariant::Primary)
                Button(label: "Cancel", variant: ButtonVariant::Secondary)
            }
        }
    }
}
// endregion: mount_surface

// region: provider
#[component]
pub fn App() -> impl View {
    view! {
        UiProvider {
            ToastProvider {
                SettingsScreen()
            }
        }
    }
}
// endregion: provider

// region: buttons
#[component]
pub fn ProjectActions() -> impl View {
    view! {
        Row(gap: 8.0) {
            Button(label: "Save", variant: ButtonVariant::Primary, on_press: move |()| save())
            Button(label: "Cancel", variant: ButtonVariant::Secondary, on_press: move |()| cancel())
            Button(label: "Delete project", variant: ButtonVariant::Destructive, on_press: move |()| delete())
        }
    }
}
// endregion: buttons

// region: form
#[component]
pub fn SettingsScreen() -> impl View {
    let name = Signal::new(String::from("Ada"));
    let notifications = Signal::new(true);

    view! {
        Card {
            Col(gap: 12.0) {
                Input(label: "Display name", value: name, on_change: move |text| name.set(text))
                Switch(
                    label: "Email notifications",
                    checked: notifications,
                    on_change: move |on| notifications.set(on),
                )
            }
        }
    }
}
// endregion: form

// region: fluid_slider
#[component]
pub fn AudioControls() -> impl View {
    let volume = Signal::new(65.0_f64);
    let balance = Signal::new(0.0_f64);
    let preset = Signal::new(50.0_f64);

    view! {
        Col(gap: 12.0) {
            Slider(
                value: volume,
                min: 0.0,
                max: 100.0,
                step: 0.0,
                style: SliderStyle::Fluid,
                label: "Volume",
                show_value: true,
                leading: AnyView::new(view! { Text("-") }),
                trailing: AnyView::new(view! { Text("+") }),
                on_change: move |v: f64| volume.set(v),
            )
            Slider(
                value: balance,
                min: -50.0,
                max: 50.0,
                step: 0.0,
                neutral_value: 0.0,
                style: SliderStyle::Fluid,
                label: "Balance",
                on_change: move |v: f64| balance.set(v),
            )
            Slider(
                value: preset,
                min: 0.0,
                max: 100.0,
                tick_count: 5u16,
                snap_to_ticks: true,
                style: SliderStyle::Fluid,
                label: "Level",
                on_change: move |v: f64| preset.set(v),
            )
        }
    }
}
// endregion: fluid_slider

// region: dialog
#[component]
pub fn DeleteProjectButton() -> impl View {
    let open = Signal::new(false);

    view! {
        Button(label: "Delete project", variant: ButtonVariant::Destructive, on_press: move |()| open.set(true))
        Dialog(
            open: open,
            title: "Delete this project?",
            description: "This removes all files and cannot be undone.",
            on_open_change: move |next| open.set(next),
        ) {
            Row(gap: 8.0) {
                Button(label: "Cancel", variant: ButtonVariant::Secondary, on_press: move |()| open.set(false))
                Button(label: "Delete", variant: ButtonVariant::Destructive, on_press: move |()| {
                    delete();
                    open.set(false);
                })
            }
        }
    }
}
// endregion: dialog

// region: docked_sheet
#[component]
pub fn ComposeDraft() -> impl View {
    let open = Signal::new(false);
    let has_draft = Signal::new(false);
    let subject = Signal::new(String::new());
    let dock = use_sheet_dock("mail-compose-draft");
    let title = move || {
        let s = subject.get();
        if s.trim().is_empty() { String::from("New message") } else { s }
    };

    view! {
        Button(
            test_id: "compose-btn",
            label: move || if has_draft.get() && !open.get() { "Resume draft" } else { "New message" },
            variant: ButtonVariant::Primary,
            on_press: move |()| { has_draft.set(true); open.set(true); },
        )
        if has_draft.get() {
            SheetDock(test_id: "compose-dock", dock: dock, floating: true, on_press: move |()| open.set(true)) {
                Text(title)
            }
        }
        Sheet(
            open: open, edge: SheetEdge::Bottom, dock: dock, title: title, close_label: "Discard",
            close_on_escape: false, close_on_backdrop: false,
            previous_focus: move || Some(if dock.is_docked() { "compose-dock" } else { "compose-btn" }),
            on_open_change: move |next| open.set(next),
            on_dock: move |()| has_draft.set(true),
            on_close: move |()| { has_draft.set(false); subject.set(String::new()); },
        ) {
            Col(gap: 12.0) {
                Input(label: "Subject", placeholder: "Quarterly update", value: subject, on_change: move |s| subject.set(s))
                Button(label: "Dock", variant: ButtonVariant::Secondary, on_press: move |()| dock.minimize())
            }
        }
    }
}
// endregion: docked_sheet

// region: toast
#[component]
pub fn SaveButton() -> impl View {
    let toast = use_toast();
    let archived = Signal::new(false);

    view! {
        Row(gap: 8.0) {
            Button(label: "Save", on_press: move |()| {
                let _ = toast.promise_keyed(
                    "save-doc",
                    save_async(),
                    "Saving changes...",
                    |_| ToastOptions::new("Changes saved").with_variant(ToastVariant::Success),
                    |err| {
                        ToastOptions::new("Save failed")
                            .with_description(*err)
                            .with_variant(ToastVariant::Danger)
                    },
                );
            })
            Button(
                label: move || if archived.get() { "Archived" } else { "Archive" },
                variant: ButtonVariant::Secondary,
                on_press: move |()| {
                    archived.set(true);
                    let _ = UndoToastBridge::push(toast, "Draft archived", move || {
                        archived.set(false);
                    });
                },
            )
        }
    }
}
// endregion: toast

// region: overlay_composition
#[component]
pub fn RichOverlaysDemo() -> impl View {
    let pop_open = Signal::new(false);
    let menu_open = Signal::new(false);
    let sheet_open = Signal::new(false);
    let wrap_lines = Signal::new(true);

    view! {
        Row(gap: 8.0) {
            PopoverAnchor(id: "profile-chip") {
                Popover(
                    open: pop_open,
                    trigger_label: "Account menu",
                    trigger: AnyView::new(Avatar::builder().name("Ada Lovelace").build()),
                    anchor_id: "profile-chip",
                    on_open_change: move |v| pop_open.set(v),
                ) {
                    { Node::new()
                        .child(PopoverArrow::builder().build())
                        .child(Text("Signed in as Ada")) }
                }
            }
            DropdownMenu(
                open: menu_open,
                trigger_label: "Editor options",
                items: move || vec![
                    MenuItem::heading("Display"),
                    MenuItem::checkbox("wrap", "Word wrap", wrap_lines.get()).shortcut("⌥Z"),
                    MenuItem::separator(),
                    MenuItem::new("delete", "Delete").destructive(true),
                ],
                on_open_change: move |v| menu_open.set(v),
                on_select: move |id| {
                    if id == "wrap" {
                        wrap_lines.set(!wrap_lines.get());
                    }
                },
            )
            Button(label: "Inspector", on_press: move |()| sheet_open.set(!sheet_open.get()))
        }
        Sheet(
            open: sheet_open,
            modal: false,
            edge: SheetEdge::Trailing,
            title: "Inspector",
            on_open_change: move |v| sheet_open.set(v),
        ) {
            Text("Edit properties while interacting with the list beside this sheet.")
        }
    }
}
// endregion: overlay_composition

// region: growing_field
#[component]
pub fn CommentField() -> impl View {
    let comment = LocalSignal::new(String::new());
    let anchor = LocalSignal::new(None::<TextSelectionRect>);

    AutoResizeTextarea::builder()
        .accessibility_label("Comment")
        .placeholder("Write a comment")
        .value(move || comment.get())
        .min_rows(2u16)
        .max_rows(6u16)
        .rect_query(TextRectQuery::LiveSelection)
        .on_selection_rect(move |rect: TextSelectionRect| anchor.set(Some(rect)))
        .on_change(move |text: String| comment.set(text))
        .build()
}
// endregion: growing_field

// region: pin_input
#[component]
pub fn VerifyEmailCode() -> impl View {
    let code = LocalSignal::new(String::new());
    let status = LocalSignal::new(PinInputStatus::Idle);

    view! {
        PinInput(
            label: "Verification code",
            length: 6,
            groups: PinInputGroupSpec::Uniform(3),
            variant: PinInputVariant::GroupedPills,
            value: move || Some(code.get()),
            status: status,
            on_value_change: move |next: String| code.set(next),
            on_complete: move |_submitted: String| status.set(PinInputStatus::Verifying),
        )
    }
}
// endregion: pin_input

// region: passage_links
/// One text, a paragraph per passage. The key says which paragraph of the other text belongs to it.
fn text_pane(links: PassageLinks, side: LinkSide, paragraphs: [&'static str; 2]) -> impl View {
    let rows: Vec<AnyView> = paragraphs
        .into_iter()
        .enumerate()
        .map(|(index, words)| {
            let key = format!("paragraph-{index}");
            let picked = key.clone();
            let row = Node::new().on_press(move |_| links.align(side, &picked)).child(Text(words));
            AnyView::new(links.passage(side, key, row))
        })
        .collect();
    let content = links.content(side, Node::new().style(TypedStyle::col()).child(rows));
    links.surface(side, Node::new().style(TypedStyle::col().flex_1().height_px(320.0)).child(content))
}

#[component]
pub fn Translation() -> impl View {
    let links = use_passage_links();

    Node::new()
        .style(TypedStyle::row().gap(24.0))
        .child(text_pane(links, LinkSide::Start, ["Good morning.", "How are you?"]))
        .child(text_pane(links, LinkSide::End, ["Guten Morgen.", "Wie geht es dir?"]))
}
// endregion: passage_links

// region: avatar
#[component]
pub fn Author() -> impl View {
    Node::new()
        .style(TypedStyle::row().gap(8.0))
        .child(Avatar::builder().name("Ada Lovelace").decorative(true).build())
        .child(Text("Ada Lovelace"))
}

#[component]
pub fn WhoIsHere() -> impl View {
    let here = LocalSignal::new(vec!["Ada Lovelace".into(), "Alan Turing".into()]);

    AvatarGroup::builder().names(move || here.get()).max(4).build()
}
// endregion: avatar

// region: scroll_away
#[component]
pub fn Article() -> impl View {
    let bars = ScrollAway::new().only(MediaQuery::max_width(700));

    Node::new()
        .style(TypedStyle::new().flex_col().height_pct(100.0).position_relative().overflow_clip())
        .child(bars.bar(0, Text("My article")))
        .child(
            Node::new()
                .with(ScrollProps::new())
                .style(move || bars.stop_below(TypedStyle::new().flex_grow(1.0).min_height_px(0.0)))
                .on_scroll(move |cx| bars.scrolled_to(cx.event().y()))
                .child(
                    Node::new()
                        .style(move || bars.room(TypedStyle::new(), 16.0))
                        .child(Text("A long text …")),
                ),
        )
}
// endregion: scroll_away

fn save() {}
async fn save_async() -> Result<(), &'static str> {
    nativeview_timer::sleep_ms(600).await;
    save();
    Ok(())
}
fn cancel() {}
fn delete() {}

// region: dial
#[component]
pub fn BatteryDial(percent: Signal<f32>) -> impl View {
    view! {
        Dial(
            value: percent,
            max: 100.0,
            size_px: 96.0,
            label: "Battery",
            value_text: move || format!("{:.0} percent", percent.get()),
            caption: AnyView::new(Text("%")),
        ) {
            {TransitionText::new(move || format!("{:.0}", percent.get()), ContentTransition::numeric())}
        }
    }
}
// endregion: dial

// region: dial_origin
#[component]
pub fn PriceDial(price: Signal<f32>, close: f32) -> impl View {
    view! {
        Dial(
            value: price,
            min: close * 0.9,
            max: close * 1.1,
            origin: Some(close),
            fill: move || Some(DialPaint::Solid(use_theme().status.success.solid)),
            fill_below: move || Some(DialPaint::Solid(use_theme().status.danger.solid)),
            marker: DialMarker::Dot,
            label: "Share price",
        )
    }
}
// endregion: dial_origin

// region: schedule_view
#[component]
pub fn TeamCalendar() -> impl View {
    let day = nativeview_i18n::CalendarDate { year: 2026, month: 6, day: 15 };
    let events = vec![
        ScheduleEvent::all_day_span(
            "sprint",
            "Release week",
            day,
            nativeview_i18n::CalendarDate { year: 2026, month: 6, day: 17 },
        ),
        ScheduleEvent::timed("review", "Design review", day, 600, 660)
            .tone(ScheduleTone::Accent),
    ];

    view! {
        TimeGridScheduleView(
            anchor_date: day,
            events: events,
            mode: ScheduleViewMode::Week,
        )
    }
}
// endregion: schedule_view

// region: cell_paint_grid
#[component]
pub fn AvailabilityMatrix() -> impl View {
    let brushes = vec![
        CellBrush::new(0, "Clear", Some('0'), CellPaintTone::Empty),
        CellBrush::new(1, "Available", Some('1'), CellPaintTone::Success),
        CellBrush::new(2, "Busy", Some('2'), CellPaintTone::Danger),
    ];

    view! {
        CellPaintGrid(
            rows: 5usize,
            cols: 7usize,
            brushes: brushes,
            row_labels: vec!["Mon".into(), "Tue".into(), "Wed".into(), "Thu".into(), "Fri".into()],
            col_labels: vec!["9a".into(), "10a".into(), "11a".into(), "12p".into(), "1p".into(), "2p".into(), "3p".into()],
        )
    }
}
// endregion: cell_paint_grid

// region: sidebar_glide
#[component]
pub fn WorkspaceShell() -> impl View {
    let active = Signal::new(Some(String::from("inbox")));

    SidebarLayout::builder()
        .active(move || active.get())
        .on_active_change(move |next| active.set(next))
        .default_expanded(vec![String::from("projects")])
        .indicator_style(SidebarIndicatorStyle::Elevated)
        .hover_style(SidebarHoverStyle::Glide)
        .sidebar(AnyView::new(
            Sidebar::builder()
                .children(AnyView::new(
                    SidebarBody::builder()
                        .children(AnyView::new((
                            SidebarItem::builder().value("inbox").label("Inbox").build(),
                            SidebarSubgroup::builder()
                                .value("projects")
                                .label("Projects")
                                .children(ChildrenFn::new(|| {
                                    AnyView::new((
                                        SidebarItem::builder().value("sso").label("SSO rollout").build(),
                                        SidebarItem::builder().value("billing").label("Billing revamp").build(),
                                    ))
                                }))
                                .build(),
                        )))
                        .build(),
                ))
                .build(),
        ))
        .content(AnyView::new(
            SidebarContent::builder()
                .children(AnyView::new(Text("Workspace")))
                .build(),
        ))
        .build()
}
// endregion: sidebar_glide

// region: data_table
#[component]
pub fn OrdersTable() -> impl View {
    let rows = LocalSignal::new(vec![
        ("ORD-1".to_owned(), "Ada".to_owned(), "Open".to_owned(), 120u32),
        ("ORD-2".to_owned(), "Lin".to_owned(), "Shipped".to_owned(), 84u32),
        ("ORD-3".to_owned(), "Noa".to_owned(), "Closed".to_owned(), 210u32),
    ]);
    let table = use_data_table(DataTableState::new(vec![
        ColumnSpec::new("id", "Order").width(100).pinned(true).hideable(false),
        ColumnSpec::new("customer", "Customer").width(180).priority(0),
        ColumnSpec::new("status", "Status").width(120).priority(1),
        ColumnSpec::new("total", "Total").width(120).priority(2),
    ]).with_selectable(true).with_editable(true));
    table.set_sort_comparator(move |col, a, b| rows.with(|l| match col {
        "customer" => l[a].1.cmp(&l[b].1),
        "status" => l[a].2.cmp(&l[b].2),
        "total" => l[a].3.cmp(&l[b].3),
        _ => l[a].0.cmp(&l[b].0),
    }));
    let statuses = ["Open", "Shipped", "Closed"];
    let rebuild_facets = move || {
        let active: Vec<usize> = (0..statuses.len()).filter(|&v| table.is_facet_selected(0, v)).collect();
        let mut eng = FacetFilterEngine::new(rows.with(Vec::len), vec![FacetDef::new("status", "Status", statuses)], |r, _| rows.with(|l| statuses.iter().position(|s| *s == l[r].2)));
        for v in active { let _ = eng.toggle_value(0, v); }
        table.set_facets(eng);
    };
    rebuild_facets();
    let exported = LocalSignal::new(String::from("Select rows to export"));
    view! {
        DataTable(
            table: table, row_count: 3usize, show_facet_bar: true, show_column_controls: true,
            edit_value: move |(rk, col): (String, String)| {
                let i: usize = rk.strip_prefix("row-").and_then(|s| s.parse().ok()).unwrap_or(0);
                rows.with(|l| match col.as_str() { "id" => l[i].0.clone(), "customer" => l[i].1.clone(), "status" => l[i].2.clone(), _ => l[i].3.to_string() })
            },
            validate_edit: move |(_, col, val): (String, String, String)| if col == "total" && val.trim().parse::<u32>().is_err() { Err("Total must be a whole number".to_owned()) } else { Ok(()) },
            on_action: move |a: DataTableAction| if let DataTableAction::EditCommitted { row_key, col_id, value } = a {
                if let Some(i) = row_key.strip_prefix("row-").and_then(|s| s.parse::<usize>().ok()) {
                    rows.with_mut(|l| if let Some(r) = l.get_mut(i) { match col_id.as_str() { "id" => r.0 = value, "customer" => r.1 = value, "status" => r.2 = value, "total" => if let Ok(n) = value.trim().parse() { r.3 = n; }, _ => {} } });
                    if col_id == "status" { rebuild_facets(); } else { table.refresh_rows(); }
                }
            },
            render_footer: move |()| AnyView::new(Text(move || exported.get())),
            bulk_actions: ChildrenFn::new(move || AnyView::new(view! {
                Button(label: "Export selected CSV", variant: ButtonVariant::Secondary, on_press: move |()| {
                    exported.set(table.export_displayed_csv(true, |r, c| rows.with(|l| match c { 0 => l[r].0.clone(), 1 => l[r].1.clone(), 2 => l[r].2.clone(), _ => format!("${}", l[r].3) }), &CsvExportOptions::excel_for_locale("en-US")));
                })
            })),
            render_cell: move |ctx: DataTableCellContext| AnyView::new(Text(move || ctx.data_row.map_or_else(String::new, |r| rows.with(|l| match ctx.col_spec_index { 0 => l[r].0.clone(), 1 => l[r].1.clone(), 2 => l[r].2.clone(), _ => format!("${}", l[r].3) })))),
        )
    }
}
// endregion: data_table

// region: standard_controls
#[component]
pub fn AccountSafetyPanel() -> impl View {
    let password = LocalSignal::new(String::new());
    let confirm_open = LocalSignal::new(false);
    let align = LocalSignal::new(String::from("start"));
    let crumbs = vec![
        BreadcrumbItem::new("Workspace").href("/"),
        BreadcrumbItem::new("Settings").href("/settings"),
        BreadcrumbItem::new("Security"),
    ];

    view! {
        Col(gap: 12.0) {
            SkipLink(target_id: "security-main")
            Breadcrumb(items: crumbs),
            {
                Node::new()
                    .debug_id("security-main")
                    .aria(nativeview_view::AriaProps::new().role(nativeview_tables::tables::AriaRole::Main))
                    .with(nativeview_ui::parts::InteractionProps::new().focusable(true).tab_index(-1i16))
                    .child(view! {
                        Col(gap: 12.0) {
                            Row(gap: 8.0) {
                                Spinner(size: SpinnerSize::Sm, label: "Checking status", show_label: true)
                                Skeleton(variant: SkeletonVariant::Text, lines: 2usize)
                            }
                            ToggleGroup(
                                value: move || Some(align.get()),
                                on_value_change: move |next: String| align.set(next),
                                accessibility_label: "Text alignment",
                            ) {
                                ToggleGroupItem(value: "start", label: "Start")
                                ToggleGroupItem(value: "center", label: "Center")
                                ToggleGroupItem(value: "end", label: "End")
                            }
                            PasswordInput(
                                label: "Current password",
                                value: move || password.get(),
                                on_change: move |next: String| password.set(next),
                            )
                            LinkifiedText(text: "Security guidelines live at https://nativeview.org/docs or security@nativeview.org.")
                            Row(gap: 8.0) {
                                HoldToConfirm(label: "Hold to revoke keys", on_confirm: move |()| delete())
                                Button(
                                    label: "Delete workspace",
                                    variant: ButtonVariant::Destructive,
                                    on_press: move |()| confirm_open.set(true),
                                )
                            }
                            EmptyState(title: "No active tokens", description: "Create a token to access the API.")
                        }
                    })
            }
            AlertDialog(
                open: confirm_open,
                title: "Delete workspace?",
                description: "This removes every project permanently.",
                destructive: true,
                on_confirm: move |()| delete(),
                on_open_change: move |open: bool| confirm_open.set(open),
            )
        }
    }
}
// endregion: standard_controls

// region: scroll_area
#[component]
pub fn WorkspaceSplitScroll() -> impl View {
    use nativeview_tables::tables::ScrollAxes;
    let mut rows = Node::new().style(TypedStyle::col().gap(6.0));
    for i in 1..=12 { rows = rows.child(Node::new().style(TypedStyle::row().padding_y(8.0)).child(Text(format!("Channel {i}")))); }
    let list = ScrollArea::builder().axes(ScrollAxes::Vertical).scrollbars(ScrollAreaScrollbar::ThinOverlay)
        .fading_edge_length(20.0).scroll_padding(8.0).nv_style(TypedStyle::new().height_px(220.0)).children(AnyView::new(rows)).build();
    SplitPane::builder().orientation(Orientation::Horizontal).initial_ratio(0.35)
        .min_primary(SplitBound::Pixels(180.0)).min_secondary(SplitBound::Pixels(240.0))
        .primary(AnyView::new(list)).secondary(AnyView::new(Text("Detail view"))).build()
}
// endregion: scroll_area

// region: fading_scroll_edges
#[component]
pub fn ActivityFeedCard() -> impl View {
    use nativeview_tables::tables::ScrollAxes;
    let tabs = ["Overview", "Deployments", "Analytics", "Domains", "Integrations", "Webhooks", "Billing", "Audit log"];
    let events = [
        ("Production release v2.14.0", "2m ago"),
        ("Rotated webhook signing key", "18m ago"),
        ("Verified custom domain docs.acme.dev", "1h ago"),
        ("Updated rate limit to 1,200 req/min", "3h ago"),
        ("Invited Maya Lin to Engineering", "5h ago"),
        ("Enabled regional edge cache in fra1", "Yesterday"),
        ("Exported monthly invoice PDF", "2d ago"),
        ("Archived preview branch feat/auth", "3d ago"),
    ];
    let mut feed = Node::new().class(tw!("flex-col gap-2 py-1"));
    for (title, time) in events {
        feed = feed.child(
            Node::new()
                .class(tw!("flex-row items-center justify-between gap-3 rounded-md border border-border/70 bg-surface/80 px-3 py-2"))
                .child(Text(title).class(tw!("text-sm font-medium text-foreground")))
                .child(Text(time).class(tw!("shrink-0 text-xs text-muted-foreground"))),
        );
    }
    let triggers: Vec<AnyView> = tabs
        .into_iter()
        .map(|label| {
            AnyView::new(
                TabTrigger::builder()
                    .value(label.to_ascii_lowercase())
                    .children(AnyView::new(Text(label)))
                    .build(),
            )
        })
        .collect();
    Node::new()
        .class(tw!("flex-col gap-3 rounded-xl border border-border p-4"))
        .child(
            TabsRoot::builder()
                .default_value("overview")
                .has_panels(false)
                .children(AnyView::new(
                    TabList::builder()
                        .variant(TabListVariant::Plain)
                        .scrollable(true)
                        .fading_edge_length(24.0)
                        .class(tw!("bg-transparent border-transparent"))
                        .children(AnyView::new(triggers))
                        .build(),
                ))
                .build(),
        )
        .child(
            ScrollArea::builder()
                .axes(ScrollAxes::Vertical)
                .scrollbars(ScrollAreaScrollbar::ThinOverlay)
                .fading_edge_length(24.0)
                .scroll_padding(24.0)
                .class(tw!("w-full h-[210px]"))
                .children(AnyView::new(feed))
                .build(),
        )
}
// endregion: fading_scroll_edges
