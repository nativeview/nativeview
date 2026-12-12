//! Extended starter blocks: app shells, data tables, AI chat threads, file dropzones, and command
//! dialogs (`dashboard-shell`, `data-table-view`, `ai-chat-thread`, `file-dropzone`, `command-dialog`).

pub(crate) const DASHBOARD_SHELL_BLOCK: &str = r#"//! Starter block: KPI dashboard workspace (`dashboard-shell`).
//! Composes copy-in `sidebar-shell`, `card`, and `badge`.

use nativeview_style::tw;
use nativeview_view::{component, AnyView, Node, Text, View};

use super::sidebar_shell::SidebarShell;
use super::super::badge::Badge;
use super::super::card::{Card, CardContent, CardDescription, CardHeader, CardTitle};

/// One summary metric card rendered in the dashboard KPI row.
#[derive(Debug, Clone)]
pub struct DashboardMetric {
    pub label: String,
    pub value: String,
    pub delta: String,
}

#[component]
pub fn DashboardShell(
    title: String,
    metrics: Vec<DashboardMetric>,
    sidebar: AnyView,
    body: AnyView,
) -> impl View {
    let mut kpi_row = Node::new()
        .data_slot("dashboard-kpis")
        .class(tw!("flex-row flex-wrap gap-4 w-full"));
    for m in metrics {
        kpi_row = kpi_row.child(
            Card::builder()
                .class(tw!("flex-1 min-w-0"))
                .children(AnyView::new(
                    Node::new()
                        .class(tw!("flex-col gap-2"))
                        .child(
                            CardHeader::builder()
                                .children(AnyView::new(
                                    Node::new()
                                        .class(tw!("flex-row items-center justify-between gap-2"))
                                        .child(
                                            CardDescription::builder()
                                                .children(AnyView::new(Text(m.label)))
                                                .build(),
                                        )
                                        .child(
                                            Badge::builder()
                                                .children(AnyView::new(Text(m.delta)))
                                                .build(),
                                        ),
                                ))
                                .build(),
                        )
                        .child(
                            CardContent::builder()
                                .children(AnyView::new(
                                    CardTitle::builder()
                                        .children(AnyView::new(Text(m.value)))
                                        .build(),
                                ))
                                .build(),
                        ),
                ))
                .build(),
        );
    }

    let main_content = AnyView::new(
        Node::new()
            .data_slot("dashboard-main")
            .class(tw!("flex-col gap-6 w-full"))
            .child(Text(title).class(tw!("text-2xl font-bold text-foreground")))
            .child(kpi_row)
            .child(body),
    );

    SidebarShell::builder()
        .sidebar(sidebar)
        .content(main_content)
        .build()
}
"#;

pub(crate) const DATA_TABLE_VIEW_BLOCK: &str = r#"//! Starter block: Searchable data-table view (`data-table-view`).
//! Composes copy-in `card`, `input`, `badge`, and `button`.

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_view::{component, AnyView, Node, Text, View};

use super::super::badge::Badge;
use super::super::button::Button;
use super::super::card::{Card, CardContent, CardHeader, CardTitle};
use super::super::input::Input;

/// One row displayed in [`DataTableView`].
#[derive(Debug, Clone)]
pub struct DataTableRow {
    pub id: String,
    pub name: String,
    pub status: String,
    pub metric: String,
}

#[component]
pub fn DataTableView(
    title: String,
    rows: Vec<DataTableRow>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<String>>,
) -> impl View {
    let query = LocalSignal::new(String::new());

    let mut list = Node::new()
        .data_slot("data-table-rows")
        .class(tw!("flex-col gap-2 w-full"));
    for row in rows {
        let row_id = row.id.clone();
        let mut action = Button::builder().children(AnyView::new(Text("Inspect")));
        if let Some(cb) = on_select {
            action = action.on_press(Callback::new(move |()| {
                let _ = cb.try_call(row_id.clone());
            }));
        }
        list = list.child(
            Node::new()
                .data_slot("data-table-row")
                .class(tw!("flex-row items-center justify-between gap-3 rounded-md border border-border bg-background px-3 py-2"))
                .child(Text(row.name).class(tw!("text-sm font-medium text-foreground flex-1")))
                .child(Badge::builder().children(AnyView::new(Text(row.status))).build())
                .child(Text(row.metric).class(tw!("text-xs text-muted-foreground")))
                .child(action.build()),
        );
    }

    Card::builder()
        .class(tw!("w-full"))
        .children(AnyView::new(
            Node::new()
                .class(tw!("flex-col gap-4"))
                .child(
                    CardHeader::builder()
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-row items-center justify-between gap-3"))
                                .child(CardTitle::builder().children(AnyView::new(Text(title))).build())
                                .child(
                                    Input::builder()
                                        .placeholder("Filter rows...")
                                        .on_change(Callback::new(move |v| query.set(v)))
                                        .build(),
                                ),
                        ))
                        .build(),
                )
                .child(
                    CardContent::builder()
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-col gap-2"))
                                .child(
                                    Text(move || {
                                        let q = query.get();
                                        if q.is_empty() {
                                            "Showing all records".to_owned()
                                        } else {
                                            format!("Active filter: {q}")
                                        }
                                    })
                                    .class(tw!("text-xs text-muted-foreground")),
                                )
                                .child(list),
                        ))
                        .build(),
                ),
        ))
        .build()
}
"#;

