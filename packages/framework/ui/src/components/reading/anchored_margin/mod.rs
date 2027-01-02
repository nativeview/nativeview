//! Notes beside a text ([`AnchoredMargin`]), each level with the passage it belongs to.
//!
//! The margin is a column in what the text scrolls, so it moves with the text on every host, and without any program in a page
//! from the server. Two things place the notes:
//!
//! - Layout alone, with [`PassageLinks::beside`]: level with the passage, and below the note before. This is how the margin
//!   begins, and how it stays while nothing is active.
//! - [`resolve_margin_positions`], from what was measured, once a note is active and the ones before it have to move up, or
//!   once the margin comes to rest at the top. Without an active note both give the same places.
//!
//! The margin can also stand in a pane of its own (`detached`). [`follow`] says how the notes move there.

pub mod follow;
pub mod places;

pub use places::{MarginAnchorItem, ResolvedMarginItem, resolve_margin_positions};

use nativeview_abi::num::finite_non_neg_f32;
use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

use nativeview_abi::{Dimension, InteractionEvent};
use nativeview_interop::traits::{ReducedMotion, use_trait};
use nativeview_reactive::{CopyProp, LocalSignal, Memo, ReadSignal, StoredValue, create_effect, on_cleanup, untrack};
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
use crate::components::passage_links::{LinkSide, PassageLinks, beside_any};
use follow::{Follow, Rest, Seen, Track};

/// Default width of the margin in logical pixels (dp).
pub const DEFAULT_MARGIN_WIDTH_PX: f32 = 260.0;
/// Room above the first note while the margin rests at the top of the surface.
const REST_PADDING: f32 = 16.0;
/// Default minimum vertical spacing between adjacent margin entries in logical pixels (dp).
pub const DEFAULT_MARGIN_GAP_PX: f32 = 8.0;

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
    /// Makes the content, given whether the entry is active, so that the others can stay compact. The content is made again when
    /// that changes, or when the entry with this id comes with another builder. To keep what is in the content, such as an open
    /// field, pass a clone of the same entry and let the content read a signal.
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

/// What the content of an entry is made from.
#[derive(Clone)]
struct Body {
    is_active: bool,
    render: Rc<dyn Fn(bool) -> AnyView>,
}

impl PartialEq for Body {
    fn eq(&self, other: &Self) -> bool {
        self.is_active == other.is_active && Rc::ptr_eq(&self.render, &other.render)
    }
}

