//! The deals of a small company in a [`CollectionView`]: as a table, a list, a board or a gallery, grouped, and with
//! parts below a deal.

use std::rc::Rc;

use nativeview_abi::FlexAlign;
use nativeview_ui::nativeview_collection_view::prelude::{
    Aggregate, ChoiceOption, Environment, Field, FieldType, Group, Layout, Rules, Schema, SchemaError, Tint, Titles,
    Total, UseTable, ViewSpec, use_collection,
};
use nativeview_ui::nativeview_query::{Clock, EntityId, EntityRow, EntityStore, EntityValue, FieldMap, Shared, SnapshotStamp};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, CollectionLook, CollectionView, Column, GridLines, ListOption, RowSize, SegmentedControl, Switch,
};
use nativeview_view::{component, view, View};

use crate::sections::caption_muted_style;

const DEALS: usize = 240;
/// 1 January 2027, in days since 1970.
const NEW_YEAR: i64 = 20_819;
const PEOPLE: [&str; 5] = ["Ann Bell", "Bob Carr", "Ines Duarte", "Tom Reyes", "Mia Vogt"];
const COMPANIES: [&str; 12] = [
    "Harbour Logistics", "Kestrel Studio", "Alder & Finch", "Bright Dairy", "Orchid Hotels", "Northwind Clinics",
    "Lumen Books", "Castor Rail", "Pine Security", "Vela Marine", "Juniper Labs", "Marlow Press",
];
const PARTS: [&str; 4] = ["renewal", "training", "second site", "support"];
const STAGES: [(&str, &str, Tint); 5] = [
    ("lead", "Lead", Tint::Gray),
    ("talks", "Talks", Tint::Hue(75)),
    ("offer", "Offer", Tint::Hue(300)),
    ("won", "Won", Tint::Hue(150)),
    ("lost", "Lost", Tint::Hue(25)),
];
const TAGS: [&str; 4] = ["Renewal", "Partner", "Inbound", "Large"];
/// Two colours that go over into each other, as pictures. Every company has one of them.
const LOGOS: [&str; 4] = [
    "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAATklEQVR42mOwSih2SK90y633KWkNrO4Ob5oY2zE9uX8eA1bRzGlLGLCK5s9ZxYBVtHTxBgasolWrtjFgFW3YuIcBq2jb9kMMWEV79p0AAEpwY+Wu7/U0AAAAAElFTkSuQmCC",
    "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAT0lEQVR42mM4UmFzvNbhVJPr2XbPiz2+VyYGXp8Wdmt2FANW0bsL4hiwij5YmsyAVfTxqnQGrKLP12czYBV9tSWfAavo250lDFhFP+yrAACRVXPBfs8vnAAAAABJRU5ErkJggg==",
    "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAATUlEQVR42mMIy3OIKXFNqvLMaPDLaw8q6Q2vmhzdMDOBAato2/xUBqyiPUszGbCKTlqdx4BVdMamIgasovN2lDNgFV2yr5oBq+iqIw0AdYZeQc1PCtMAAAAASUVORK5CYII=",
    "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAATklEQVR42mOo8Mir8ytpCa7siqyfENc6LaV7TuaERfnTGLCKriidw4BVdF3VQgasolsaljNgFd3VupYBq+iB7s0MWEWPTdjBgFX0zLR9ANn6acEy2XGoAAAAAElFTkSuQmCC",
];

/// The time that the store writes on changes, on every platform.
pub(super) struct SinceStart;

impl Clock for SinceStart {
    fn now_ms(&self) -> u64 {
        nativeview_timer::now_ms() as u64
    }
}

fn deals() -> Result<Schema, SchemaError> {
    let stages = STAGES.map(|(id, name, tint)| ChoiceOption::new(id).named(name).tinted(tint));
    Schema::new("deals", vec![
        Field::new("title", FieldType::Text).named("Deal"),
        Field::new("stage", FieldType::choice(stages)).named("Stage"),
        Field::new("owner", FieldType::reference("people")).named("Owner"),
        Field::new("amount", FieldType::Number).named("Amount"),
        Field::new("closes", FieldType::Date).named("Closes"),
        Field::new("tags", FieldType::choices(TAGS)).named("Tags"),
        Field::new("signed", FieldType::Checkbox).named("Signed"),
        Field::new("parent", FieldType::reference("deals")).named("Part of"),
        Field::new("logo", FieldType::Text).named("Logo"),
        // Where people have put a deal among others.
        Field::new("place", FieldType::Rank),
    ])
}

