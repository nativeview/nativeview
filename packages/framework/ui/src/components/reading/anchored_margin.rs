//! Notes beside a text ([`AnchoredMargin`]), each level with the passage it belongs to.
//!
//! The margin is a column in what the text scrolls, so it moves with the text on every host, and without any program in a page
//! from the server. Two things place the notes:
//!
//! - Layout alone, with [`PassageLinks::beside`]: level with the passage, and below the note before. This is how the margin
//!   begins, and how it stays while nothing is active.
//! - [`resolve_margin_positions`], from what was measured, once a note is active and the ones before it have to move up, or
//!   once the margin comes to rest at the top. Without an active note both give the same places.

use nativeview_abi::num::finite_non_neg_f32;
use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

use nativeview_abi::Dimension;
use nativeview_interop::traits::{ReducedMotion, use_trait};
use nativeview_reactive::{LocalSignal, Memo, ReadSignal, StoredValue, create_effect, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, Display, Overflow, Position};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_view::{
    AnyView, AriaProps, For, KeyedRemount, ModifierList, Node, OptProp, OptTextProp, Prop, Show, View,
    component, scroll_to, table_effect,
};

use crate::components::interactive::use_instance_id;
use crate::components::passage_links::{LinkSide, PassageLinks};

/// Default width of the margin in logical pixels (dp).
pub const DEFAULT_MARGIN_WIDTH_PX: f32 = 260.0;
/// Room above the first note while the margin rests at the top of the surface.
const REST_PADDING: f32 = 16.0;
/// Default minimum vertical spacing between adjacent margin entries in logical pixels (dp).
pub const DEFAULT_MARGIN_GAP_PX: f32 = 8.0;

/// Pure layout input for one entry inside [`resolve_margin_positions`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarginAnchorItem {
    /// Target block's top offset in content coordinates (dp). Use `f32::NAN` (or any non-finite
    /// value) for unanchored entries that should flow sequentially below preceding entries.
    pub anchor_y: f32,
    /// Measured (or estimated) height of this margin entry in dp.
    pub height: f32,
    /// Whether this entry belongs to the currently active/selected block.
    pub active: bool,
}

/// Resolved vertical placement computed by [`resolve_margin_positions`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedMarginItem {
    /// Resolved top offset in dp inside the margin content container (`>= 0.0`).
    pub top: f32,
    /// Sanitized height in dp (`>= 0.0`).
    pub height: f32,
}

/// Resolves non-overlapping vertical positions for `items` into `out` and returns the total
/// required margin content height in dp.
///
/// - Every entry stands at its anchor, or directly below the previous entry where that one reaches
///   further down. Entries without an anchor (`!anchor_y.is_finite()`) always stand below the
///   previous entry, or at the top when they are the first.
/// - The first anchored entry marked `active` stands exactly at its anchor whenever the entries
///   before it fit above. Those move up for it, each only as far as it has to. When they do not
///   fit, they stand close together from the top and the active entry follows them.
/// - Nothing overlaps, and nothing stands above `0.0`.
pub fn resolve_margin_positions(
    items: &[MarginAnchorItem],
    min_gap_px: f32,
    out: &mut Vec<ResolvedMarginItem>,
) -> f32 {
    out.clear();
    out.reserve(items.len());
    let gap = finite_non_neg_f32(min_gap_px);
    let active = items.iter().position(|it| it.active && it.anchor_y.is_finite());

    // `free` is where the next entry may begin, `packed` where it would if all stood close together.
    let (mut free, mut packed) = (0.0f32, 0.0f32);
    for (i, it) in items.iter().enumerate() {
        let height = finite_non_neg_f32(it.height);
        let anchor = finite_non_neg_f32(it.anchor_y);
        let top = if active == Some(i) { anchor.max(packed) } else { anchor.max(free) };
        out.push(ResolvedMarginItem { top, height });
        free = top + height + gap;
        packed += height + gap;
    }
    if let Some(active) = active {
        // No entry ends up above 0: the active one has room for all of them above it.
        let mut limit = out[active].top;
        for item in out[..active].iter_mut().rev() {
            limit = (limit - gap - item.height).max(0.0);
            if item.top <= limit {
                break;
            }
            item.top = limit;
        }
    }
    out.last().map_or(0.0, |last| last.top + last.height)
}