/// Notes beside the passages of one side of `links`. See the [module](self).
///
/// Put it in the same row as the text, inside of what [`PassageLinks::content`] binds, or anywhere else with `detached`. Which
/// passage is active stays with the application, as do the looks of a note. Call [`PassageLinks::show`] when somebody picks a
/// note whose words are out of view.
///
/// To let it change between the two places, put it in a [`nativeview_view::Portal`] with a target in each of them, and switch
/// `detached` together with the targets. The notes stay the same ones, and are seen where they were.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn AnchoredMargin(
    /// The text that the margin belongs to. It can change, for one margin beside several texts.
    links: Prop<PassageLinks>,
    entries: Prop<Vec<AnchoredMarginEntry>>,
    /// The side of `links` whose passages the entries belong to.
    #[prop(default = LinkSide::Start)] side: Prop<LinkSide>,
    /// Key of the active passage. Its first note stands exactly level with it, if there is room for the ones before.
    #[prop(default)] active: OptTextProp,
    #[prop(default = DEFAULT_MARGIN_GAP_PX)] min_gap_px: Prop<f32>,
    #[prop(default = DEFAULT_MARGIN_WIDTH_PX)] width_px: Prop<f32>,
    /// The margin moves with the text until its first note reaches the top, and rests there. People scroll it by hand then.
    /// It never makes the text longer: notes that go on below its end, or below the surface, scroll in the margin.
    #[prop(default = false)] rest_at_top: Prop<bool>,
    /// The margin stands in a pane of its own, outside of what the text scrolls, and is as large as this pane. The notes
    /// follow the text. They can go on further than the text, and people can scroll them by hand: then they stay, and follow
    /// again as soon as the text is scrolled. In a page from the server they are a list until the page has started.
    #[prop(default = false)] detached: Prop<bool>,
    #[prop(default)] list_when: MarginListRule,
    #[prop(default = true)] hide_when_empty: Prop<bool>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let links = links.into_copy();
    let side = side.into_copy();
    let detached = detached.into_copy();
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
    let pane_height = LocalSignal::new(0.0f32);
    let is_list = LocalSignal::new(false);
    let active = Memo::new(move || active.get().filter(|key| !key.is_empty()));

    // Where the passage of every note is, and how high the note: all that layout says. `None` until everything is measured.
    // In a pane that begins lower than the text, they all stand lower by this much, and the pane scrolls it away.
    let lead = Memo::new(move || {
        let surface = links.get().frame(side.get());
        column_top.get().filter(|_| detached.get()).map_or(0.0, |top| (top - surface.top).max(0.0))
    });
    let measured = Memo::new(move || {
        let (links, side) = (links.get(), side.get());
        let (column_top, gap) = (column_top.get()? - lead.get(), finite_non_neg_f32(gap.get()));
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
    let is_resolved = Memo::new(move || (active.get().is_some() || rest_at_top.get() || detached.get()) && resolved.with(Option::is_some));
    // How the margin rests. Nothing of it depends on the height of the notes, and a resting margin adds nothing to the text, so
    // the content is as high as the text alone.
    let first = Memo::new(move || resolved.with(|r| r.as_ref().and_then(|(places, _)| places.first().map(|place| place.top))));
    let rest = Memo::new(move || {
        let first = first.get().filter(|_| !detached.get())?;
        let surface = links.get().frame(side.get());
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

    // How the notes move in a pane of their own. An active one stays level with its words, so nothing rests then.
    let track = Memo::new(move || {
        let first = first.get().filter(|_| detached.get())?;
        let surface = links.get().frame(side.get());
        let is_resting = rest_at_top.get() && active.get().is_none();
        Some(Track {
            lead: lead.get(),
            length: (surface.content - surface.height).max(0.0),
            limit: if is_resting { (first - REST_PADDING).max(0.0) } else { f32::INFINITY },
        })
    });
    let follow = LocalSignal::new(Follow::Text);
    // Where the margin is scrolled to itself, and the requests for it.
    let own_scroll = StoredValue::new(0.0f32);
    let request = LocalSignal::new((0.0f32, 0u32));
    let scroll_to_own = move |offset: f32| {
        let sequence = untrack(|| request.get()).1;
        own_scroll.set(offset);
        request.set((offset, sequence.wrapping_add(1).max(1)));
    };
    let hold = move |own: f32| {
        follow.set(Follow::Hand);
        scroll_to_own(own);
    };
    let let_go = move || {
        follow.set(Follow::Text);
        scroll_to_own(0.0);
    };
    let seen = move || {
        untrack(|| Seen {
            text: links.get().scrolled(side.get()),
            own: own_scroll.get(),
            track: track.get(),
            follow: follow.get(),
            rest: rest.get(),
        })
    };
    let glide = use_glide();

    let last = StoredValue::new(None::<(Seen, Option<Cow<'static, str>>, (PassageLinks, LinkSide))>);
    create_effect(move || {
        // Whatever can change who moves the notes. What layout changes is only noted.
        let text = (links.get(), side.get());
        let _ = text.0.scrolled(text.1);
        let picked = active.get();
        let _ = (track.get(), rest.get());
        let now = seen();
        let Some((before, was_picked, was_text)) = last.with_mut(|last| last.replace((now, picked.clone(), text))) else { return };
        // What people have scrolled meanwhile is only known there.
        let before = Seen { own: now.own, follow: now.follow, ..before };
        let is_other_text = text != was_text;
        let is_picked = picked != was_picked && picked.is_some();
        match (before.track, now.track) {
            (None, Some(track)) if !is_other_text => match before.in_pane(track) {
                (Follow::Hand, own) => hold(own),
                (Follow::Text, _) => let_go(),
            },
            (Some(_), None) => {
                let own = before.in_text(now.rest);
                let_go();
                scroll_to_own(own);
            }
            (None, None) => {
                // While the margin rests, the active note is brought level with its passage by scrolling the margin.
                if let Some(rest) = now.rest.filter(|_| is_picked) {
                    scroll_to_own((now.text - rest.from).max(0.0));
                }
            }
            (_, Some(track)) => {
                let is_scrolled = now.text != before.text;
                let is_changed = is_other_text || picked != was_picked;
                if !(is_changed || is_scrolled && now.follow == Follow::Hand) {
                    return;
                }
                let way = track.shift(now.text) - (before.shift() + track.lead);
                let is_seen = is_changed || before.is_moved_by_hand();
                if now.follow == Follow::Hand {
                    let_go();
                }
                glide.from(if is_seen && !is_other_text && !is_list.get() { way } else { 0.0 });
            }
        }
        last.with_mut(|last| *last = Some((seen(), picked, text)));
    });
    let is_followed = move || detached.get() && !is_list.get() && follow.get() == Follow::Text;
    let come = move || {
        if let Some(track) = untrack(|| track.get().filter(|_| is_followed())) {
            hold(track.shift(seen().text));
        }
    };
    let leave = move || {
        if untrack(|| follow.get()) == Follow::Hand && !seen().is_moved_by_hand() {
            let_go();
        }
    };
    // How far the notes are to move up, and over which part of the text.
    let moved = Memo::new(move || track.get().filter(|_| is_followed()));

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
                    move || Body { is_active: is_active.get(), render: row.with(|(_, entry)| Rc::clone(&entry.render)) },
                    |body: &Body| (body.render)(body.is_active),
                );
                let (entry_id, old_id) = (id.clone(), id.clone());
                on_cleanup(move || {
                    heights.with_mut(|heights| heights.remove(&old_id));
                });
                let note = Node::new()
                    .test_id(format!("{item_base}-item-{id}"))
                    .data_slot("anchored-margin-item")
                    .style(move || {
                        let style = TypedStyle::col().padding_bottom(finite_non_neg_f32(gap.get()));
                        let mut style = match detached.get() {
                            // A list, until it is known where the notes belong.
                            true if !is_resolved.get() => return style.width_pct(100.0),
                            true => style.position_absolute().width_pct(100.0),
                            false => style.position_absolute().width_px(width.get()),
                        };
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
                beside_any(move || (links.get(), side.get()), move || (!is_resolved.get() && !detached.get()).then(|| key.get()), note)
            },
        );

        // Positioned only once the places count from here: before, the notes need a box around the text and themselves.
        let following = follow_node(links, side, moved).child(items).style(move || {
            let style = TypedStyle::col().width_pct(100.0);
            if detached.get() && is_resolved.get() { style.position_relative() } else { style }
        });
        let notes = glide.on(Node::new().data_slot("anchored-margin-notes"), detached).child(following).style(move || {
            let end = resolved.with(|r| r.as_ref().map_or(0.0, |(_, end)| *end));
            let mut style = TypedStyle::col().width_pct(100.0).flex_shrink(0.0);
            if is_resolved.get() {
                // As high as the text while it rests, so that the last note can come level with the last words.
                let text = rest.get().map_or(0.0, |rest| rest.text);
                // By hand, a pane can go as far as the text can bring it.
                let pane = track.get().map_or(0.0, |track| track.shift(track.length) + pane_height.get());
                style = style.position_relative().min_height_px(end.max(text).max(pane));
            } else {
                style = style.min_height_px(end);
            }
            list_when.apply(style, RowPatch::new().min_height_px(0.0))
        });
        // Hangs out of the surface at the top by what has scrolled away, and ends where the surface ends.
        let resting = Node::new()
            .data_slot("anchored-margin-rest")
            .test_id(format!("{base_id}-scroll"))
            .with(table_effect(move || request.get(), |tx, node, &(offset, sequence)| {
                if sequence != 0 {
                    scroll_to(tx, node, None, Some(offset));
                }
            }))
            .style(move || {
                let style = TypedStyle::col().width_pct(100.0);
                if detached.get() {
                    return style.height_pct(100.0).overflow_y(Overflow::Auto);
                }
                let Some(rest) = is_resting() else {
                    return style.overflow(Overflow::Visible);
                };
                let style = rest.viewport(style).position_sticky().inset_top_px(-rest.above).flex_shrink(0.0).overflow_y(Overflow::Auto);
                let in_list = RowPatch::new().position(Position::Static).height(Dimension::Auto).overflow_y(Overflow::Visible);
                list_when.apply(style, in_list)
            })
            .on_scroll(move |cx| {
                let own = cx.event().y();
                own_scroll.set(own);
                // Somebody scrolls it with the pointer already there, or by going through the notes with the keyboard.
                if own > 0.5
                    && let Some(track) = untrack(|| track.get().filter(|_| is_followed()))
                {
                    hold(own + track.shift(seen().text));
                }
            })
            .on_pointer(InteractionEvent::PointerEnter, move |_| come())
            .on_pointer(InteractionEvent::PointerDown, move |_| come())
            .on_pointer(InteractionEvent::PointerLeave, move |_| leave())
            .child(list_probe(list_when, is_list))
            .child(notes);
        // As high as the text beside it, without a height of its own.
        let track = Node::new()
            .data_slot("anchored-margin-track")
            .style(move || {
                let style = TypedStyle::col().width_pct(100.0);
                if detached.get() {
                    return style.height_pct(100.0);
                }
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
                pane_height.set_if_changed(cx.event().height());
            })
            .style(move || {
                if detached.get() {
                    return TypedStyle::col().width_pct(100.0).height_pct(100.0).min_height_px(0.0).merge_opt(nv_style.get().as_ref());
                }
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

/// Is displayed while the notes are placed, and not while they are a list. Only the host knows which rule applies.
fn list_probe(list_when: MarginListRule, is_list: LocalSignal<bool>) -> Node {
    Node::new()
        .aria(AriaProps::new().hidden(true))
        .style(move || list_when.apply(TypedStyle::new().width_pct(100.0).height_px(0.0), RowPatch::new().display(Display::None)))
        .on_layout(move |cx| {
            is_list.set_if_changed(cx.event().width() <= 0.0);
        })
}

/// What moves up with the text, as `track` says.
#[cfg(feature = "motion")]
fn follow_node(links: CopyProp<PassageLinks>, side: CopyProp<LinkSide>, track: Memo<Option<Track>>) -> Node {
    use nativeview_motion::{NodeMotionExt, ScrollAnimationSpec, ScrollAnimations, ScrollDrivenProperty};
    Node::new().scroll_animation(move || {
        let spec = track.get().map(|track| {
            let source = links.get().scroll_timeline(side.get(), 0.0..track.range());
            let (from, to) = (-track.shift(0.0), -track.shift(track.range()));
            // Not for show: without it, the notes would stand beside other words.
            ScrollAnimationSpec::from_to(ScrollDrivenProperty::TranslateY, source, from, to).reduced_motion_instant(false)
        });
        ScrollAnimations::new(spec.into_iter().collect::<Vec<_>>())
    })
}

/// Without `motion`, each scroll event moves it: one frame later in a browser.
#[cfg(not(feature = "motion"))]
fn follow_node(links: CopyProp<PassageLinks>, side: CopyProp<LinkSide>, track: Memo<Option<Track>>) -> Node {
    use nativeview_tables::tables::Transform;
    Node::new().with(table_effect(
        move || track.get().map_or(0.0, |track| -track.shift(links.get().scrolled(side.get()))),
        |tx, node, &shift| {
            tx.edit::<Transform>(node).translate_y(shift);
        },
    ))
}

/// Brings the notes back to their words in a movement, after somebody has scrolled them away or picked another one.
#[derive(Clone, Copy)]
struct Glide {
    #[cfg(feature = "motion")]
    value: nativeview_motion::MotionValue<f32>,
}

fn use_glide() -> Glide {
    Glide {
        #[cfg(feature = "motion")]
        value: nativeview_motion::value::use_motion_value(0.0),
    }
}

impl Glide {
    /// The notes are where they belong, and are seen as if they came from `way` below.
    fn from(self, way: f32) {
        #[cfg(feature = "motion")]
        {
            let is_short = way.abs() < 1.0 || use_trait::<ReducedMotion>();
            self.value.set(if is_short { 0.0 } else { way });
            if !is_short {
                self.value.animate(nativeview_motion::value::with_timing(0.0, 200, nativeview_motion::EasingCurve::EaseOut));
            }
        }
        #[cfg(not(feature = "motion"))]
        let _ = way;
    }

    /// Only in a pane: a transform makes a node the one that its notes are placed in, and beside a text that is another one.
    fn on(self, node: Node, is_pane: CopyProp<bool>) -> Node {
        #[cfg(feature = "motion")]
        {
            use nativeview_motion::value::MotionChannel;
            node.with(table_effect(
                move || is_pane.get(),
                move |_, node, &is_pane| {
                    let values = self.value.values();
                    if is_pane {
                        values.bind(node, MotionChannel::TranslateY, self.value);
                    } else {
                        values.unbind_value(node, MotionChannel::TranslateY, self.value);
                    }
                },
            ))
        }
        #[cfg(not(feature = "motion"))]
        {
            let _ = is_pane;
            node
        }
    }
}