pub(crate) const AI_CHAT_THREAD_BLOCK: &str = r#"//! Starter block: AI-agent / assistant chat thread (`ai-chat-thread`).
//! Composes copy-in `card`, `badge`, `input`, and `button`.

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_view::{component, AnyView, Node, Text, View};

use super::super::badge::Badge;
use super::super::button::Button;
use super::super::card::{Card, CardContent, CardFooter, CardHeader, CardTitle};
use super::super::input::Input;

/// One message turn rendered in [`AiChatThread`].
#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub role: String,
    pub text: String,
}

#[component]
pub fn AiChatThread(
    #[prop(default = "Assistant".to_owned())] title: String,
    #[prop(default = false)] streaming: bool,
    messages: Vec<ChatMessage>,
    #[prop(optional, strip_option, into)] on_send: Option<Callback<String>>,
) -> impl View {
    let draft = LocalSignal::new(String::new());

    let mut transcript = Node::new()
        .data_slot("ai-chat-transcript")
        .class(tw!("flex-col gap-3 w-full"));
    for msg in messages {
        transcript = transcript.child(
            Node::new()
                .data_slot("ai-chat-message")
                .class(tw!("flex-col gap-1 rounded-lg border border-border bg-surface p-3"))
                .child(Badge::builder().children(AnyView::new(Text(msg.role))).build())
                .child(Text(msg.text).class(tw!("text-sm text-foreground"))),
        );
    }

    let status_label = if streaming { "Streaming" } else { "Ready" };
    let mut send_btn = Button::builder().children(AnyView::new(Text("Send")));
    if let Some(cb) = on_send {
        send_btn = send_btn.on_press(Callback::new(move |()| {
            let text = draft.get();
            if !text.trim().is_empty() {
                let _ = cb.try_call(text);
                draft.set(String::new());
            }
        }));
    }

    Card::builder()
        .class(tw!("w-full max-w-2xl"))
        .children(AnyView::new(
            Node::new()
                .class(tw!("flex-col gap-4"))
                .child(
                    CardHeader::builder()
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-row items-center justify-between gap-2"))
                                .child(CardTitle::builder().children(AnyView::new(Text(title))).build())
                                .child(Badge::builder().children(AnyView::new(Text(status_label))).build()),
                        ))
                        .build(),
                )
                .child(CardContent::builder().children(AnyView::new(transcript)).build())
                .child(
                    CardFooter::builder()
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-row items-center gap-2 w-full"))
                                .child(
                                    Input::builder()
                                        .placeholder("Ask anything...")
                                        .on_change(Callback::new(move |v| draft.set(v)))
                                        .build(),
                                )
                                .child(send_btn.build()),
                        ))
                        .build(),
                ),
        ))
        .build()
}
"#;

pub(crate) const FILE_DROPZONE_BLOCK: &str = r#"//! Starter block: Accessible file upload dropzone (`file-dropzone`).
//! Composes `nativeview_primitives::dropzone` with copy-in `card`, `badge`, and `button`.

use nativeview_primitives::dropzone::{DropzoneRoot, DropzoneState};
use nativeview_reactive::Callback;
use nativeview_style::tw;
use nativeview_view::{component, AnyView, Node, Text, View};

use super::super::badge::Badge;
use super::super::button::Button;
use super::super::card::{Card, CardContent};

