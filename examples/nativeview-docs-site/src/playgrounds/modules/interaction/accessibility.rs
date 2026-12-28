//! `module-accessibility`: a sortable departures board with live table and set semantics.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_accessibility::{AriaSortDirection, AriaTableIndex, SetSemantics, TableSemantics};
use nativeview_interop::traits::{Locale, use_trait};
use nativeview_reactive::{LocalSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{
    AriaLive, AriaOrientation, AriaRole, AriaTriState, FlexWrap, Interaction, InteractionEvent,
    Overflow, TextOverflow, WhiteSpace,
};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AnyView, AriaProps, Match, Node, View, component, table_effect, table_fn, view};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Train {
    destination: &'static str,
    platform: u8,
    minutes: u8,
}

const TRAINS: [Train; 4] = [
    Train { destination: "Hamburg Hbf", platform: 4, minutes: 6 },
    Train { destination: "Munich Hbf", platform: 11, minutes: 2 },
    Train { destination: "Zurich HB", platform: 7, minutes: 14 },
    Train { destination: "Vienna Hbf", platform: 2, minutes: 9 },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Destination,
    Platform,
    Minutes,
}

impl Column {
    const fn label(self) -> &'static str {
        match self {
            Self::Destination => "Destination",
            Self::Platform => "Platform",
            Self::Minutes => "Leaves in",
        }
    }

    const fn index(self) -> u32 {
        match self {
            Self::Destination => 1,
            Self::Platform => 2,
            Self::Minutes => 3,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Soon,
    LowPlatforms,
}

const FILTERS: [(Filter, &'static str, &'static str); 3] = [
    (Filter::All, "all", "All"),
    (Filter::Soon, "soon", "Under 10 min"),
    (Filter::LowPlatforms, "low", "Platforms 1–5"),
];

impl Filter {
    fn matches(self, train: Train) -> bool {
        match self {
            Self::All => true,
            Self::Soon => train.minutes < 10,
            Self::LowPlatforms => train.platform <= 5,
        }
    }

    const fn step(self, delta: isize) -> Self {
        let idx = match self {
            Self::All => 0isize,
            Self::Soon => 1,
            Self::LowPlatforms => 2,
        };
        match (idx + delta).rem_euclid(3) {
            0 => Self::All,
            1 => Self::Soon,
            _ => Self::LowPlatforms,
        }
    }
}

fn visible_count(filter: Filter) -> usize {
    TRAINS.iter().filter(|&&t| filter.matches(t)).count()
}

fn sorted_trains(filter: Filter, column: Column, ascending: bool) -> Vec<Train> {
    let mut rows: Vec<Train> = TRAINS.into_iter().filter(|&t| filter.matches(t)).collect();
    rows.sort_by(|a, b| {
        let ord = match column {
            Column::Destination => a.destination.cmp(b.destination),
            Column::Platform => a.platform.cmp(&b.platform),
            Column::Minutes => a.minutes.cmp(&b.minutes),
        };
        if ascending { ord } else { ord.reverse() }
    });
    rows
}

fn header_sort(active: Column, ascending: bool, col: Column) -> AriaSortDirection {
    if active != col {
        AriaSortDirection::None
    } else if ascending {
        AriaSortDirection::Ascending
    } else {
        AriaSortDirection::Descending
    }
}

#[component]
pub fn DeparturesBoard() -> impl View {
    let filter = LocalSignal::new(Filter::All);
    let sort_col = LocalSignal::new(Column::Minutes);
    let ascending = LocalSignal::new(true);

    let toggle_sort = move |col: Column| {
        if sort_col.peek() == col {
            ascending.set(!ascending.peek());
        } else {
            sort_col.set(col);
            ascending.set(true);
        }
    };

    let filter_chips: Vec<AnyView> = FILTERS
        .iter()
        .enumerate()
        .map(|(idx, &(kind, slug, title))| {
            let pos = (idx + 1) as u32;
            let total = FILTERS.len() as u32;
            AnyView::new(
                Node::new()
                    .test_id(format!("departures-filter-{slug}"))
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Radio)
                            .checked(move || {
                                if filter.get() == kind {
                                    AriaTriState::True
                                } else {
                                    AriaTriState::False
                                }
                            }),
                    )
                    .with(table_fn(move |tx, node| {
                        tx.edit::<SetSemantics>(node).pos_in_set(pos).set_size(total);
                    }))
                    .with(table_effect(
                        move || filter.get() == kind,
                        |tx, node, &active| {
                            tx.edit::<Interaction>(node)
                                .focusable(true)
                                .tab_index(Some(if active { 0 } else { -1 }));
                        },
                    ))
                    .on_press(move |_| filter.set(kind))
                    .on_key(InteractionEvent::KeyDown, move |cx| {
                        let ev = cx.event();
                        if ev.meta() || ev.ctrl() || ev.alt() || ev.is_composing() {
                            return;
                        }
                        let rtl = untrack(|| use_trait::<Locale>().is_rtl());
                        let next = match ev.key() {
                            "Enter" | " " | "Space" => Some(kind),
                            "ArrowRight" => Some(filter.peek().step(if rtl { -1 } else { 1 })),
                            "ArrowLeft" => Some(filter.peek().step(if rtl { 1 } else { -1 })),
                            "ArrowDown" => Some(filter.peek().step(1)),
                            "ArrowUp" => Some(filter.peek().step(-1)),
                            "Home" => Some(Filter::All),
                            "End" => Some(Filter::LowPlatforms),
                            _ => None,
                        };
                        if let Some(target) = next {
                            cx.prevent_default();
                            cx.stop_propagation();
                            filter.set(target);
                        }
                    })
                    .style(move || {
                        let theme = use_theme();
                        let active = filter.get() == kind;
                        TypedStyle::row()
                            .align_items(FlexAlign::Center)
                            .padding_xy(10.0, 5.0)
                            .radius(999.0)
                            .cursor(CursorKind::Pointer)
                            .border(
                                1.0,
                                if active { nativeview_ui::accent_indicator(&theme) } else { theme.border.default },
                            )
                            .background(if active {
                                theme.status.accent.subtle
                            } else {
                                theme.surface.base
                            })
                            .on_hover_with(|p| {
                                p.background(if active {
                                    theme.status.accent.subtle
                                } else {
                                    theme.surface.raised
                                })
                            })
                            .on_focus_visible_with(|p| p.ring(2.0, theme.border.focus).ring_offset(2.0))
                    })
                    .child(view! {
                        Text(
                            title,
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(13.0)
                                    .font_weight(if filter.get() == kind { 600 } else { 500 })
                                    .white_space(WhiteSpace::NoWrap)
                                    .color(if filter.get() == kind {
                                        theme.text.primary
                                    } else {
                                        theme.text.secondary
                                    })
                            },
                        )
                    }),
            )
        })
        .collect();

    let header_cell = move |col: Column, test_id: &'static str, align_end: bool| {
        let mut style_base = TypedStyle::row()
            .align_items(FlexAlign::Center)
            .justify_content(if align_end { FlexJustify::FlexEnd } else { FlexJustify::FlexStart });
        style_base = match col {
            Column::Destination => style_base.flex_grow(1.0).min_width_px(0.0),
            Column::Platform => style_base.width_px(82.0).flex_shrink(0.0),
            Column::Minutes => style_base.width_px(88.0).flex_shrink(0.0),
        };
        AnyView::new(view! {
            Node(
                test_id: format!("{test_id}-cell"),
                aria: AriaProps::new().role(AriaRole::ColumnHeader),
                with: table_effect(
                    move || header_sort(sort_col.get(), ascending.get(), col),
                    move |tx, node, &dir| {
                        tx.edit::<TableSemantics>(node)
                            .row_index(AriaTableIndex(1))
                            .col_index(AriaTableIndex(col.index()))
                            .sort(Some(dir));
                    },
                ),
                style: style_base,
            ) {
                Button(
                    test_id: test_id,
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Ghost,
                    nv_style: TypedStyle::new()
                        .white_space(WhiteSpace::NoWrap)
                        .padding_xy(0.0, 4.0)
                        .min_width_px(0.0),
                    on_press: move |()| toggle_sort(col),
                ) {
                    Node(style: move || {
                        let active = header_sort(sort_col.get(), ascending.get(), col) != AriaSortDirection::None;
                        TypedStyle::row()
                            .align_items(FlexAlign::Center)
                            .gap(if active { 3.0 } else { 0.0 })
                    }) {
                        Text(
                            col.label(),
                            style: TypedStyle::new().white_space(WhiteSpace::NoWrap),
                        )
                        Text(
                            move || match header_sort(sort_col.get(), ascending.get(), col) {
                                AriaSortDirection::Ascending => "↑",
                                AriaSortDirection::Descending => "↓",
                                _ => "",
                            },
                            aria: AriaProps::new().hidden(true),
                            style: TypedStyle::new().white_space(WhiteSpace::NoWrap),
                        )
                    }
                }
            }
        })
    };

    let headers: Vec<AnyView> = vec![
        header_cell(Column::Destination, "departures-sort-destination", false),
        header_cell(Column::Platform, "departures-sort-platform", true),
        header_cell(Column::Minutes, "departures-sort-minutes", true),
    ];

    let rows = Match::new(
        move || sorted_trains(filter.get(), sort_col.get(), ascending.get()),
        move |list: &Vec<Train>| {
            let views: Vec<AnyView> = list
                .iter()
                .enumerate()
                .map(|(idx, &train)| {
                    let row_index = (idx + 2) as u32;
                    let is_last = idx + 1 == list.len();
                    AnyView::new(view! {
                        Node(
                            test_id: format!("departures-row-{idx}"),
                            aria: AriaProps::new().role(AriaRole::Row),
                            with: table_fn(move |tx, node| {
                                tx.edit::<TableSemantics>(node)
                                    .row_index(AriaTableIndex(row_index));
                            }),
                            style: move || {
                                let mut s = TypedStyle::row()
                                    .align_items(FlexAlign::Center)
                                    .padding_xy(10.0, 9.0)
                                    .gap(6.0);
                                if !is_last {
                                    s = s.border_bottom_width(1.0).border_bottom_color(use_theme().border.default);
                                }
                                s
                            },
                        ) {
                            Node(
                                aria: AriaProps::new().role(AriaRole::Cell),
                                with: table_fn(move |tx, node| {
                                    tx.edit::<TableSemantics>(node)
                                        .row_index(AriaTableIndex(row_index))
                                        .col_index(AriaTableIndex(1));
                                }),
                                style: TypedStyle::row().flex_grow(1.0).min_width_px(0.0),
                            ) {
                                Text(
                                    train.destination,
                                    style: move || TypedStyle::new()
                                        .font_size(14.0)
                                        .font_weight(500)
                                        .white_space(WhiteSpace::NoWrap)
                                        .overflow(Overflow::Hidden)
                                        .text_overflow(TextOverflow::Ellipsis)
                                        .color(use_theme().text.primary),
                                )
                            }
                            Node(
                                aria: AriaProps::new().role(AriaRole::Cell),
                                with: table_fn(move |tx, node| {
                                    tx.edit::<TableSemantics>(node)
                                        .row_index(AriaTableIndex(row_index))
                                        .col_index(AriaTableIndex(2));
                                }),
                                style: TypedStyle::row().width_px(82.0).flex_shrink(0.0).justify_content(FlexJustify::FlexEnd),
                            ) {
                                Text(
                                    format!("Pl. {}", train.platform),
                                    style: move || TypedStyle::new()
                                        .font_size(14.0)
                                        .tabular_nums()
                                        .white_space(WhiteSpace::NoWrap)
                                        .color(use_theme().text.secondary),
                                )
                            }
                            Node(
                                aria: AriaProps::new().role(AriaRole::Cell),
                                with: table_fn(move |tx, node| {
                                    tx.edit::<TableSemantics>(node)
                                        .row_index(AriaTableIndex(row_index))
                                        .col_index(AriaTableIndex(3));
                                }),
                                style: TypedStyle::row().width_px(88.0).flex_shrink(0.0).justify_content(FlexJustify::FlexEnd),
                            ) {
                                Text(
                                    format!("{} min", train.minutes),
                                    style: move || TypedStyle::new()
                                        .font_size(14.0)
                                        .font_weight(600)
                                        .tabular_nums()
                                        .white_space(WhiteSpace::NoWrap)
                                        .color(use_theme().text.primary),
                                )
                            }
                        }
                    })
                })
                .collect();
            AnyView::new(views)
        },
    );

    view! {
        Node(style: TypedStyle::col().width_px(380.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "departures-filters",
                aria: AriaProps::new()
                    .role(AriaRole::RadioGroup)
                    .label("Filter departures")
                    .orientation(AriaOrientation::Horizontal),
                with: table_fn(|tx, node| {
                    tx.edit::<Interaction>(node).roving_focus_group(true);
                }),
                style: TypedStyle::row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0),
            ) {
                {filter_chips}
            }
            Node(
                test_id: "departures-table",
                aria: AriaProps::new().role(AriaRole::Table).label("Train departures"),
                with: table_effect(
                    move || visible_count(filter.get()) as u32 + 1,
                    |tx, node, &row_count| {
                        tx.edit::<TableSemantics>(node).row_count(row_count).col_count(3);
                    },
                ),
                style: move || TypedStyle::col()
                    .radius(14.0)
                    .border(1.0, use_theme().border.default)
                    .background(use_theme().surface.subtle),
            ) {
                Node(
                    aria: AriaProps::new().role(AriaRole::Row),
                    with: table_fn(|tx, node| {
                        tx.edit::<TableSemantics>(node)
                            .row_index(AriaTableIndex(1));
                    }),
                    style: move || TypedStyle::row()
                        .align_items(FlexAlign::Center)
                        .padding_xy(10.0, 6.0)
                        .gap(6.0)
                        .border_bottom_width(1.0)
                        .border_bottom_color(use_theme().border.default),
                ) {
                    {headers}
                }
                {rows}
            }
            Text(
                move || {
                    let count = visible_count(filter.get());
                    let dir = if ascending.get() { "ascending" } else { "descending" };
                    let noun = if count == 1 { "train" } else { "trains" };
                    format!("{count} {noun} · sorted by {}, {dir}", sort_col.get().label().to_lowercase())
                },
                test_id: "departures-status",
                aria: AriaProps::new().live(AriaLive::Polite),
                style: move || TypedStyle::new()
                    .font_size(13.0)
                    .tabular_nums()
                    .color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("accessibility.rs"), "demo")
}

#[component]
pub fn ModuleAccessibilityDemo() -> impl View {
    DemoPanel::new("pg-mod-accessibility-root")
        .demo(DeparturesBoard::new())
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorting_and_filtering_order_trains_deterministically() {
        let asc = sorted_trains(Filter::All, Column::Minutes, true);
        assert_eq!(asc.iter().map(|t| t.destination).collect::<Vec<_>>(), [
            "Munich Hbf",
            "Hamburg Hbf",
            "Vienna Hbf",
            "Zurich HB",
        ]);
        let desc = sorted_trains(Filter::Soon, Column::Destination, false);
        assert_eq!(desc.iter().map(|t| t.destination).collect::<Vec<_>>(), [
            "Vienna Hbf",
            "Munich Hbf",
            "Hamburg Hbf",
        ]);
        let low = sorted_trains(Filter::LowPlatforms, Column::Platform, true);
        assert_eq!(low.iter().map(|t| t.platform).collect::<Vec<_>>(), [2, 4]);
    }
}
