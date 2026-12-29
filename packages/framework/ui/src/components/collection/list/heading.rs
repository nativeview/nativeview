//! The heading of a group.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_collection_view::prelude::{Aggregate, Field, GroupRef};
use nativeview_reactive::{Memo, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{AriaProps, IntoAnyView, KeyedRemount, Node, Show, Text, View};

use super::{List, Path, SIDE, Stop, counted, roomy};
use crate::components::collection::footer::count_in;
use crate::components::collection::{Phrase, cell, parts};
use crate::theme::use_theme;

/// What a heading says about its group.
#[derive(Clone, PartialEq, Default)]
struct Facts {
    len: usize,
    is_open: bool,
    totals: Vec<Sum>,
}

/// What the records of a group add up to.
#[derive(Clone, PartialEq)]
struct Sum {
    name: String,
    text: String,
    /// It stands right above the numbers it is made of, so nobody has to see its name.
    is_plain: bool,
}

/// The heading of the group at the end of a path. All of it opens and closes the group.
///
/// `line` is where it stands. The copy that stays at the top while the group scrolls has none, and is not there for
/// screen readers.
pub(super) fn heading(list: List, path: Path, line: Option<Memo<usize>>) -> impl View {
    let (frame, table) = (list.frame, list.frame.table);
    let depth = path.len().saturating_sub(1);
    let group = untrack(|| table.spec().with(|spec| spec.groups.get(depth).cloned()));
    let shared = group.and_then(|group| Some((frame.field(&group.field)?, group.by, path.last()?.clone())));
    let facts = Memo::new({
        let path = path.clone();
        move || {
            let wanted = Wanted::of(list);
            // Totals change with the values, and not only when lines do.
            table.view().read(|_| ());
            let found = table.read(|shown| {
                let group = shown.view.group(&path)?;
                Some((group.len(), shown.outline.is_open(&path), wanted.numbers(&group)))
            });
            let (len, is_open, numbers) = found.flatten().unwrap_or_default();
            Facts { len, is_open, totals: wanted.sums(numbers) }
        }
    });
    let is_open = Memo::new(move || facts.with(|facts| facts.is_open));
    let has_ring = Memo::new({
        let path = path.clone();
        move || list.has_ring.get() && list.stop.with(|stop| matches!(stop, Some(Stop::Heading(at)) if *at == path))
    });
    let name = Memo::new({
        let shared = shared.clone();
        move || shared.as_ref().map(|(field, by, value)| cell::group_name(frame, field, *by, value)).unwrap_or_default()
    });
    let add_label = move || frame.say(Phrase::AddTo(&name.get()));
    let label = move || {
        facts.with(|facts| {
            let (count, _) = parts::records(frame, facts.len);
            let sums = facts.totals.iter().map(|sum| format!("{} {}", sum.name, sum.text));
            [name.get(), count].into_iter().chain(sums).collect::<Vec<_>>().join(", ")
        })
    };
    let aria = match line {
        Some(_) => AriaProps::new()
            .role(AriaRole::TreeItem)
            .level(u8::try_from(depth + 1).unwrap_or(u8::MAX))
            .expanded(move || Some(if is_open.get() { AriaTriState::True } else { AriaTriState::False }))
            .label(label),
        None => AriaProps::new().hidden(true),
    };
    let id = move || match line {
        Some(line) => list.id(line.get()),
        None => frame.id(format_args!("pinned-{depth}")),
    };
    let add_id = move || {
        Some(match line {
            Some(line) => frame.id(format_args!("add-{}", line.get())),
            None => frame.id(format_args!("pinned-add-{depth}")),
        })
    };
    let can_add = Memo::new(move || table.rules(|rules| rules.add));
    let into = path.clone();
    Node::new()
        .debug_id(id)
        .test_id(id)
        .aria(aria)
        .with(line.map(|line| counted(list, line)))
        .style(move || {
            let theme = use_theme();
            let edges = list.edges.get();
            let style = TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(8.0)
                .width_pct(100.0)
                .min_height_px(theme.scaled_control_px(44.0).max(44.0))
                .padding_left(SIDE + edges.left)
                .padding_right(SIDE + edges.right)
                .bg(parts::shaded(&theme, 10))
                .border_bottom_width(1.0)
                .border_bottom_color(theme.border.subtle)
                .color(theme.text.primary)
                .font_size(theme.typography.ui.size)
                .font_weight(550)
                .cursor(CursorKind::Pointer);
            if has_ring.get() { style.outline(2.0, theme.border.focus).outline_offset(-2.0) } else { style }
        })
        .on_press(move |cx| {
            cx.stop_propagation();
            list.has_ring.set(false);
            if !list.put_back() {
                list.set_open(&path, !untrack(|| is_open.get()));
            }
        })
        .child(
            // One item of the line, so that the first level has no gap more than the others.
            Node::new()
                .style(|| TypedStyle::new().flex_row().color(use_theme().text.secondary).flex_shrink(0.0))
                .child(parts::indent(depth))
                .child(parts::chevron(move || list.is_rtl.get(), move || is_open.get())),
        )
        .child(shared.as_ref().map(|(field, by, value)| cell::heading(frame, field, *by, value)))
        .child(Text(move || facts.with(|facts| count_in(frame, facts.len))).style(|| quiet().flex_shrink(0.0)))
        .child(Show::new(move || can_add.get(), move || {
            let into = into.clone();
            let add = move || {
                if !list.put_back() {
                    list.add(&into);
                }
            };
            let icon = parts::line_icon(parts::PLUS, 16.0);
            roomy(11.0, add.clone(), parts::button(add_id, add_label, icon, add))
        }))
        .child(Node::new().style(|| TypedStyle::new().flex_grow(1.0)))
        .child(
            Node::new()
                // A long name gets shorter before a number does.
                .style(|| {
                    TypedStyle::new()
                        .flex_row()
                        .flex_shrink(0.0)
                        .max_width_pct(60.0)
                        .justify_content(FlexJustify::FlexEnd)
                        .gap(16.0)
                        .overflow_clip()
                })
                .child(KeyedRemount::new(move || facts.with(|facts| facts.totals.clone()), |sums: &Vec<Sum>| {
                    let texts = sums.iter().map(|sum| {
                        if sum.is_plain { sum.text.clone() } else { format!("{} {}", sum.name, sum.text) }
                    });
                    texts.map(|text| Text(text).style(quiet).into_any_view()).collect::<Vec<_>>()
                })),
        )
}

fn quiet() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new().color(theme.text.secondary).font_weight(450).tabular_nums().min_width_px(0.0).max_lines(1)
}

