//! The page of a record: its fields, and the records that belong to it.

use std::rc::Rc;

use nativeview_abi::FlexAlign;
use nativeview_reactive::{LocalSignal, Memo, StoredValue, untrack};
use nativeview_router::prelude::{Navigator, ScreenPlace, use_is_focused, use_route, use_router, use_screen_place};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AlignSelf, AriaRole, Overflow};
use nativeview_ui::nativeview_collection_view::prelude::{Environment, Formula, Layout, Rules, Sort, ViewSpec, field};
use nativeview_ui::nativeview_query::{EntityId, EntityValue, FieldMap};
use nativeview_ui::parts::use_is_rtl;
use nativeview_ui::{
    Button, ButtonSize, ButtonVariant, CollectionLook, CollectionView, IconButton, Input, ListOption, Reference,
    Phrase, Phrases, SegmentedControl, use_theme,
};
use nativeview_view::{AriaProps, IntoAnyView, Match, Node, SafeArea, SafeAreaEdges, Show, Text, View, use_safe_area_insets};

use super::{Crm, Part, Place, columns, follow, go_on, icon};

type Glyph = &'static [&'static str];
const BACK: Glyph = &["M10 3 5 8l5 5"];
/// The same for people who read from right to left.
const BACK_RTL: Glyph = &["M6 3l5 5-5 5"];
const CLOSE: Glyph = &["M4 4l8 8M12 4l-8 8"];
const LARGER: Glyph = &["M9 3h4v4M13 3 8.5 7.5M7 13H3V9M3 13l4.5-4.5"];
const SMALLER: Glyph = &["M13 7H9V3M9 7l4.5-4.5M3 9h4v4M7 9l-4.5 4.5"];
/// Room beside everything on a page. The lines of its lists begin there too, so a list goes from edge to edge.
const SIDE: f32 = 18.0;
const WIDEST: f32 = 760.0;

/// Records of another table that belong to the one on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Below {
    name: &'static str,
    table: &'static str,
    /// The field there that refers to the record on the page.
    by: &'static str,
    fields: &'static [&'static str],
    /// The field that brings them into their order. The latest comes first where that is a time.
    sort: &'static str,
}

const HISTORY: Below =
    Below { name: "History", table: "history", by: "deal", fields: &["text", "kind", "person", "at"], sort: "at" };

const fn below(part: Part) -> &'static [Below] {
    match part {
        Part::Tasks => &[],
        Part::Deals => &[
            Below { name: "Tasks", table: "tasks", by: "deal", fields: &["title", "done", "due"], sort: "due" },
            HISTORY,
        ],
        Part::Companies => &[
            Below { name: "Deals", table: "deals", by: "company", fields: &["title", "stage", "amount"], sort: "title" },
            Below { name: "People", table: "people", by: "company", fields: &["name", "role"], sort: "name" },
        ],
        Part::People => &[
            Below { name: "Deals", table: "deals", by: "contact", fields: &["title", "stage", "amount"], sort: "title" },
            Below { by: "person", fields: &["text", "kind", "deal", "at"], ..HISTORY },
        ],
    }
}

pub(super) fn page(crm: Crm, part: Part, id: &EntityId) -> impl View + use<> {
    let router = use_router::<Place>();
    let sections = below(part);
    // On a phone, people see one section at a time. Elsewhere they are below each other.
    let shown = LocalSignal::new(String::new());
    let place = use_screen_place();
    let has_tabs = Memo::new(move || place.get() == ScreenPlace::Compact && !sections.is_empty());
    let names = move || {
        let names = ["Details"].into_iter().chain(sections.iter().map(|section| section.name));
        names.map(|name| ListOption::new(if name == "Details" { "" } else { name }, name)).collect::<Vec<_>>()
    };
    let tabs = Show::new(move || has_tabs.get(), move || {
        SegmentedControl::builder()
            .options(names())
            .value(move || Some(shown.get()))
            .on_change(move |name: String| shown.set(name))
            .accessibility_label("Parts of the page")
            .test_id("crm-sections")
            .nv_style(TypedStyle::new().width_pct(100.0))
            .build()
    });
    let content = {
        let id = id.clone();
        Match::new(move || has_tabs.get().then(|| shown.get()), move |only: &Option<String>| {
            let is_shown = |name: &str| only.as_ref().is_none_or(|only| only == name);
            let details = is_shown("").then(|| details(crm, part, &id, router));
            let sections = sections.iter().filter(|section| is_shown(section.name));
            let sections = sections.map(|section| related(crm, *section, &id, router, only.is_none()).into_any_view());
            (details, sections.collect::<Vec<_>>())
        })
    };
    let scroll = Node::new()
        .test_id("crm-scroll")
        .style(|| {
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .flex_basis_px(0.0)
                .min_height_px(0.0)
                .overflow_y(Overflow::Scroll)
                .padding_xy(SIDE, 4.0)
                // It goes on behind the home indicator, and its end can come out from there.
                .padding_bottom(28.0 + use_safe_area_insets().bottom)
        })
        .child(
            Node::new()
                // In a wide window, lines stay short enough to read.
                .style(|| {
                    let style = TypedStyle::new().flex_col().gap(18.0).width_pct(100.0).flex_shrink(0.0);
                    style.max_width_px(WIDEST).align_self(AlignSelf::Center)
                })
                .child(tabs)
                .child(content),
        );
    Node::new()
        .test_id("crm-page")
        .style(move || {
            let theme = use_theme();
            let style = TypedStyle::new().flex_col().width_pct(100.0).height_pct(100.0).min_width_px(0.0);
            let style = style.bg(theme.surface.base);
            // Between the page and the list beside it.
            match (place.get() == ScreenPlace::Detail, use_is_rtl(None)) {
                (true, false) => style.border_left_width(1.0).border_left_color(theme.border.subtle),
                (true, true) => style.border_right_width(1.0).border_right_color(theme.border.subtle),
                _ => style,
            }
        })
        .child(
            SafeArea::new()
                .edges(SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL)
                .nv_style(TypedStyle::new().flex_grow(1.0).min_height_px(0.0))
                .child((head(part, id, router), scroll)),
        )
}