/// When the notes are an ordinary list instead, one below the other in the place where the margin stands.
///
/// The row that holds the text and the margin has to change to a column by the same rule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MarginListRule {
    /// By the window.
    Media(MediaQuery),
    /// By the nearest box with a container type around the margin.
    Container(ContainerQuery),
}

impl Default for MarginListRule {
    fn default() -> Self {
        Self::Media(MediaQuery::compact())
    }
}

impl MarginListRule {
    fn apply(self, style: TypedStyle, patch: RowPatch) -> TypedStyle {
        match self {
            Self::Media(query) => style.at(query, patch),
            Self::Container(query) => style.at_container(query, patch),
        }
    }
}

/// One entry rendered inside [`AnchoredMargin`].
#[derive(Clone)]
pub struct AnchoredMarginEntry {
    /// Stable unique entry identifier.
    pub id: Cow<'static, str>,
    /// Key of the passage that the entry belongs to. With an empty key, or one that nothing binds, the entry stands below the
    /// one before it.
    pub anchor_key: Cow<'static, str>,
    /// Entry content builder receiving `is_active: bool` (so inactive items can stay compact).
    pub render: Rc<dyn Fn(bool) -> AnyView>,
}

impl AnchoredMarginEntry {
    /// Creates a new [`AnchoredMarginEntry`] anchored to `anchor_key` (pass `""` for unanchored
    /// sequential margin entries).
    pub fn new(
        id: impl Into<Cow<'static, str>>,
        anchor_key: impl Into<Cow<'static, str>>,
        render: impl Fn(bool) -> AnyView + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            anchor_key: anchor_key.into(),
            render: Rc::new(render),
        }
    }
}

/// The margin that rests at the top of the surface.
#[derive(Clone, Copy, PartialEq)]
struct Rest {
    /// How far the text is scrolled when it comes to rest.
    from: f32,
    /// What of it has left the surface at the top then.
    above: f32,
    /// How high the part is in which the notes scroll: down to the end of the surface, or of the text if that comes first.
    height: f32,
    /// How high the text beside it is.
    text: f32,
}

impl Rest {
    /// The notes scroll in it, so it may cut them.
    fn viewport(self, style: TypedStyle) -> TypedStyle {
        style.height_px(self.height)
    }
}