/// The totals that the view asks for, in the order in which a heading shows them.
///
/// The one that belongs above the numbers at the end of the lines is the last, and the only one without its name. On a
/// phone, there is room for one.
struct Wanted {
    list: List,
    /// With their place in [`ViewSpec::totals`](nativeview_collection_view::prelude::ViewSpec::totals).
    totals: Vec<(usize, Rc<Field>, Aggregate)>,
    end: Option<String>,
    is_wide: bool,
}

impl Wanted {
    /// The caller runs again when the view asks for something else.
    fn of(list: List) -> Self {
        let end = list.fields.with(|fields| fields.end.as_ref().map(|field| field.id.clone()));
        let mut totals: Vec<_> = list.frame.table.spec().with(|spec| {
            let totals = spec.totals.iter().enumerate();
            // The number of records is there already.
            totals.filter_map(|(at, total)| Some((at, list.frame.field(total.field.as_deref()?)?, total.aggregate))).collect()
        });
        totals.sort_by_key(|(_, field, _)| Some(&field.id) == end.as_ref());
        Self { list, totals, end, is_wide: list.is_wide.get() }
    }

    fn numbers(&self, group: &GroupRef<'_>) -> Vec<Option<f64>> {
        self.totals.iter().map(|(at, ..)| group.total(*at)).collect()
    }

    /// The numbers as people read them. Not while the view is read, because there nobody notices that the language
    /// changes.
    fn sums(&self, numbers: Vec<Option<f64>>) -> Vec<Sum> {
        let frame = self.list.frame;
        let sums = self.totals.iter().zip(numbers).filter_map(|((_, field, aggregate), number)| {
            let text = parts::total(frame, field, *aggregate, number?);
            Some(Sum { name: frame.title(field), text, is_plain: Some(&field.id) == self.end.as_ref() })
        });
        let mut sums: Vec<_> = sums.collect();
        if !self.is_wide {
            let best = sums.iter().position(|sum| sum.is_plain).unwrap_or(0);
            sums = sums.into_iter().skip(best).take(1).collect();
        }
        sums
    }
}
