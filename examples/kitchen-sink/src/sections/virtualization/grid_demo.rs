//! A plain [`VirtualGrid2D`] of 10,000 × 50 cells: a header and a line of totals that stay at the top, a column that
//! stays at the side, and lines as tall as their notes need.

use nativeview_abi::FlexAlign;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, AriaConfig, Button, ButtonSize, ButtonVariant, CellCoord, CellPin, Grid2DControllerConfig, RowContent,
    ScrollAlign, ScrollEdge, VirtualGrid2D, VirtualGrid2DController,
};
use nativeview_view::{component, view, AnyView, Match, Node, Text, View};

use crate::sections::caption_muted_style;

/// The header, the totals, and the accounts below them.
const LINES: usize = 10_001;
const TITLES: [&str; 5] = ["Account", "Notes & activity", "Region", "Revenue", "Change"];
const TOTALS: [&str; 5] = ["TOTAL", "10,000 accounts", "All", "$148.2M", "+12.4%"];
const REGIONS: [&str; 4] = ["NA-East", "EU-West", "AP-South", "LATAM"];
const WIDTHS: [f32; 5] = [124.0, 230.0, 104.0, 112.0, 92.0];

fn text_of(CellCoord { row, col }: CellCoord) -> String {
    match (row, col) {
        (0, _) => TITLES.get(col).map_or_else(|| format!("Metric {col}"), |title| (*title).to_owned()),
        (1, _) => TOTALS.get(col).map_or_else(|| format!("Σ M{col}"), |total| (*total).to_owned()),
        _ => {
            let account = row - 1;
            match col {
                0 => format!("ACC-{account:05}"),
                1 if account.is_multiple_of(3) => format!("Renewal #{account}"),
                1 => format!("Order #{account}"),
                2 => REGIONS[account % REGIONS.len()].to_owned(),
                3 => format!("${},{:03}", 10 + account % 890, account * 37 % 1_000),
                4 => format!("{:+}.{}%", (account % 25) as i64 - 6, account % 10),
                _ => format!("R{account}·C{col}"),
            }
        }
    }
}

fn cell(at: CellCoord, pin: CellPin, is_waiting: bool) -> AnyView {
    let has_second_line = !is_waiting && at.col == 1 && at.row > 1 && (at.row - 1).is_multiple_of(3);
    let is_strong = at.row < 2 || at.col == 0;
    let line = Node::new()
        .style(move || {
            let theme = use_theme();
            let (background, border) = match pin {
                CellPin::FrozenCorner | CellPin::FrozenRow => (theme.surface.raised, theme.border.default),
                CellPin::FrozenCol => (theme.surface.subtle, theme.border.default),
                CellPin::Scrollable => (theme.surface.base, theme.border.subtle),
            };
            TypedStyle::col()
                .justify_content(nativeview_abi::FlexJustify::Center)
                .flex_grow(1.0)
                .width_pct(100.0)
                .min_width_px(0.0)
                .gap(2.0)
                .padding_xy(theme.spacing.sm, 6.0)
                .overflow_clip()
                .background(background)
                .border_width(1.0)
                .border_color(border)
        })
        .child(Text(if is_waiting { "…".to_owned() } else { text_of(at) }).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(12.0)
                .font_weight(if is_strong { 600 } else { 400 })
                .color(if is_strong { theme.text.primary } else { theme.text.secondary })
        }));
    AnyView::new(if has_second_line {
        line.child(Text("The contract ends this quarter. Ask for the new number of seats first.").style(|| {
            TypedStyle::new().font_size(11.0).color(use_theme().text.secondary)
        }))
    } else {
        line
    })
}

#[component]
pub(super) fn GridDemo() -> impl View {
    let (content, edge) = (LocalSignal::new(RowContent::default()), LocalSignal::new(ScrollEdge::default()));
    // Both are fixed for the life of a grid, so a change makes a new one.
    let grid = Match::new(
        move || (content.get(), edge.get()),
        |&(content, edge)| AnyView::new(Grid::builder().content(content).edge(edge).build()),
    );
    view! {
        Node(test_id: "ks-vl-panel-grid", style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0).align(FlexAlign::Center)) {
                {button("ks-grid-content", move || format!("While scrolling: {:?}", content.get()), move || {
                    content.set(match content.get() {
                        RowContent::Exact => RowContent::Stale,
                        RowContent::Stale => RowContent::Placeholder,
                        RowContent::Placeholder => RowContent::Exact,
                    });
                })}
                {button("ks-grid-edge", move || format!("Edge: {:?}", edge.get()), move || {
                    edge.set(match edge.get() {
                        ScrollEdge::Free => ScrollEdge::Hold,
                        ScrollEdge::Hold => ScrollEdge::Free,
                    });
                })}
            }
            {grid}
        }
    }
}

fn button(id: &'static str, label: impl Fn() -> String + 'static, press: impl Fn() + 'static) -> impl View {
    let press = Callback::new(move |()| press());
    view! {
        Button(test_id: id, size: ButtonSize::Sm, variant: ButtonVariant::Outline, on_press: press) {
            Text(label)
        }
    }
}

#[component]
fn Grid(content: RowContent, edge: ScrollEdge) -> impl View {
    let grid = VirtualGrid2DController::new(Grid2DControllerConfig {
        row_count: LINES,
        col_count: 50,
        default_row_height: 34.0,
        default_col_width: 104.0,
        frozen_rows: 2,
        frozen_cols: 1,
        overscan_rows: 2,
        overscan_cols: 1,
        row_content: content,
        scroll_edge: edge,
        ..Grid2DControllerConfig::default()
    });
    grid.set_row_height(0, 36.0);
    for (col, width) in WIDTHS.into_iter().enumerate() {
        grid.set_col_width(col, width);
    }
    let selected = LocalSignal::new(None::<CellCoord>);
    view! {
        Node(style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0).align(FlexAlign::Center)) {
                {button("ks-grid-top", || "Top left".to_owned(), move || grid.scroll_to_offset(0.0, 0.0))}
                {button("ks-grid-middle", || "Account 500, metric 20".to_owned(), move || {
                    grid.scroll_to_cell(501, 20, ScrollAlign::Center, ScrollAlign::Center);
                })}
                {button("ks-grid-widen", || "Wider notes".to_owned(), move || {
                    grid.set_col_width(1, grid.col_width(1) + 40.0);
                })}
                Text(
                    move || match selected.get() {
                        Some(CellCoord { row, col }) => format!("Selected: line {row}, column {col}"),
                        None => "Nothing is selected".to_owned(),
                    },
                    test_id: "ks-grid-status",
                    style: caption_muted_style,
                )
            }
            Node(style: TypedStyle::new().width_pct(100.0).min_width_px(0.0).height_px(304.0)) {
                VirtualGrid2D(
                    controller: grid,
                    test_id: "ks-grid",
                    aria: AriaConfig::grid("Accounts with 50 fields each"),
                    auto_measure_rows: true,
                    auto_measure_from_row: 1,
                    selected_cell: move || selected.get(),
                    on_select_cell: move |cell| selected.set(Some(cell)),
                    render_cell: |(at, pin): (CellCoord, CellPin)| cell(at, pin, false),
                    render_placeholder: |(at, pin): (CellCoord, CellPin)| cell(at, pin, true),
                    nv_style: move || {
                        let theme = use_theme();
                        Some(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .radius(theme.radius.md)
                                .border(1.0, theme.border.default)
                                .overflow_clip(),
                        )
                    },
                )
            }
        }
    }
}
