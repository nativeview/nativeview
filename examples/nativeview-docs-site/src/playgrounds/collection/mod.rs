//! Interactive `"collection-view"` demo: the orders of `snippets/collection.rs` with some records in the store.

use nativeview_query::{Clock, EntityRow, EntityStore, EntityValue, FieldMap, Shared, SnapshotStamp};
use nativeview_ui::nativeview_query;
use nativeview_style::TypedStyle;
use nativeview_ui::use_theme;
use nativeview_view::{View, component, view};

use super::source::region;

#[path = "../../../snippets/collection.rs"]
mod snippet;

/// The `Code` tab shows what runs.
pub fn collection_source() -> String {
    region(include_str!("../../../snippets/collection.rs"), "collection_view").to_owned()
}

const CUSTOMERS: [&str; 9] = [
    "Harbour Logistics", "Kestrel Studio", "Alder & Finch", "Bright Dairy", "Orchid Hotels", "Northwind Clinics",
    "Lumen Books", "Castor Rail", "Pine Security",
];

struct SinceStart;

impl Clock for SinceStart {
    fn now_ms(&self) -> u64 {
        nativeview_timer::now_ms() as u64
    }
}

fn order(at: usize) -> EntityRow {
    let status = ["Open", "Shipped", "Open", "Closed"][at % 4];
    let fields = FieldMap::from([
        ("customer".to_owned(), EntityValue::Text(CUSTOMERS[at % CUSTOMERS.len()].to_owned())),
        ("status".to_owned(), EntityValue::Text(status.to_owned())),
        ("total".to_owned(), EntityValue::Float((at * 137 % 96 + 4) as f64 * 25.0)),
        // From 1 January 2027 on, in days since 1970.
        ("due".to_owned(), EntityValue::Int(20_819 + (at * 53 % 90) as i64)),
        ("paid".to_owned(), EntityValue::Bool(status == "Closed")),
    ]);
    EntityRow::new(format!("order-{at:03}"), fields, 1)
}

#[component]
pub fn CollectionDemo() -> impl View {
    let store = EntityStore::with_clock(Shared::new(SinceStart));
    store.apply_table_snapshot("orders", (0..60).map(order), SnapshotStamp::new(1, 1), true);
    view! {
        Node(
            test_id: "pg-collection-root",
            style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_px(480.0)
                    .radius(theme.radius.md)
                    .border(1.0, theme.border.default)
                    .overflow_clip()
            },
        ) {
            {snippet::Orders::builder().store(store).build()}
        }
    }
}