fn deal(at: usize) -> EntityRow {
    // Every sixth deal has two parts.
    let (company, part) = (COMPANIES[at * 7 % COMPANIES.len()], at % 6);
    let parent = (1..=2).contains(&part).then(|| at - part);
    let logo = LOGOS[parent.unwrap_or(at) * 7 % COMPANIES.len() % LOGOS.len()];
    let title = match parent {
        Some(parent) => format!("{}, {}", COMPANIES[parent * 7 % COMPANIES.len()], PARTS[at % PARTS.len()]),
        None => format!("{company} {}", 2025 + at % 3),
    };
    let mut fields = FieldMap::from([
        ("title".to_owned(), title.into()),
        ("stage".to_owned(), STAGES[at * 11 % 23 % STAGES.len()].0.into()),
        ("amount".to_owned(), EntityValue::Float((at * 137 % 96 + 4) as f64 * 1_250.0)),
        ("closes".to_owned(), EntityValue::Int(NEW_YEAR + (at * 53 % 320) as i64)),
        ("tags".to_owned(), EntityValue::List((0..at % 3).map(|tag| EntityValue::from(TAGS[(at + tag) % TAGS.len()])).collect())),
        ("signed".to_owned(), EntityValue::Bool(at.is_multiple_of(4))),
        ("logo".to_owned(), format!("data:image/png;base64,{logo}").into()),
    ]);
    if !at.is_multiple_of(9) {
        fields.insert("owner".to_owned(), EntityValue::Ref(person_id(at % PEOPLE.len())));
    }
    if let Some(parent) = parent {
        fields.insert("parent".to_owned(), EntityValue::Ref(deal_id(parent)));
    }
    EntityRow::new(deal_id(at), fields, 1)
}

fn deal_id(at: usize) -> EntityId {
    format!("deal-{at:04}").as_str().into()
}

fn person_id(at: usize) -> EntityId {
    format!("person-{at}").as_str().into()
}

fn filled_store() -> EntityStore {
    let store = EntityStore::with_clock(Shared::new(SinceStart));
    let people = PEOPLE.iter().enumerate().map(|(at, name)| {
        EntityRow::new(person_id(at), FieldMap::from([("name".to_owned(), (*name).into())]), 1)
    });
    store.apply_table_snapshot("people", people, SnapshotStamp::new(1, 1), true);
    store.apply_table_snapshot("deals", (0..DEALS).map(deal), SnapshotStamp::new(1, 1), true);
    store
}

fn use_deals(spec: LocalSignal<ViewSpec>, can_edit: LocalSignal<bool>) -> Result<UseTable, SchemaError> {
    let store = filled_store();
    let named = Schema::new("people", vec![Field::new("name", FieldType::Text)])?;
    let people = use_collection(&store, named, Environment::default);
    let deals = use_collection(&store, deals()?, Environment::default);
    let names = Rc::new(Titles::new([(people, "name"), (deals, "title")]));
    Ok(deals.use_table(spec, move || {
        let rules = if can_edit.get() { Rules::default() } else { Rules::read_only() };
        Rules { names: names.clone(), ..rules }
    }))
}

fn first_view() -> ViewSpec {
    ViewSpec {
        groups: vec![Group::new("stage")],
        totals: vec![Total { field: Some("amount".to_owned()), aggregate: Aggregate::Sum }],
        fields: ["title", "stage", "owner", "amount", "closes", "tags", "signed"].map(str::to_owned).to_vec(),
        ..ViewSpec::default()
    }
}