/// Notes beside the passages of one side of `links`. See the [module](self).
///
/// Put it in the same row as the text, inside of what [`PassageLinks::content`] binds. Which passage is active stays with the
/// application, as do the looks of a note. Call [`PassageLinks::show`] when somebody picks a note whose words are out of view.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn AnchoredMargin(
    links: PassageLinks,
    entries: Prop<Vec<AnchoredMarginEntry>>,
    /// The side of `links` whose passages the entries belong to.
    #[prop(default = LinkSide::Start)] side: LinkSide,
    /// Key of the active passage. Its first note stands exactly level with it, if there is room for the ones before.
    #[prop(default)] active: OptTextProp,
    #[prop(default = DEFAULT_MARGIN_GAP_PX)] min_gap_px: Prop<f32>,
    #[prop(default = DEFAULT_MARGIN_WIDTH_PX)] width_px: Prop<f32>,
    /// The margin moves with the text until its first note reaches the top, and rests there. People scroll it by hand then.
    /// It never makes the text longer: notes that go on below its end, or below the surface, scroll in the margin.
    #[prop(default = false)] rest_at_top: Prop<bool>,
    #[prop(default)] list_when: MarginListRule,
    #[prop(default = true)] hide_when_empty: Prop<bool>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let entries = entries.into_copy();
    let active = active.into_copy();
    let gap = min_gap_px.into_copy();
    let width = width_px.into_copy();
    let rest_at_top = rest_at_top.into_copy();
    let hide_when_empty = hide_when_empty.into_copy();
    let label = accessibility_label.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();
    let base_id = use_instance_id("nv-anchored-margin", untrack(|| test_id.get()).as_deref());

    let heights = LocalSignal::new(HashMap::<Cow<'static, str>, f32>::new());
    let column_top = LocalSignal::new(None::<f32>);
    let active = Memo::new(move || active.get().filter(|key| !key.is_empty()));

    // Where the passage of every note is, and how high the note: all that layout says. `None` until everything is measured.
    let measured = Memo::new(move || {
        let (column_top, gap) = (column_top.get()?, finite_non_neg_f32(gap.get()));
        entries.with(|list| {
            heights.with(|heights| {
                let measure = |entry: &AnchoredMarginEntry| {
                    let top = links.laid_out_top(side, &entry.anchor_key).map(|top| top - column_top);
                    // A note carries the gap below it as padding.
                    Some((top, (heights.get(&entry.id)? - gap).max(0.0)))
                };
                list.iter().map(measure).collect::<Option<Vec<_>>>()
            })
        })
    });
    let resolved = Memo::new(move || {
        let items = measured.with(|measured| {
            entries.with(|list| {
                active.with(|active| {
                    let item = |(&(top, height), entry): (&(Option<f32>, f32), &AnchoredMarginEntry)| MarginAnchorItem {
                        anchor_y: top.unwrap_or(f32::NAN),
                        height,
                        active: top.is_some() && active.as_deref() == Some(entry.anchor_key.as_ref()),
                    };
                    Some(measured.as_ref()?.iter().zip(list).map(item).collect::<Vec<_>>())
                })
            })
        })?;
        let mut places = Vec::new();
        let end = resolve_margin_positions(&items, gap.get(), &mut places);
        Some((places, end))
    });
    let is_resolved = Memo::new(move || (active.get().is_some() || rest_at_top.get()) && resolved.with(Option::is_some));
    // How the margin rests. Nothing of it depends on the height of the notes, and a resting margin adds nothing to the text, so
    // the content is as high as the text alone.
    let rest = Memo::new(move || {
        let first = resolved.with(|r| r.as_ref().and_then(|(places, _)| places.first().map(|place| place.top)))?;
        let surface = links.frame(side);
        let begin = column_top.get()? - surface.top;
        let above = (first - REST_PADDING).max(0.0);
        (rest_at_top.get() && surface.height > 0.0).then(|| Rest {
            from: begin + above,
            above,
            height: (above + surface.height).min(surface.content.max(surface.height) - begin).max(0.0),
            text: surface.content - begin,
        })
    });

    let is_resting = move || rest.get().filter(|_| is_resolved.get());

    // Picking another note is shown as a movement. The first placement and a new layout are not: the notes stay with the text.
    let moves = LocalSignal::new(false);
    let before = StoredValue::new(untrack(|| (None, active.get(), measured.get())));
    create_effect(move || {
        let (now, places) = (active.get(), measured.get());
        let (is_picked, is_laid_out) = before.with_mut(|(left, picked, before)| {
            let is_picked = *picked != now;
            if is_picked {
                *left = core::mem::replace(picked, now);
            }
            // The note that is picked and the one that was before may have another size then: that belongs to the movement.
            let may_resize = |entry: &AnchoredMarginEntry| [&*left, &*picked].into_iter().flatten().any(|key| *key == entry.anchor_key);
            let is_same = match (&*before, &places) {
                (Some(before), Some(places)) if before.len() == places.len() => entries.with(|list| {
                    let mut all = before.iter().zip(places).zip(list);
                    all.all(|((before, now), entry)| before.0 == now.0 && (before.1 == now.1 || may_resize(entry)))
                }),
                (None, None) => true,
                _ => false,
            };
            *before = places;
            (is_picked, !is_same)
        });
        if is_picked || is_laid_out {
            moves.set_if_changed(!is_laid_out);
        }
    });

    // While the margin rests, the active note is brought level with its passage by scrolling the margin.
    let brought = LocalSignal::new((0.0f32, 0u32));
    create_effect(move || {
        if active.get().is_none() {
            return;
        }
        let Some(rest) = untrack(|| rest.get()) else { return };
        let offset = (untrack(|| links.scrolled(side)) - rest.from).max(0.0);
        let sequence = untrack(|| brought.get()).1;
        brought.set((offset, sequence.wrapping_add(1).max(1)));
    });

    let visible = Prop::Derived(Box::new(move || !hide_when_empty.get() || entries.with(|list| !list.is_empty())));
    let margin = Show::new(visible, move || {
        let item_base = base_id.clone();
        let items = For::new_uncompared(
            Prop::Derived(Box::new(move || entries.with(|list| list.iter().cloned().enumerate().collect::<Vec<_>>()))),
            |row: &(usize, AnchoredMarginEntry)| row.1.id.clone(),
            move |row: ReadSignal<(usize, AnchoredMarginEntry)>| {
                let id = untrack(|| row.with(|(_, entry)| entry.id.clone()));
                let key = Memo::new(move || row.with(|(_, entry)| entry.anchor_key.clone()));
                let is_active = Memo::new(move || {
                    key.with(|key| !key.is_empty() && active.with(|active| active.as_deref() == Some(key.as_ref())))
                });
                let body = KeyedRemount::new(
                    move || is_active.get(),
                    move |&is_active| untrack(|| row.with(|(_, entry)| Rc::clone(&entry.render)))(is_active),
                );
                let entry_id = id.clone();
                let note = Node::new()
                    .test_id(format!("{item_base}-item-{id}"))
                    .data_slot("anchored-margin-item")
                    .style(move || {
                        let mut style = TypedStyle::col()
                            .position_absolute()
                            .width_px(width.get())
                            .padding_bottom(finite_non_neg_f32(gap.get()));
                        if is_resolved.get() {
                            let index = row.with(|(index, _)| *index);
                            let top = resolved.with(|r| r.as_ref().and_then(|(places, _)| places.get(index).map(|place| place.top)));
                            style = style.inset_top_px(top.unwrap_or(0.0)).inset_left_px(0.0);
                        }
                        if moves.get() && !use_trait::<ReducedMotion>() {
                            style = style.transition_layout();
                        }
                        let in_list = RowPatch::new().position(Position::Static).width(Dimension::Percent(100.0));
                        list_when.apply(style, in_list)
                    })
                    .on_layout(move |cx| {
                        let height = finite_non_neg_f32(cx.event().height());
                        let known = untrack(|| heights.with(|heights| heights.get(&entry_id).copied()));
                        if known.is_none_or(|known| (known - height).abs() > 0.5) {
                            heights.with_mut(|heights| heights.insert(entry_id.clone(), height));
                        }
                    })
                    .child(body);
                links.beside(side, move || (!is_resolved.get()).then(|| key.get()), note)
            },
        );

        // Positioned only once the places count from here: before, the notes need a box around the text and themselves.
        let notes = Node::new().data_slot("anchored-margin-notes").child(items).style(move || {
            let end = resolved.with(|r| r.as_ref().map_or(0.0, |(_, end)| *end));
            let mut style = TypedStyle::col().width_pct(100.0).flex_shrink(0.0);
            if is_resolved.get() {
                // As high as the text while it rests, so that the last note can come level with the last words.
                style = style.position_relative().min_height_px(rest.get().map_or(end, |rest| end.max(rest.text)));
            } else {
                style = style.min_height_px(end);
            }
            list_when.apply(style, RowPatch::new().min_height_px(0.0))
        });
        // Hangs out of the surface at the top by what has scrolled away, and ends where the surface ends.
        let resting = Node::new()
            .data_slot("anchored-margin-rest")
            .with(table_effect(move || brought.get(), |tx, node, &(offset, sequence)| {
                if sequence != 0 {
                    scroll_to(tx, node, None, Some(offset));
                }
            }))
            .style(move || {
                let style = TypedStyle::col().width_pct(100.0);
                let Some(rest) = is_resting() else {
                    return style.overflow(Overflow::Visible);
                };
                let style = rest.viewport(style).position_sticky().inset_top_px(-rest.above).flex_shrink(0.0).overflow_y(Overflow::Auto);
                let in_list = RowPatch::new().position(Position::Static).height(Dimension::Auto).overflow_y(Overflow::Visible);
                list_when.apply(style, in_list)
            })
            .child(notes);
        // As high as the text beside it, without a height of its own.
        let track = Node::new()
            .data_slot("anchored-margin-track")
            .style(move || {
                let style = TypedStyle::col().width_pct(100.0);
                if is_resting().is_none() {
                    return style;
                }
                list_when.apply(style.position_absolute().inset_top_px(0.0).inset_bottom_px(0.0).inset_left_px(0.0), RowPatch::new().position(Position::Static))
            })
            .child(resting);

        let label = OptTextProp::Derived(Box::new(move || Some(label.get().unwrap_or(Cow::Borrowed("Margin notes")))));
        Node::new()
            .test_id(base_id.clone())
            .data_slot("anchored-margin")
            .aria(AriaProps::new().role(AriaRole::Complementary).label(label))
            .class(class)
            .on_layout(move |cx| {
                column_top.set_if_changed(Some(cx.event().y()));
            })
            .style(move || {
                let mut style = TypedStyle::col().width_px(width.get()).flex_shrink(0.0);
                if is_resting().is_some() {
                    style = style.position_relative();
                }
                let in_list = RowPatch::new().width(Dimension::Percent(100.0));
                list_when.apply(style, in_list).merge_opt(nv_style.get().as_ref())
            })
            .child(track)
    });

    if with.is_empty() {
        AnyView::new(margin)
    } else {
        AnyView::new(Node::new().style(TypedStyle::new().display(Display::Contents)).with(with).child(margin))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_downward_collisions_with_min_gap() {
        let items = [
            MarginAnchorItem { anchor_y: 100.0, height: 80.0, active: false },
            MarginAnchorItem { anchor_y: 130.0, height: 60.0, active: false },
            MarginAnchorItem { anchor_y: 400.0, height: 50.0, active: false },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 100.0);
        assert_eq!(out[1].top, 188.0);
        assert_eq!(out[2].top, 400.0);
        assert_eq!(total, 450.0);
    }

    #[test]
    fn active_entry_pins_at_anchor_and_packs_earlier_upward_without_overlap() {
        let items = [
            MarginAnchorItem { anchor_y: 100.0, height: 120.0, active: false },
            MarginAnchorItem { anchor_y: 150.0, height: 80.0, active: true },
            MarginAnchorItem { anchor_y: 180.0, height: 40.0, active: false },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 22.0);
        assert_eq!(out[1].top, 150.0);
        assert_eq!(out[2].top, 238.0);
        assert_eq!(total, 278.0);
    }

    #[test]
    fn upward_packing_clamps_to_zero_and_cascades_downward() {
        let items = [
            MarginAnchorItem { anchor_y: 10.0, height: 120.0, active: false },
            MarginAnchorItem { anchor_y: 80.0, height: 60.0, active: true },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 0.0);
        assert_eq!(out[1].top, 128.0);
        assert_eq!(total, 188.0);
    }

    #[test]
    fn unanchored_entries_stack_sequentially_without_gaps_or_overlap() {
        let items = [
            MarginAnchorItem { anchor_y: f32::NAN, height: 40.0, active: false },
            MarginAnchorItem { anchor_y: f32::NAN, height: 60.0, active: false },
            MarginAnchorItem { anchor_y: f32::NAN, height: 50.0, active: false },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 0.0);
        assert_eq!(out[1].top, 48.0);
        assert_eq!(out[2].top, 116.0);
        assert_eq!(total, 166.0);
    }

    #[test]
    fn mixed_anchored_and_unanchored_entries_keep_all_items_non_overlapping() {
        let items = [
            MarginAnchorItem { anchor_y: 100.0, height: 40.0, active: false },
            MarginAnchorItem { anchor_y: f32::NAN, height: 30.0, active: false },
            MarginAnchorItem { anchor_y: 300.0, height: 50.0, active: false },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 100.0);
        assert_eq!(out[1].top, 148.0);
        assert_eq!(out[2].top, 300.0);
        assert_eq!(total, 350.0);
    }

    fn margin(rows: &[(f32, f32)], active: Option<usize>) -> Vec<MarginAnchorItem> {
        let row = |(i, &(anchor_y, height))| MarginAnchorItem { anchor_y, height, active: active == Some(i) };
        rows.iter().enumerate().map(row).collect()
    }

    fn tops(rows: &[(f32, f32)], active: Option<usize>) -> Vec<f32> {
        let mut out = Vec::new();
        resolve_margin_positions(&margin(rows, active), 8.0, &mut out);
        out.iter().map(|item| item.top).collect()
    }

    #[test]
    fn the_active_entry_keeps_its_place_and_the_ones_before_it_move_no_further_than_needed() {
        let rows = [(74.0, 76.0), (143.0, 103.0), (148.0, 45.0), (256.0, 8.0)];
        assert_eq!(tops(&rows, None), [74.0, 158.0, 269.0, 322.0]);
        assert_eq!(tops(&rows, Some(3)), [8.0, 92.0, 203.0, 256.0]);
    }

    #[test]
    fn an_entry_without_an_anchor_stays_below_the_one_before_it_when_a_later_one_is_active() {
        let rows = [(100.0, 40.0), (f32::NAN, 30.0), (1_000.0, 50.0)];
        assert_eq!(tops(&rows, Some(2)), tops(&rows, None));
    }

    #[test]
    fn random_margins_never_overlap_and_the_active_entry_keeps_its_place_when_it_can() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut below = |end: u32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u32 % end
        };
        for round in 0..50_000 {
            let count = 1 + below(12) as usize;
            let room = 1 + below(1_500);
            // Whole pixels, so that sums are exact. Anchors are not always in order.
            let mut rows: Vec<(f32, f32)> = (0..count).map(|_| (below(room) as f32, below(140) as f32)).collect();
            if below(4) != 0 {
                rows.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            for row in &mut rows {
                match below(12) {
                    0 => row.0 = f32::NAN,
                    1 => row.0 = -row.0,
                    _ => {}
                }
            }
            let gap = below(20) as f32;
            let active = below(count as u32) as usize;
            let solve = |active| {
                let mut out = Vec::new();
                let total = resolve_margin_positions(&margin(&rows, active), gap, &mut out);
                assert_eq!(total, out[count - 1].top + out[count - 1].height);
                out
            };
            let (rest, got) = (solve(None), solve(Some(active)));
            let case = format!("round {round}, gap {gap}, active {active}: {rows:?} -> {got:?}");
            for out in [&rest, &got] {
                assert!(out[0].top >= 0.0, "{case}");
                assert!(out.windows(2).all(|w| w[1].top >= w[0].top + w[0].height + gap), "{case}");
            }
            if !rows[active].0.is_finite() {
                assert_eq!(rest, got, "{case}");
                continue;
            }
            let needed: f32 = rows[..active].iter().map(|row| row.1 + gap).sum();
            let anchor = rows[active].0.max(0.0);
            assert_eq!(got[active].top, anchor.max(needed), "{case}");
            // Before it: only up, and only an entry that the next one pushes.
            for (pair, rest) in got[..=active].windows(2).zip(&rest) {
                let pushed = pair[1].top - gap - pair[0].height;
                assert_eq!(pair[0].top, rest.top.min(pushed), "{case}");
            }
        }
    }
}