/// The buttons above a page.
fn head(part: Part, id: &EntityId, router: Navigator<Place>) -> impl View + use<> {
    let is_shown = use_is_focused();
    // While the page goes away, it still says what it was opened from.
    let last = StoredValue::new((None::<Place>, false));
    let before = Memo::new(move || {
        router.rev_signal().get();
        if is_shown.get() {
            last.set((router.previous_route(), router.primary_route().is_some()));
        }
        last.get()
    });
    let has_list = Memo::new(move || before.with(|(_, has_list)| *has_list));
    // region: beside
    let place = use_screen_place();
    // The page stays the same one when only this changes.
    let route = use_route::<Place>();
    let is_full = Memo::new(move || route.with(Place::is_full));
    let other = Place::Record { part, id: id.as_str().to_owned(), is_full: false };
    let beside = Match::new(move || (place.get(), is_full.get(), has_list.get()), move |&(at, is_full, has_list)| {
        let choice = match at {
            ScreenPlace::Detail => Some((LARGER, "Use the whole window")),
            ScreenPlace::Alone if is_full && has_list => Some((SMALLER, "Show it beside the list")),
            // Without room for two, or without a list, there is nothing to choose.
            _ => None,
        };
        let other = other.with_size(!is_full);
        choice.map(|(paths, name)| {
            (
                button(paths, name, "crm-size", move || drop(router.replace(other.clone()))),
                button(CLOSE, "Close", "crm-close", move || drop(router.pop_to_root())),
            )
        })
    });
    // endregion: beside
    // Beside its list, a page goes back to the record that led here. Elsewhere, this is the way out of it.
    let back = Match::new(
        move || (place.get() == ScreenPlace::Detail, before.with(|(before, _)| before.clone()), use_is_rtl(None)),
        move |(is_beside, before, is_rtl): &(bool, Option<Place>, bool)| {
            let name = match before {
                Some(Place::Record { .. }) => "Back",
                _ if *is_beside => return None,
                Some(Place::All(part)) => part.name(),
                // People came here from outside.
                None => part.name(),
            };
            let label = Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(4.0))
                .child(icon(if *is_rtl { BACK_RTL } else { BACK }, 16.0))
                .child(Text(name));
            Some(
                Button::builder()
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .accessibility_label(if name == "Back" { name.to_owned() } else { format!("Back to {}", name.to_lowercase()) })
                    .test_id("crm-back")
                    .on_press(move |()| {
                        if router.pop().is_err() {
                            let _ = router.replace(Place::All(part));
                        }
                    })
                    .children(label.into_any_view())
                    .build(),
            )
        },
    );
    Node::new()
        .style(|| {
            let style = TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(2.0).flex_shrink(0.0);
            style.padding_xy(10.0, 6.0).min_height_px(48.0)
        })
        .child(back)
        .child(Node::new().style(TypedStyle::new().flex_grow(1.0)))
        .child(beside)
}

fn button(paths: Glyph, name: &'static str, id: &'static str, press: impl Fn() + 'static) -> impl View {
    IconButton::builder()
        .accessibility_label(name)
        .size(ButtonSize::Sm)
        .test_id(id)
        .on_press(move |()| press())
        .children(icon(paths, 16.0).into_any_view())
        .build()
}