#[component]
pub(super) fn CollectionDemo() -> Result<impl View, SchemaError> {
    let spec = LocalSignal::new(first_view());
    let (can_edit, look) = (LocalSignal::new(true), LocalSignal::new(CollectionLook::default()));
    let opened = LocalSignal::new(None::<EntityId>);
    let table = use_deals(spec, can_edit)?;
    let layouts = [("", "Automatic"), ("table", "Table"), ("list", "List"), ("board", "Board"), ("gallery", "Gallery")];
    let heights = [("compact", "Compact"), ("medium", "Medium"), ("roomy", "Roomy")];
    let logos = [("", "No logos"), ("cover", "Large"), ("avatar", "Round")];
    let euros = Column::new("amount").format(|value| match value {
        EntityValue::Float(amount) => format!("€{}", grouped(*amount)),
        _ => String::new(),
    });

    Ok(view! {
        Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(10.0)) {
            Node(
                style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).align_items(FlexAlign::Center).gap(12.0),
            ) {
                SegmentedControl(
                    options: layouts.map(|(id, name)| ListOption::new(id, name)).to_vec(),
                    value: move || Some(spec.with(|spec| spec.layout.kind.clone())),
                    accessibility_label: "Layout",
                    nv_style: TypedStyle::new().width_px(430.0).max_width_pct(100.0),
                    test_id: "ks-deals-layout",
                    on_change: move |kind: String| spec.with_mut(|spec| spec.layout = Layout { kind, ..spec.layout.clone() }),
                )
                SegmentedControl(
                    options: heights.map(|(id, name)| ListOption::new(id, name)).to_vec(),
                    value: move || Some(match look.get().rows {
                        RowSize::Compact => "compact",
                        RowSize::Medium => "medium",
                        RowSize::Roomy => "roomy",
                    }.to_owned()),
                    accessibility_label: "Size of the rows and cards",
                    nv_style: TypedStyle::new().width_px(264.0).max_width_pct(100.0),
                    test_id: "ks-deals-rows",
                    on_change: move |rows: String| look.with_mut(|look| look.rows = match rows.as_str() {
                        "compact" => RowSize::Compact,
                        "roomy" => RowSize::Roomy,
                        _ => RowSize::Medium,
                    }),
                )
                SegmentedControl(
                    options: logos.map(|(id, name)| ListOption::new(id, name)).to_vec(),
                    value: move || Some(spec.with(|spec| spec.layout.roles.keys().next().cloned().unwrap_or_default())),
                    accessibility_label: "Logos",
                    nv_style: TypedStyle::new().width_px(264.0).max_width_pct(100.0),
                    test_id: "ks-deals-logos",
                    on_change: move |role: String| spec.with_mut(|spec| {
                        spec.layout.roles = (!role.is_empty()).then(|| (role, "logo".to_owned())).into_iter().collect();
                    }),
                )
                Switch(
                    label: "Group by stage",
                    test_id: "ks-deals-grouped",
                    checked: move || spec.with(|spec| !spec.groups.is_empty()),
                    on_change: move |is_on: bool| spec.with_mut(|spec| {
                        spec.groups = if is_on { vec![Group::new("stage")] } else { Vec::new() };
                    }),
                )
                Switch(
                    label: "Parts below their deal",
                    test_id: "ks-deals-nested",
                    checked: move || spec.with(|spec| spec.nest.is_some()),
                    on_change: move |is_on: bool| spec.with_mut(|spec| spec.nest = is_on.then(|| "parent".to_owned())),
                )
                Switch(
                    label: "All lines",
                    test_id: "ks-deals-lines",
                    checked: move || look.get().lines == GridLines::All,
                    on_change: move |is_on: bool| look.with_mut(|look| {
                        look.lines = if is_on { GridLines::All } else { GridLines::Rows };
                    }),
                )
                Switch(
                    label: "Boxes around stages",
                    test_id: "ks-deals-boxes",
                    checked: move || look.get().has_boxes,
                    on_change: move |is_on: bool| look.with_mut(|look| look.has_boxes = is_on),
                )
                Switch(
                    label: "Can be edited",
                    test_id: "ks-deals-edit",
                    checked: move || can_edit.get(),
                    on_change: move |is_on: bool| can_edit.set(is_on),
                )
            }
            Node(style: TypedStyle::new().width_pct(100.0).height_px(520.0)) {
                CollectionView(
                    table: table,
                    columns: vec![euros],
                    look: move || look.get(),
                    on_open: move |deal: EntityId| opened.set(Some(deal)),
                    accessibility_label: "Deals",
                    test_id: "ks-deals",
                    nv_style: move || {
                        let theme = use_theme();
                        Some(TypedStyle::new().radius(theme.radius.md).border(1.0, theme.border.default).overflow_clip())
                    },
                )
            }
            Text(
                move || match opened.get() {
                    Some(deal) => format!("Opened: {}", match table.value(&deal, "title") {
                        EntityValue::Text(title) => title,
                        _ => "a deal without a name".to_owned(),
                    }),
                    None => "Open a deal with the arrow in its line, or with a tap in the list or on a card.".to_owned(),
                },
                test_id: "ks-deals-opened",
                style: caption_muted_style,
            )
        }
    })
}

/// A whole number with a comma for every thousand.
fn grouped(number: f64) -> String {
    nativeview_i18n::format_integer(&nativeview_i18n::LocaleId::default(), number.round() as i64)
}
