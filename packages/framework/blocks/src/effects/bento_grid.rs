//! Copy-in visual effect: asymmetric multi-column CSS Grid Bento layout (`bento-grid`).
//! Composes `nativeview_ui::{Card, CardHeader, CardTitle, CardDescription, CardContent}`.

use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_tables::layout_ext::GridTrack;
use nativeview_ui::{Card, CardContent, CardDescription, CardHeader, CardTitle};
use nativeview_view::{component, AnyView, Node, Text, View};

/// Asymmetric multi-column CSS Grid container for [`BentoTile`] items.
#[component]
pub fn BentoGrid(
    #[prop(default = 3)] columns: u16,
    #[prop(default = 16.0)] gap: f32,
    #[prop(default)] class: StyleSpec,
    tiles: Vec<AnyView>,
) -> impl View {
    let cols = columns.max(1);
    let mut grid = Node::new()
        .data_slot("bento-grid")
        .class(tw!("w-full").merge(class))
        .style(
            TypedStyle::new()
                .display_grid()
                .grid_cols(vec![GridTrack::repeat_minmax_zero_fr(cols)])
                .column_gap(gap)
                .row_gap(gap),
        );
    for tile in tiles {
        grid = grid.child(tile);
    }
    grid
}

/// One card tile placed inside a [`BentoGrid`] with configurable column and row span.
#[component]
pub fn BentoTile(
    title: String,
    description: String,
    #[prop(default = 1)] col_span: u16,
    #[prop(default = 1)] row_span: u16,
    #[prop(default)] class: StyleSpec,
    #[prop(optional)] body: Option<AnyView>,
) -> impl View {
    let mut inner = Node::new()
        .class(tw!("flex-col gap-3 h-full"))
        .child(
            CardHeader::builder()
                .children(AnyView::new(
                    Node::new()
                        .class(tw!("flex-col gap-1"))
                        .child(
                            CardTitle::builder()
                                .children(AnyView::new(Text(title)))
                                .build(),
                        )
                        .child(
                            CardDescription::builder()
                                .children(AnyView::new(Text(description)))
                                .build(),
                        ),
                ))
                .build(),
        );
    if let Some(content) = body {
        inner = inner.child(CardContent::builder().children(content).build());
    }

    Node::new()
        .data_slot("bento-tile")
        .class(tw!("min-w-0 h-full").merge(class))
        .style(
            TypedStyle::new()
                .grid_column_span(col_span.max(1))
                .grid_row_span(row_span.max(1)),
        )
        .child(
            Card::builder()
                .class(tw!("h-full w-full"))
                .children(AnyView::new(inner))
                .build(),
        )
}