/// The fields of the record.
fn details(crm: Crm, part: Part, id: &EntityId, router: Navigator<Place>) -> impl View + use<> {
    let (fields, roles): (&[&str], &[(&str, &str)]) = match part {
        Part::Tasks => (&["title", "done", "deal", "due"], &[]),
        Part::Deals => (&["title", "stage", "amount", "company", "contact", "closes"], &[]),
        Part::Companies => (&["name", "status", "city", "size"], &[("cover", "picture")]),
        Part::People => (&["name", "role", "company", "email"], &[("avatar", "name")]),
    };
    let spec = LocalSignal::new(ViewSpec {
        filter: Some(Formula::Id.equals(id.clone())),
        fields: fields.iter().map(|field| (*field).to_owned()).collect(),
        layout: Layout {
            kind: "record".to_owned(),
            roles: roles.iter().map(|(role, field)| ((*role).to_owned(), (*field).to_owned())).collect(),
            ..Layout::default()
        },
        ..ViewSpec::default()
    });
    let table = crm.table(part.table(), spec, Rules { add: false, ..Rules::default() });
    let view = CollectionView::builder()
        .table(table)
        .columns(columns())
        .look(CollectionLook { is_footer_hidden: true, ..CollectionLook::default() })
        .on_follow(move |reference: Reference| follow(router, &reference))
        .accessibility_label("Details")
        .test_id("crm-details")
        .build();
    Node::new().style(TypedStyle::new().flex_col().flex_shrink(0.0).width_pct(100.0)).child(view)
}

/// The records that belong to this one, and a way to add one.
fn related(crm: Crm, section: Below, id: &EntityId, router: Navigator<Place>, has_title: bool) -> impl View + use<> {
    let is_history = section.table == HISTORY.table;
    let sort = if is_history { Sort::descending(section.sort) } else { Sort::ascending(section.sort) };
    let spec = LocalSignal::new(ViewSpec {
        filter: Some(field(section.by).equals(id.clone())),
        sort: vec![sort],
        fields: section.fields.iter().map(|field| (*field).to_owned()).collect(),
        layout: Layout { kind: "list".to_owned(), ..Layout::default() },
        ..ViewSpec::default()
    });
    // What happened comes in through the line above it, which knows when that was.
    let rules = Rules { add: !is_history, ..Rules::default() };
    let table = crm.table(section.table, spec, rules);
    let builder = CollectionView::builder()
        .table(table)
        .columns(columns())
        .look(CollectionLook { is_in_page: true, is_footer_hidden: true, ..CollectionLook::default() })
        .accessibility_label(section.name)
        .test_id(section.table);
    let view = match Part::of(section.table) {
        Some(part) => {
            // Its filter is not one that people have set.
            let says = Phrases::from(move |phrase: &Phrase<'_>| match phrase {
                Phrase::NoMatch => Some(format!("No {} yet", section.name.to_lowercase())),
                _ => None,
            });
            builder.phrases(says).on_open(move |record: EntityId| go_on(router, part, &record)).build().into_any_view()
        }
        None => builder.empty(|()| Text("Nothing happened yet.").into_any_view()).build().into_any_view(),
    };
    let title = has_title.then(|| {
        Text(section.name).aria(AriaProps::new().role(AriaRole::Heading).level(2_u8)).style(|| {
            let theme = use_theme();
            TypedStyle::new().color(theme.text.secondary).font_size(theme.scaled_control_px(13.0)).font_weight(600)
        })
    });
    Node::new()
        .test_id(format!("crm-{}", section.name.to_lowercase()))
        .style(TypedStyle::new().flex_col().gap(8.0).flex_shrink(0.0).width_pct(100.0))
        .child(title)
        .child(is_history.then(|| note(crm, section, id)))
        .child(Node::new().style(TypedStyle::new().flex_col().margin_x(-SIDE)).child(view))
}

/// Where people write down what happened. It happens now.
fn note(crm: Crm, section: Below, id: &EntityId) -> impl View + use<> {
    let text = LocalSignal::new(String::new());
    let is_empty = Memo::new(move || text.with(|text| text.trim().is_empty()));
    let id = id.clone();
    let write = Rc::new(move |kind: &str| {
        let written = untrack(|| text.get());
        if written.trim().is_empty() {
            return;
        }
        let fields = FieldMap::from([
            ("text".to_owned(), written.trim().into()),
            ("kind".to_owned(), kind.into()),
            ("at".to_owned(), EntityValue::Int(crm.tables.history.environment(|now: &Environment| now.now_ms))),
            (section.by.to_owned(), EntityValue::Ref(id.clone())),
        ]);
        if crm.tables.history.insert([fields]).is_ok() {
            text.set(String::new());
        }
    });
    let enter = Rc::clone(&write);
    let input = Input::builder()
        .value(move || text.get())
        .on_change(move |now: String| text.set(now))
        .on_submit(move |_: String| enter("note"))
        .placeholder("What happened?")
        .accessibility_label("What happened")
        .test_id("crm-note")
        .nv_style(TypedStyle::new().flex_grow(1.0).flex_basis_px(0.0).min_width_px(0.0))
        .build();
    let save = move |kind: &'static str, name: &'static str| {
        let write = Rc::clone(&write);
        Button::builder()
            .label(name)
            .variant(ButtonVariant::Secondary)
            .size(ButtonSize::Sm)
            .disabled(move || is_empty.get())
            .test_id(format!("crm-note-{kind}"))
            .on_press(move |()| write(kind))
            .build()
    };
    Node::new()
        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0).width_pct(100.0))
        .child(input)
        .child(save("note", "Note"))
        .child(save("call", "Call"))
}
