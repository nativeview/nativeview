//! The page with all records of a part.

use nativeview_abi::FlexAlign;
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_router::prelude::use_router;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_ui::nativeview_collection_view::prelude::{
    Aggregate, Formula, Group, GroupBy, Layout, Order, Rules, Sort, Total, ViewSpec, field,
};
use nativeview_ui::nativeview_query::EntityId;
use nativeview_ui::{CollectionView, ListOption, Reference, SegmentedControl, use_theme};
use nativeview_view::{AriaProps, Node, SafeArea, SafeAreaEdges, Text, View};

use super::{Crm, Part, Place, columns, follow};

/// All switches beside the name of the part need this much room, before the scale of the text.
const SWITCHES_FROM: f32 = 520.0;
/// The line with the name of a part has room for a switch, also where there is none: the tops of all parts look the same.
const LINE: f32 = 36.0;

/// How people see a part when they come there for the first time.
pub(super) fn first_view(part: Part) -> ViewSpec {
    let seeing = |fields: &[&str]| fields.iter().map(|field| (*field).to_owned()).collect::<Vec<_>>();
    let as_a = |kind: &str, roles: &[(&str, &str)]| Layout {
        kind: kind.to_owned(),
        roles: roles.iter().map(|(role, field)| ((*role).to_owned(), (*field).to_owned())).collect(),
        ..Layout::default()
    };
    match part {
        Part::Tasks => ViewSpec {
            filter: Some(open()),
            sort: vec![Sort::ascending("due"), Sort::ascending("title")],
            groups: vec![Group { by: GroupBy::Ahead, order: Order::Ascending, ..Group::new("due") }],
            fields: seeing(&["title", "done", "deal", "due"]),
            layout: as_a("list", &[]),
            ..ViewSpec::default()
        },
        Part::Deals => ViewSpec {
            groups: vec![Group::new("stage")],
            totals: vec![Total::of(Aggregate::Sum, "amount")],
            fields: seeing(&["title", "stage", "amount", "company", "closes"]),
            layout: as_a("board", &[]),
            ..ViewSpec::default()
        },
        Part::Companies => ViewSpec {
            sort: vec![Sort::ascending("name")],
            fields: seeing(&["name", "status", "city", "size"]),
            layout: as_a("gallery", &[("cover", "picture")]),
            ..ViewSpec::default()
        },
        Part::People => ViewSpec {
            sort: vec![Sort::ascending("name")],
            fields: seeing(&["name", "role", "company"]),
            layout: as_a("gallery", &[("avatar", "name")]),
            ..ViewSpec::default()
        },
    }
}

/// Tasks that somebody still has to do.
fn open() -> Formula {
    !field("done").equals(true)
}

/// The ways to look at a part, the usual one first.
const fn layouts(part: Part) -> &'static [(&'static str, &'static str)] {
    match part {
        Part::Tasks => &[("list", "List"), ("board", "Board"), ("table", "Table")],
        Part::Deals => &[("board", "Board"), ("list", "List"), ("table", "Table")],
        Part::Companies | Part::People => &[("gallery", "Gallery"), ("list", "List"), ("table", "Table")],
    }
}

pub(super) fn page(crm: Crm, part: Part) -> impl View {
    let router = use_router::<Place>();
    let spec = crm.specs[part as usize];
    let table = crm.table(part.table(), spec, Rules::default());
    let width = LocalSignal::new(0.0_f32);
    let has_room = Memo::new(move || width.get() >= use_theme().scaled_control_px(SWITCHES_FROM));
    let title = Node::new()
        .style(|| {
            let line = use_theme().scaled_control_px(LINE);
            TypedStyle::new().flex_row().align_items(FlexAlign::Center).min_height_px(line).flex_grow(1.0).flex_shrink(0.0)
        })
        .child(
            Text(part.name())
                .aria(AriaProps::new().role(AriaRole::Heading).level(1_u8))
                .style(|| TypedStyle::new().font_size(use_theme().scaled_control_px(22.0)).font_weight(650)),
        );
    let show_done = (part == Part::Tasks).then(|| {
        SegmentedControl::builder()
            .options([("open", "Open"), ("done", "Done")].map(|(id, name)| ListOption::new(id, name)).to_vec())
            .value(move || Some(if spec.with(|spec| spec.filter == Some(open())) { "open" } else { "done" }.to_owned()))
            .on_change(move |which: String| spec.with_mut(|spec| {
                spec.filter = Some(if which == "open" { open() } else { field("done").equals(true) });
            }))
            .accessibility_label("Which tasks")
            .test_id("crm-which")
            .nv_style(|| Some(TypedStyle::new().width_px(use_theme().scaled_control_px(132.0))))
            .build()
    });
    let layout = SegmentedControl::builder()
        .options(layouts(part).iter().map(|(id, name)| ListOption::new(*id, *name)).collect::<Vec<_>>())
        .value(move || Some(spec.with(|spec| spec.layout.kind.clone())))
        .on_change(move |kind: String| spec.with_mut(|spec| spec.layout.kind = kind))
        .accessibility_label("Layout")
        .test_id("crm-layout")
        // On a phone, it has a line of its own.
        .nv_style(move || {
            let style = TypedStyle::new();
            Some(if has_room.get() { style.width_px(use_theme().scaled_control_px(210.0)) } else { style.width_pct(100.0) })
        })
        .build();
    let head = Node::new()
        .style(|| {
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(10.0)
                .flex_shrink(0.0)
                .padding_xy(18.0, 10.0)
        })
        .child(title)
        .child(show_done)
        .child(layout);
    let view = CollectionView::builder()
        .table(table)
        .columns(columns())
        .on_open(move |record: EntityId| {
            // The list stays beside a page, so the next one takes its place.
            let place = Place::record(part, &record);
            let _ = match router.current_route() {
                Place::All(_) => router.push(place),
                Place::Record { .. } => router.pop_to_root().and_then(|_| router.push(place)),
            };
        })
        .on_follow(move |reference: Reference| follow(router, &reference))
        .accessibility_label(part.name())
        .test_id(part.table())
        .build();
    Node::new()
        .test_id(format!("crm-{}", part.table()))
        .on_resize(move |cx| width.set(cx.event().width()))
        .style(|| {
            TypedStyle::new().flex_col().width_pct(100.0).height_pct(100.0).min_width_px(0.0).bg(use_theme().surface.base)
        })
        .child(SafeArea::new().edges(SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL).child(head))
        // It reaches every edge of the page, and keeps what people read away from the notch and the home indicator itself.
        .child(Node::new().style(TypedStyle::new().flex_col().flex_grow(1.0).min_height_px(0.0)).child(view))
}