#[component]
pub fn FileDropzone(
    #[prop(default = "Drop files here or browse".to_owned())] prompt: String,
    #[prop(optional, strip_option, into)] on_files: Option<Callback<Vec<String>>>,
) -> impl View {
    let state = DropzoneState::new();
    let clear_state = state;

    Card::builder()
        .class(tw!("w-full max-w-lg"))
        .children(AnyView::new(
            CardContent::builder()
                .children(AnyView::new(
                    DropzoneRoot::builder()
                        .state(state)
                        .class(tw!("flex-col items-center justify-center gap-3 rounded-lg border border-border bg-surface p-6"))
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-col items-center gap-2"))
                                .child(Text(prompt).class(tw!("text-sm font-medium text-foreground")))
                                .child(
                                    Badge::builder()
                                        .children(AnyView::new(Text(move || {
                                            format!("{} file(s) staged", state.files().len())
                                        })))
                                        .build(),
                                )
                                .child(
                                    Node::new()
                                        .class(tw!("flex-row gap-2"))
                                        .child(
                                            Button::builder()
                                                .on_press(Callback::new(move |()| {
                                                    if let Some(cb) = on_files {
                                                        let _ = cb.try_call(state.files());
                                                    }
                                                }))
                                                .children(AnyView::new(Text("Upload")))
                                                .build(),
                                        )
                                        .child(
                                            Button::builder()
                                                .on_press(Callback::new(move |()| {
                                                    clear_state.clear();
                                                }))
                                                .children(AnyView::new(Text("Clear")))
                                                .build(),
                                        ),
                                ),
                        ))
                        .build(),
                ))
                .build(),
        ))
        .build()
}
"#;

pub(crate) const COMMAND_DIALOG_BLOCK: &str = r#"//! Starter block: Keyboard command dialog (`command-dialog`).
//! Composes copy-in `dialog`, `input`, and `badge`.

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_view::{component, AnyView, Node, Text, View};

use super::super::badge::Badge;
use super::super::dialog::{Dialog, DialogContent, DialogHeader, DialogTitle, DialogTrigger};
use super::super::input::Input;

/// One command entry rendered inside [`CommandDialog`].
#[derive(Debug, Clone)]
pub struct CommandEntry {
    pub id: String,
    pub label: String,
    pub shortcut: String,
}

#[component]
pub fn CommandDialog(
    entries: Vec<CommandEntry>,
    #[prop(optional, strip_option, into)] on_run: Option<Callback<String>>,
) -> impl View {
    let query = LocalSignal::new(String::new());

    let mut list = Node::new()
        .data_slot("command-list")
        .class(tw!("flex-col gap-1 w-full"));
    for entry in entries {
        let id = entry.id.clone();
        let mut row = Node::new()
            .data_slot("command-item")
            .class(tw!("flex-row items-center justify-between gap-3 rounded-md px-3 py-2 hover:bg-muted"))
            .child(Text(entry.label).class(tw!("text-sm text-foreground")))
            .child(Badge::builder().children(AnyView::new(Text(entry.shortcut))).build());
        if let Some(cb) = on_run {
            row = row.on_click(move |_| {
                let _ = cb.try_call(id.clone());
            });
        }
        list = list.child(row);
    }

    Dialog::builder()
        .children(AnyView::new(
            Node::new()
                .class(tw!("flex-col gap-2"))
                .child(
                    DialogTrigger::builder()
                        .children(AnyView::new(Text("Open Command Menu (Cmd+K)")))
                        .build(),
                )
                .child(
                    DialogContent::builder()
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-col gap-3"))
                                .child(
                                    DialogHeader::builder()
                                        .children(AnyView::new(
                                            DialogTitle::builder()
                                                .children(AnyView::new(Text("Command Palette")))
                                                .build(),
                                        ))
                                        .build(),
                                )
                                .child(
                                    Input::builder()
                                        .placeholder("Type a command...")
                                        .on_change(Callback::new(move |v| query.set(v)))
                                        .build(),
                                )
                                .child(
                                    Text(move || {
                                        let q = query.get();
                                        if q.is_empty() {
                                            "Quick actions".to_owned()
                                        } else {
                                            format!("Matching: {q}")
                                        }
                                    })
                                    .class(tw!("text-xs text-muted-foreground")),
                                )
                                .child(list),
                        ))
                        .build(),
                ),
        ))
        .build()
}
"#;
