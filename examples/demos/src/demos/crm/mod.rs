//! A small CRM: tasks, deals, companies and people, and what happened with them so far.
//!
//! Everything here is a `CollectionView` of one store. The tasks are a list in groups by when they are due, the deals a
//! board with a stage for every option of a field, companies and people are galleries, and the page of a record is the
//! same view turned on its side. Each of them is a `ViewSpec`, so people can look at the same records in another way.
//! The router keeps a page open beside its list where there is room, and puts it over the list on a phone.

mod all;
mod data;
mod record;
#[cfg(test)]
mod tests;

use std::rc::Rc;

use nativeview_abi::oklch::oklch_to_srgb_rgba;
use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexJustify};
use nativeview_reactive::{LocalSignal, StoredValue};
use nativeview_router::prelude::*;
use nativeview_router::{QueryParams, TabSpec, Tabs, TopTabNavigator};
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_ui::nativeview_collection_view::prelude::{Rules, SchemaError, Titles, UseTable, ViewSpec};
use nativeview_ui::nativeview_query::{EntityId, EntityValue};
use nativeview_ui::{CellContext, Column, Icon, IconSize, IconSource, Reference, use_theme};
use nativeview_view::{AnyView, IntoAnyView, Node, Text, View, component};

use data::Tables;

/// With less room than this, the parts of the CRM are in a bar at the bottom.
const SIDEBAR_FROM: f32 = 700.0;

/// The parts of the CRM. Each has the records of a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Tasks,
    Deals,
    Companies,
    People,
}

impl Part {
    const ALL: [Self; 4] = [Self::Tasks, Self::Deals, Self::Companies, Self::People];

    const fn name(self) -> &'static str {
        match self {
            Self::Tasks => "Tasks",
            Self::Deals => "Deals",
            Self::Companies => "Companies",
            Self::People => "People",
        }
    }

    const fn icon(self) -> &'static [&'static str] {
        match self {
            Self::Tasks => &["M8 2a6 6 0 1 1 0 12a6 6 0 1 1 0-12z", "M5.4 8.2l1.8 1.8 3.4-3.8"],
            Self::Deals => &["M2.5 3h3v10h-3zM6.5 3h3v6.5h-3zM10.5 3h3v8.5h-3z"],
            Self::Companies => &["M3 13.5V3.2l6-1.4v11.7M9 6l4 1v6.5M1.8 13.5h12.4", "M5.4 5.4h1.2M5.4 8h1.2M5.4 10.6h1.2"],
            Self::People => &["M8 2.6a2.7 2.7 0 1 1 0 5.4a2.7 2.7 0 1 1 0-5.4z", "M2.8 13.6c.6-2.6 2.6-4 5.2-4s4.6 1.4 5.2 4"],
        }
    }

    /// The table its records are in.
    const fn table(self) -> &'static str {
        match self {
            Self::Tasks => "tasks",
            Self::Deals => "deals",
            Self::Companies => "companies",
            Self::People => "people",
        }
    }

    fn of(table: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|part| part.table() == table)
    }
}

/// Where people are in the CRM.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    /// All records of a part.
    All(Part),
    /// The page of a record. It has the whole window if it `is_full`.
    Record { part: Part, id: String, is_full: bool },
}

impl Place {
    fn record(part: Part, id: &EntityId) -> Self {
        Self::Record { part, id: id.as_str().to_owned(), is_full: false }
    }

    /// Whether it is a page that has the whole window.
    const fn is_full(&self) -> bool {
        matches!(self, Self::Record { is_full: true, .. })
    }

    /// The same record, with the whole window or without.
    fn with_size(&self, is_full: bool) -> Self {
        match self {
            Self::Record { part, id, .. } => Self::Record { part: *part, id: id.clone(), is_full },
            Self::All(part) => Self::All(*part),
        }
    }
}

impl Routable for Place {
    fn parse_path(path: &str, query: &QueryParams) -> Option<Self> {
        let path = path.trim_matches('/');
        let (table, id) = path.split_once('/').map_or((path, None), |(table, id)| (table, Some(id)));
        let part = Part::of(table)?;
        Some(match id {
            Some(id) => Self::Record { part, id: id.to_owned(), is_full: query.get("full").is_some() },
            None => Self::All(part),
        })
    }

