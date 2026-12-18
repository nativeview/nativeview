//! Extended interactive starter blocks: data tables, file dropzones, and command dialogs
//! (`data-table-view`, `file-dropzone`, `command-dialog`).

pub(crate) const DATA_TABLE_VIEW_BLOCK: &str = r#"//! Starter block: Searchable, sortable data-table view (`data-table-view`).
//! Composes copy-in `card`, `input`, `badge`, and `button`.

use std::cmp::Ordering;

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_view::{component, AnyView, For, Node, Prop, Text, View};

use super::super::badge::Badge;
use super::super::button::{Button, ButtonRecipeSize, ButtonRecipeVariant};
use super::super::card::{Card, CardContent, CardHeader, CardTitle};
use super::super::input::Input;

/// One row displayed in [`DataTableView`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataTableRow {
    pub id: String,
    pub name: String,
    pub status: String,
    pub metric: String,
}

/// Active sort column for [`DataTableView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DataTableSortColumn {
    #[default]
    Name,
    Status,
    Metric,
}

/// Sort direction for [`DataTableView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortDirection {
    #[default]
    Ascending,
    Descending,
}

impl SortDirection {
    /// Toggles between ascending and descending order.
    #[must_use]
    pub const fn toggle(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }

    /// Compact visual indicator glyph.
    #[must_use]
    pub const fn glyph(self) -> &'static str {
        match self {
            Self::Ascending => "↑",
            Self::Descending => "↓",
        }
    }
}

fn filter_and_sort_rows(
    rows: Vec<DataTableRow>,
    query: &str,
    col: DataTableSortColumn,
    dir: SortDirection,
) -> Vec<DataTableRow> {
    let q = query.trim().to_ascii_lowercase();
    let mut visible: Vec<DataTableRow> = if q.is_empty() {
        rows
    } else {
        rows.into_iter()
            .filter(|r| {
                r.name.to_ascii_lowercase().contains(&q)
                    || r.status.to_ascii_lowercase().contains(&q)
                    || r.metric.to_ascii_lowercase().contains(&q)
            })
            .collect()
    };
    visible.sort_by(|a, b| {
        let ord = match col {
            DataTableSortColumn::Name => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
            DataTableSortColumn::Status => {
                a.status.to_ascii_lowercase().cmp(&b.status.to_ascii_lowercase())
            }
            DataTableSortColumn::Metric => {
                a.metric.to_ascii_lowercase().cmp(&b.metric.to_ascii_lowercase())
            }
        };
        match dir {
            SortDirection::Ascending => ord,
            SortDirection::Descending => match ord {
                Ordering::Less => Ordering::Greater,
                Ordering::Greater => Ordering::Less,
                Ordering::Equal => Ordering::Equal,
            },
        }
    });
    visible
}

#[component]
pub fn DataTableView(
    title: String,
    rows: Prop<Vec<DataTableRow>>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<String>>,
) -> impl View {
    let rows = rows.into_copy();
    let query = LocalSignal::new(String::new());
    let sort_col = LocalSignal::new(DataTableSortColumn::Name);
    let sort_dir = LocalSignal::new(SortDirection::Ascending);

    let toggle_sort = move |target: DataTableSortColumn| {
        Callback::new(move |()| {
            if sort_col.get() == target {
                sort_dir.set(sort_dir.get().toggle());
            } else {
                sort_col.set(target);
                sort_dir.set(SortDirection::Ascending);
            }
        })
    };

    let sort_bar = Node::new()
        .data_slot("data-table-sort")
        .class(tw!("flex-row items-center gap-2"))
        .child(
            Button::builder()
                .variant(ButtonRecipeVariant::Ghost)
                .size(ButtonRecipeSize::Sm)
                .on_press(toggle_sort(DataTableSortColumn::Name))
                .children(AnyView::new(Text(move || {
                    if sort_col.get() == DataTableSortColumn::Name {
                        format!("Name {}", sort_dir.get().glyph())
                    } else {
                        "Name".to_owned()
                    }
                })))
                .build(),
        )
        .child(
            Button::builder()
                .variant(ButtonRecipeVariant::Ghost)
                .size(ButtonRecipeSize::Sm)
                .on_press(toggle_sort(DataTableSortColumn::Status))
                .children(AnyView::new(Text(move || {
                    if sort_col.get() == DataTableSortColumn::Status {
                        format!("Status {}", sort_dir.get().glyph())
                    } else {
                        "Status".to_owned()
                    }
                })))
                .build(),
        )
        .child(
            Button::builder()
                .variant(ButtonRecipeVariant::Ghost)
                .size(ButtonRecipeSize::Sm)
                .on_press(toggle_sort(DataTableSortColumn::Metric))
                .children(AnyView::new(Text(move || {
                    if sort_col.get() == DataTableSortColumn::Metric {
                        format!("Metric {}", sort_dir.get().glyph())
                    } else {
                        "Metric".to_owned()
                    }
                })))
                .build(),
        );

    let list = Node::new()
        .data_slot("data-table-rows")
        .class(tw!("flex-col gap-2 w-full"))
        .child(For::new(
            move || filter_and_sort_rows(rows.get(), &query.get(), sort_col.get(), sort_dir.get()),
            |row| row.id.clone(),
            move |row_sig| {
                let mut action = Button::builder().children(AnyView::new(Text("Inspect")));
                if let Some(cb) = on_select {
                    action = action.on_press(Callback::new(move |()| {
                        let _ = cb.try_call(row_sig.get().id);
                    }));
                }
                Node::new()
                    .data_slot("data-table-row")
                    .class(tw!("flex-row items-center justify-between gap-3 rounded-md border border-border bg-background px-3 py-2"))
                    .child(
                        Text(move || row_sig.get().name)
                            .class(tw!("text-sm font-medium text-foreground flex-1")),
                    )
                    .child(
                        Badge::builder()
                            .children(AnyView::new(Text(move || row_sig.get().status)))
                            .build(),
                    )
                    .child(
                        Text(move || row_sig.get().metric)
                            .class(tw!("text-xs text-muted-foreground")),
                    )
                    .child(action.build())
            },
        ));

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
                                        .value(move || query.get())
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
                                    Node::new()
                                        .class(tw!("flex-row items-center justify-between gap-2"))
                                        .child(
                                            Text(move || {
                                                let q = query.get();
                                                let n = filter_and_sort_rows(
                                                    rows.get(),
                                                    &q,
                                                    sort_col.get(),
                                                    sort_dir.get(),
                                                )
                                                .len();
                                                if q.trim().is_empty() {
                                                    format!("Showing {n} record(s)")
                                                } else {
                                                    format!("{n} match(es) for \"{q}\"")
                                                }
                                            })
                                            .class(tw!("text-xs text-muted-foreground")),
                                        )
                                        .child(sort_bar),
                                )
                                .child(list),
                        ))
                        .build(),
                ),
        ))
        .build()
}
"#;

