//! Compiled source for the table and list section of `docs/content/guides/ui-components.mdx`, and its live demo.
#![allow(dead_code, clippy::expect_used)]

// region: collection_view
use nativeview_reactive::LocalSignal;
use nativeview_ui::nativeview_collection_view::prelude::*;
use nativeview_ui::nativeview_query::{EntityStore, EntityValue};
use nativeview_ui::prelude::*;
use nativeview_view::{View, component, view};

#[component]
pub fn Orders(store: EntityStore) -> impl View {
    let schema = Schema::new("orders", vec![
        Field::new("customer", FieldType::Text).named("Customer"),
        Field::new("status", FieldType::choice(["Open", "Shipped", "Closed"])).named("Status"),
        Field::new("total", FieldType::Number).named("Total"),
        Field::new("due", FieldType::Date).named("Due"),
        Field::new("paid", FieldType::Checkbox).named("Paid"),
    ])
    .expect("every field has its own id");
    let spec = LocalSignal::new(ViewSpec {
        fields: ["customer", "status", "total", "due", "paid"].map(str::to_owned).to_vec(),
        groups: vec![Group::new("status")],
        sort: vec![Sort::descending("total")],
        totals: vec![Total::of(Aggregate::Sum, "total")],
        ..ViewSpec::default()
    });
    let orders = use_collection(&store, schema, Environment::default).use_table(spec, Rules::default);
    let euros = |value: &EntityValue| match value {
        EntityValue::Float(total) => format!("€{total:.0}"),
        _ => String::new(),
    };
    view! {
        CollectionView(
            table: orders,
            columns: vec![Column::new("total").format(euros)],
            accessibility_label: "Orders",
            test_id: "orders",
        )
    }
}
// endregion: collection_view

// region: collection_rules
pub fn orders_to_read(orders: UseCollection, spec: LocalSignal<ViewSpec>) -> UseTable {
    orders.use_table(spec, Rules::read_only)
}
// endregion: collection_rules