    fn to_path(&self) -> String {
        match self {
            Self::All(part) => format!("/{}", part.table()),
            Self::Record { part, id, is_full } => {
                format!("/{}/{id}{}", part.table(), if *is_full { "?full=1" } else { "" })
            }
        }
    }

    // region: split
    fn presentation(&self) -> RoutePresentation {
        match self {
            Self::All(_) => RoutePresentation::Push,
            Self::Record { .. } => RoutePresentation::Split,
        }
    }

    fn detail_width(&self) -> Option<f32> {
        self.is_full().then_some(1.0)
    }
    // endregion: split
}

/// What all screens share.
#[derive(Clone, Copy)]
struct Crm {
    tables: Tables,
    names: StoredValue<Rc<Titles>>,
    /// How people look at each part. It stays as they left it.
    specs: [LocalSignal<ViewSpec>; 4],
}

impl Crm {
    fn new() -> Result<Self, SchemaError> {
        let tables = Tables::filled()?;
        Ok(Self {
            tables,
            names: StoredValue::new(tables.names()),
            specs: Part::ALL.map(|part| LocalSignal::new(all::first_view(part))),
        })
    }

    /// The records of a table, for the component that calls this.
    fn table(self, table: &str, spec: LocalSignal<ViewSpec>, rules: Rules) -> UseTable {
        let names: Rc<Titles> = self.names.with(Rc::clone);
        self.tables.named(table).use_table(spec, move || Rules { names: names.clone(), ..rules.clone() })
    }
}

/// How the fields are shown that do not follow from their type.
fn columns() -> Vec<Column> {
    let euros = |value: &EntityValue| match value {
        EntityValue::Float(amount) => format!("€{}", grouped(*amount)),
        _ => String::new(),
    };
    let picture = |cell: CellContext| match cell.value() {
        EntityValue::Int(hue) => drawn(hue as f32).into_any_view(),
        _ => ().into_any_view(),
    };
    let people = |value: &EntityValue| match value {
        EntityValue::Int(1) => "1 person".to_owned(),
        EntityValue::Int(count) => format!("{} people", grouped(*count as f64)),
        _ => String::new(),
    };
    vec![
        Column::new("amount").format(euros),
        Column::new("size").format(people),
        Column::new("picture").render(picture),
    ]
}

/// A whole number with a comma for every thousand.
fn grouped(number: f64) -> String {
    let digits = format!("{:.0}", number.abs());
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    if number < 0.0 { format!("-{text}") } else { text }
}

/// The picture of a company: hills in one colour, so that nothing has to be loaded.
fn drawn(hue: f32) -> Node {
    let of = move |light: f32, chroma: f32| {
        let is_dark = use_theme().is_dark();
        oklch_to_srgb_rgba(if is_dark { light - 0.46 } else { light }, chroma, hue, 255)
    };
    let hill = move |x: f32, y: f32, size: f32, light: f32| {
        Node::new().style(move || {
            TypedStyle::new()
                .position_absolute()
                .inset_left(Dimension::Percent(x))
                .inset_top(Dimension::Percent(y))
                .width_pct(size)
                .aspect_ratio(1.0)
                .border_radius(999.0)
                .bg(of(light, 0.09))
        })
    };
    Node::new()
        .style(move || {
            let sky = [GradientStop::new(0.0, of(0.93, 0.05)), GradientStop::new(1.0, of(0.86, 0.08))];
            TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .height_pct(100.0)
                .overflow_clip()
                .linear_gradient(180.0, sky)
        })
        .child(hill(48.0, 34.0, 70.0, 0.8))
        .child(hill(-14.0, 48.0, 78.0, 0.72))
}

/// An icon in the color of the text around it.
fn icon(paths: &'static [&'static str], size: f32) -> impl View {
    Icon::builder()
        .icon(IconSource::from_stroked_paths(16.0, 16.0, 1.4, paths))
        .size(move || IconSize::Px(use_theme().scaled_control_px(size)))
        .build()
}

