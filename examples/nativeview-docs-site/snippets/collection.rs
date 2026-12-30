//! Compiled source for the section on tables, lists, boards, and galleries of `docs/content/guides/ui-components.mdx`, and its live demo.
#![allow(dead_code, clippy::expect_used)]

// region: collection_view
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_ui::nativeview_collection_view::prelude::*;
use nativeview_ui::nativeview_query::{EntityId, EntityStore, EntityValue};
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
        Node(style: TypedStyle::new().flex_col().gap(8.0).width_pct(100.0).height_pct(100.0)) {
            LayoutSwitch(spec: spec)
            CollectionView(
                table: orders,
                columns: vec![Column::new("total").format(euros)],
                accessibility_label: "Orders",
                test_id: "orders",
            )
        }
    }
}
// endregion: collection_view

// region: collection_layouts
#[component]
pub fn LayoutSwitch(spec: LocalSignal<ViewSpec>) -> impl View {
    let layouts = [("", "Automatic"), ("table", "Table"), ("list", "List"), ("board", "Board"), ("gallery", "Gallery")];
    view! {
        SegmentedControl(
            options: layouts.map(|(id, name)| ListOption::new(id, name)).to_vec(),
            value: move || Some(spec.with(|spec| spec.layout.kind.clone())),
            on_change: move |kind: String| spec.with_mut(|spec| spec.layout.kind = kind),
            accessibility_label: "Layout",
            test_id: "orders-layout",
        )
    }
}
// endregion: collection_layouts

// region: collection_pictures
pub fn as_gallery(spec: LocalSignal<ViewSpec>) {
    spec.with_mut(|spec| {
        spec.layout.kind = "gallery".to_owned();
        spec.layout.roles = [("cover".to_owned(), "photo".to_owned())].into();
    });
}
// endregion: collection_pictures

// region: collection_record
#[component]
pub fn OrderPage(orders: UseCollection, id: EntityId, on_show: Callback<Reference>) -> impl View {
    let spec = LocalSignal::new(ViewSpec {
        filter: Some(Formula::Id.equals(id)),
        fields: ["customer", "status", "total", "due", "paid"].map(str::to_owned).to_vec(),
        layout: Layout { kind: "record".to_owned(), ..Layout::default() },
        ..ViewSpec::default()
    });
    view! {
        CollectionView(
            table: orders.use_table(spec, Rules::default),
            on_follow: on_show,
            accessibility_label: "Order",
            test_id: "order",
        )
    }
}
// endregion: collection_record

// region: collection_today
pub fn unpaid_by_due_date(store: &EntityStore, invoices: Schema) -> UseTable {
    let time_zone = nativeview_i18n::system_time_zone().unwrap_or_default();
    let now = use_now(time_zone.clone());
    let invoices = use_collection(store, invoices, move || Environment {
        now_ms: now.get(),
        time_zone: time_zone.clone(),
        ..Environment::default()
    });
    let spec = LocalSignal::new(ViewSpec {
        filter: Some(!field("paid").equals(true)),
        groups: vec![Group::by("due", GroupBy::Ahead)],
        sort: vec![Sort::ascending("due")],
        ..ViewSpec::default()
    });
    invoices.use_table(spec, Rules::default)
}
// endregion: collection_today

// region: collection_rules
pub fn orders_to_read(orders: UseCollection, spec: LocalSignal<ViewSpec>) -> UseTable {
    orders.use_table(spec, Rules::read_only)
}
// endregion: collection_rules
