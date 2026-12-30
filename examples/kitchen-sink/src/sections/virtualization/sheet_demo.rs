//! 10,000 accounts with 50 fields each in a [`CollectionView`] that looks like a sheet.

use nativeview_abi::FlexAlign;
use nativeview_ui::nativeview_collection_view::prelude::{
    Aggregate, CellAt, Environment, Field, FieldType, Layout, Rules, Schema, SchemaError, Total, ViewSpec,
    use_collection,
};
use nativeview_ui::nativeview_query::{EntityRow, EntityStore, EntityValue, FieldMap, Shared, SnapshotStamp};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, Button, ButtonSize, ButtonVariant, CollectionLook, CollectionView, Column, GridLines, RowSize,
};
use nativeview_view::{component, view, View};

use super::collection_demo::SinceStart;
use crate::sections::caption_muted_style;

const ACCOUNTS: usize = 10_000;
const FIELDS: usize = 50;
const REGIONS: [&str; 5] = ["EMEA", "APAC", "AMER", "LATAM", "DACH"];

fn accounts() -> Result<Schema, SchemaError> {
    let own = [
        Field::new("account", FieldType::Text).named("Account"),
        Field::new("region", FieldType::choice(REGIONS)).named("Region"),
        Field::new("revenue", FieldType::Number).named("Revenue"),
    ];
    let metrics = (own.len()..FIELDS).map(|at| Field::new(metric(at), FieldType::Integer).named(format!("Metric {at}")));
    let metrics: Vec<_> = metrics.collect();
    Schema::new("accounts", own.into_iter().chain(metrics).collect())
}

fn metric(at: usize) -> String {
    format!("m{at}")
}

fn account(at: usize) -> EntityRow {
    let own = [
        ("account".to_owned(), EntityValue::Text(format!("ACC-{at:05}"))),
        ("region".to_owned(), EntityValue::Text(REGIONS[at % REGIONS.len()].to_owned())),
        ("revenue".to_owned(), EntityValue::Float((at * 7_919 % 100_000) as f64)),
    ];
    let metrics = (own.len()..FIELDS).map(|field| (metric(field), EntityValue::Int((at * field % 1_000) as i64)));
    EntityRow::new(format!("account-{at:05}"), FieldMap::from_iter(own.into_iter().chain(metrics)), 1)
}

#[component]
pub(super) fn SheetDemo() -> Result<impl View, SchemaError> {
    let store = EntityStore::with_clock(Shared::new(SinceStart));
    store.apply_table_snapshot("accounts", (0..ACCOUNTS).map(account), SnapshotStamp::new(1, 1), true);
    let schema = accounts()?;
    let spec = LocalSignal::new(ViewSpec {
        fields: schema.fields().iter().map(|field| field.id.clone()).collect(),
        totals: vec![Total { field: Some("revenue".to_owned()), aggregate: Aggregate::Sum }],
        layout: Layout { kind: "table".to_owned(), ..Layout::default() },
        ..ViewSpec::default()
    });
    let table = use_collection(&store, schema, Environment::default).use_table(spec, Rules::default);
    let look = CollectionLook { lines: GridLines::All, rows: RowSize::Compact, ..CollectionLook::default() };
    let places = [("top", "Top left", (0, 0)), ("mid", "Record 500, field 20", (500, 20)), ("end", "End", (ACCOUNTS - 1, FIELDS - 1))];

    Ok(view! {
        Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(10.0)) {
            Node(
                style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).align_items(FlexAlign::Center).gap(8.0),
            ) {
                for place in places key |&(id, _, _)| id {
                    Button(
                        test_id: format!("ks-sheet-go-{}", place.peek().0),
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            let (record, field) = place.peek().2;
                            table.select(CellAt { record, field });
                        },
                    ) {
                        Text(place.peek().1)
                    }
                }
                Text("10,000 records with 50 fields. Only what is on the screen is mounted.", style: caption_muted_style)
            }
            Node(style: TypedStyle::new().width_pct(100.0).height_px(420.0)) {
                CollectionView(
                    table: table,
                    columns: vec![Column::new("account").width(120.0)],
                    look: look,
                    accessibility_label: "Accounts",
                    test_id: "ks-sheet",
                    nv_style: move || {
                        let theme = use_theme();
                        Some(TypedStyle::new().radius(theme.radius.md).border(1.0, theme.border.default).overflow_clip())
                    },
                )
            }
        }
    })
}