pub(crate) const FILE_DROPZONE_BLOCK: &str = r#"//! Starter block: Accessible file upload dropzone (`file-dropzone`).
//! Composes `nativeview_primitives::dropzone` with copy-in `card`, `badge`, and `button`.

use nativeview_primitives::dropzone::{
    self, use_dropzone, DropzoneConfig, DropzoneFile, DropzoneRejectReason,
};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_view::{component, AnyView, For, Node, Prop, Text, View};

use super::super::badge::Badge;
use super::super::button::{Button, ButtonRecipeVariant};
use super::super::card::{Card, CardContent};

#[component]
pub fn FileDropzone(
    #[prop(default = "Drop files here or browse".to_owned())] prompt: String,
    #[prop(default)] config: Prop<DropzoneConfig>,
    #[prop(optional, strip_option, into)] on_files: Option<Callback<Vec<DropzoneFile>>>,
    #[prop(optional, strip_option, into)]
    on_reject: Option<Callback<Vec<(DropzoneFile, DropzoneRejectReason)>>>,
) -> impl View {
    let staged = LocalSignal::new(Vec::<DropzoneFile>::new());
    let rejected_count = LocalSignal::new(0usize);

    let file_list = Node::new()
        .data_slot("file-dropzone-list")
        .class(tw!("flex-col gap-1 w-full"))
        .child(For::new(
            move || staged.get(),
            |f| format!("{}:{}", f.name, f.size_bytes),
            move |file_sig| {
                Node::new()
                    .class(tw!("flex-row items-center justify-between gap-2 rounded-md border border-border bg-background px-3 py-1.5"))
                    .child(
                        Text(move || file_sig.get().name)
                            .class(tw!("text-xs font-medium text-foreground")),
                    )
                    .child(
                        Text(move || format!("{} B", file_sig.get().size_bytes))
                            .class(tw!("text-xs text-muted-foreground")),
                    )
            },
        ));

    let prompt_text = prompt;
    Card::builder()
        .class(tw!("w-full max-w-lg"))
        .children(AnyView::new(
            CardContent::builder()
                .children(AnyView::new(
                    dropzone::Root::builder()
                        .config(config)
                        .class(tw!("flex-col items-center justify-center gap-3 rounded-lg border border-border bg-surface p-6"))
                        .on_drop(Callback::new(move |accepted: Vec<DropzoneFile>| {
                            let mut next = staged.get();
                            next.extend(accepted);
                            staged.set(next);
                        }))
                        .on_reject(Callback::new(
                            move |bad: Vec<(DropzoneFile, DropzoneRejectReason)>| {
                                rejected_count.set(rejected_count.get() + bad.len());
                                if let Some(cb) = on_reject {
                                    let _ = cb.try_call(bad);
                                }
                            },
                        ))
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-col items-center gap-2 w-full"))
                                .child(
                                    Text(move || {
                                        if use_dropzone().is_some_and(|dz| dz.is_drag_active()) {
                                            "Release to stage files".to_owned()
                                        } else {
                                            prompt_text.clone()
                                        }
                                    })
                                    .class(tw!("text-sm font-medium text-foreground")),
                                )
                                .child(
                                    Badge::builder()
                                        .children(AnyView::new(Text(move || {
                                            let ok = staged.get().len();
                                            let bad = rejected_count.get();
                                            if bad == 0 {
                                                format!("{ok} file(s) staged")
                                            } else {
                                                format!("{ok} staged · {bad} rejected")
                                            }
                                        })))
                                        .build(),
                                )
                                .child(file_list)
                                .child(
                                    Node::new()
                                        .class(tw!("flex-row gap-2"))
                                        .child(
                                            Button::builder()
                                                .on_press(Callback::new(move |()| {
                                                    let files = staged.get();
                                                    if !files.is_empty()
                                                        && let Some(cb) = on_files
                                                    {
                                                        let _ = cb.try_call(files);
                                                    }
                                                }))
                                                .children(AnyView::new(Text("Upload")))
                                                .build(),
                                        )
                                        .child(
                                            Button::builder()
                                                .variant(ButtonRecipeVariant::Outline)
                                                .on_press(Callback::new(move |()| {
                                                    staged.set(Vec::new());
                                                    rejected_count.set(0);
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
//! Composes copy-in `dialog`, `input`, and `badge` with a `Cmd+K` / `Ctrl+K` shortcut.

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_ui::{use_shortcut, ModFlags, PhysicalKeyCode, ShortcutSpec};
use nativeview_view::{component, AnyView, ChildrenFn, For, Node, Prop, Text, View};

use super::super::badge::Badge;
use super::super::dialog::{Dialog, DialogContent, DialogHeader, DialogTitle, DialogTrigger};
use super::super::input::Input;

/// One command entry rendered inside [`CommandDialog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEntry {
    pub id: String,
    pub label: String,
    pub shortcut: String,
}

fn filter_entries(entries: Vec<CommandEntry>, query: &str) -> Vec<CommandEntry> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return entries;
    }
    entries
        .into_iter()
        .filter(|e| {
            e.label.to_ascii_lowercase().contains(&q)
                || e.id.to_ascii_lowercase().contains(&q)
                || e.shortcut.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

#[component]
pub fn CommandDialog(
    entries: Prop<Vec<CommandEntry>>,
    #[prop(optional, strip_option, into)] on_run: Option<Callback<String>>,
) -> impl View {
    let entries = entries.into_copy();
    let open = LocalSignal::new(false);
    let query = LocalSignal::new(String::new());

    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
        move || {
            let next = !open.get();
            open.set(next);
            if !next {
                query.set(String::new());
            }
        },
    );

    Dialog::builder()
        .open(move || Some(open.get()))
        .on_open_change(Callback::new(move |next: bool| {
            open.set(next);
            if !next {
                query.set(String::new());
            }
        }))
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
                        .children(ChildrenFn::new(move || {
                            let list = Node::new()
                                .data_slot("command-list")
                                .class(tw!("flex-col gap-1 w-full"))
                                .child(For::new(
                                    move || filter_entries(entries.get(), &query.get()),
                                    |entry| entry.id.clone(),
                                    move |entry_sig| {
                                        Node::new()
                                            .data_slot("command-item")
                                            .class(tw!("flex-row items-center justify-between gap-3 rounded-md px-3 py-2 cursor-pointer hover:bg-muted"))
                                            .on_press(move |_| {
                                                let id = entry_sig.get().id;
                                                open.set(false);
                                                query.set(String::new());
                                                if let Some(cb) = on_run {
                                                    let _ = cb.try_call(id);
                                                }
                                            })
                                            .child(
                                                Text(move || entry_sig.get().label)
                                                    .class(tw!("text-sm text-foreground")),
                                            )
                                            .child(
                                                Badge::builder()
                                                    .children(AnyView::new(Text(move || {
                                                        entry_sig.get().shortcut
                                                    })))
                                                    .build(),
                                            )
                                    },
                                ));

                            AnyView::new(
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
                                            .value(move || query.get())
                                            .placeholder("Type a command...")
                                            .on_change(Callback::new(move |v| query.set(v)))
                                            .build(),
                                    )
                                    .child(
                                        Text(move || {
                                            let q = query.get();
                                            let n = filter_entries(entries.get(), &q).len();
                                            if q.trim().is_empty() {
                                                format!("Quick actions ({n})")
                                            } else {
                                                format!("{n} command(s) matching \"{q}\"")
                                            }
                                        })
                                        .class(tw!("text-xs text-muted-foreground")),
                                    )
                                    .child(list),
                            )
                        }))
                        .build(),
                ),
        ))
        .build()
}
"#;