/// The CRM in small: three stages of a board.
#[must_use]
pub fn preview() -> AnyView {
    let card = |width: f32| {
        let bar = move |share: f32, is_name: bool| {
            Node::new().style(move || {
                let theme = use_theme();
                let color = if is_name { theme.text.primary.with_alpha(150) } else { theme.text.primary.with_alpha(50) };
                TypedStyle::new().width_pct(share).height_px(5.0).radius(2.5).bg(color)
            })
        };
        Node::new()
            .style(|| {
                let theme = use_theme();
                let style = TypedStyle::new().flex_col().gap(6.0).padding(9.0).radius(7.0).width_pct(100.0);
                style.bg(theme.surface.raised).border(1.0, theme.border.subtle)
            })
            .child(bar(width, true))
            .child(bar(width * 0.55, false))
    };
    let stage = |hue: f32, widths: &[f32]| {
        let cards: Vec<AnyView> = widths.iter().map(|width| card(*width).into_any_view()).collect();
        Node::new()
            .style(TypedStyle::new().flex_col().gap(8.0).flex_grow(1.0).flex_basis_px(0.0).min_width_px(0.0))
            .child(Node::new().style(TypedStyle::new().width_px(34.0).height_px(9.0).radius(4.5).bg(accent(hue))))
            .children(cards)
    };
    Node::new()
        .style(|| {
            TypedStyle::new()
                .flex_row()
                .justify_content(FlexJustify::Center)
                .align_items(FlexAlign::FlexStart)
                .gap(12.0)
                .width_pct(100.0)
                .height_pct(100.0)
                .padding(20.0)
                .overflow_clip()
                .bg(use_theme().surface.base)
        })
        .child(stage(300.0, &[78.0, 60.0, 84.0]))
        .child(stage(75.0, &[88.0, 70.0]))
        .child(stage(150.0, &[64.0, 82.0]))
        .into_any_view()
}

const fn accent(hue: f32) -> ColorRgba {
    oklch_to_srgb_rgba(0.7, 0.13, hue, 255)
}

/// The CRM.
#[must_use]
pub fn view() -> AnyView {
    CrmDemo::builder().build().into_any_view()
}

#[component]
fn CrmDemo() -> impl View {
    let crm = match Crm::new() {
        Ok(crm) => crm,
        Err(error) => return Text(error.to_string()).into_any_view(),
    };
    // region: screens
    let tabs = Part::ALL.map(|part| TabSpec::new(part, part.table(), Place::All(part)).label(part.name()));
    let parts = TopTabNavigator::<Part, Place>::new()
        .bottom()
        .aria_label("Parts of the CRM")
        .icon(|part: Part| icon(part.icon(), 19.0))
        .tab_bar_hide_on_keyboard(true)
        .adaptation(TabBarAdaptation::SidebarAdaptable { breakpoint_px: SIDEBAR_FROM });
    let screens = Tabs::new(tabs.into(), Part::Tasks, move |place: &Place| match place {
        Place::All(part) => all::page(crm, *part).into_any_view(),
        Place::Record { part, id, .. } => record::page(crm, *part, &id.as_str().into()).into_any_view(),
    });
    let crm_view = screens.detail_width(0.42).with_edge_swipe_back(EdgeSwipeConfig::new()).child(parts);
    // endregion: screens
    Node::new()
        .test_id("crm")
        .style(|| {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .width_pct(100.0)
                .height_pct(100.0)
                .min_height_px(0.0)
                .bg(theme.surface.base)
                .color(theme.text.primary)
        })
        .child(crm_view)
        .into_any_view()
}

/// Shows the record that a field refers to.
fn follow(router: Navigator<Place>, reference: &Reference) {
    if let Some(part) = Part::of(&reference.table) {
        go_on(router, part, &reference.record);
    }
}

/// Goes on from one record to another. If the first has the whole window, so has the next.
fn go_on(router: Navigator<Place>, part: Part, record: &EntityId) {
    let now = router.current_route();
    let place = Place::Record { part, id: record.as_str().to_owned(), is_full: now.is_full() };
    // A record that leads to itself is open already.
    if now != place {
        let _ = router.push(place);
    }
}
