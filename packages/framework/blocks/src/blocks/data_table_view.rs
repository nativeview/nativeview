//! Starter block: Searchable, sortable data-table view (`data-table-view`).
//! Composes `nativeview_ui::{Card, Input, Badge, Button}`.

use std::cmp::Ordering;

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_ui::{
    Badge, Button, ButtonSize, ButtonVariant, Card, CardContent, CardHeader, CardTitle, Input,
};
use nativeview_view::{component, AnyView, For, Node, Prop, Text, View};

/// One row displayed in [`DataTableView`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataTableRow {
    /// Stable unique row identifier.
    pub id: String,
    /// Primary record name.
    pub name: String,
    /// Status badge text.
    pub status: String,
    /// Secondary metric column text.
    pub metric: String,
}

/// Active sort column for [`DataTableView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DataTableSortColumn {
    /// Sort by [`DataTableRow::name`].
    #[default]
    Name,
    /// Sort by [`DataTableRow::status`].
    Status,
    /// Sort by [`DataTableRow::metric`].
    Metric,
}

/// Sort direction for [`DataTableView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortDirection {
    /// Ascending lexicographical order.
    #[default]
    Ascending,
    /// Descending lexicographical order.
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

/// Filters `rows` case-insensitively by `query` and sorts by `(col, dir)`.
#[must_use]
pub fn filter_and_sort_rows(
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
            DataTableSortColumn::Name => {
                a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())
            }
            DataTableSortColumn::Status => a
                .status
                .to_ascii_lowercase()
                .cmp(&b.status.to_ascii_lowercase()),
            DataTableSortColumn::Metric => a
                .metric
                .to_ascii_lowercase()
                .cmp(&b.metric.to_ascii_lowercase()),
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

/// Searchable and sortable data-table card with row inspection actions.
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
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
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
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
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
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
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
                    .child(Badge::builder().label(move || row_sig.get().status).build())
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
                                .child(
                                    CardTitle::builder()
                                        .children(AnyView::new(Text(title)))
                                        .build(),
                                )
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
