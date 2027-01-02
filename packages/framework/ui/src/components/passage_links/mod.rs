//! Passages that belong together across scrolling surfaces: two texts side by side, a source and
//! its translation, a comment and the line it is about.
//!
//! [`use_passage_links`] measures where every bound passage stands. From that
//! [`PassageLinks::align`] brings the counterpart of a picked passage to the same height, and
//! [`PassageGutter`] draws a line or a ribbon between the two that follows while either side scrolls.
//!
//! Which passages belong together is decided by their key alone: bind the same key on each surface.
//! What is selected, and how a selected passage looks, stays with the application.

mod geometry;
#[cfg(feature = "svg")]
mod gutter;

pub use geometry::{align, attachment, in_sight, Alignment, Attachment, PassageBox, SurfaceBox};
#[cfg(feature = "svg")]
pub use gutter::{ConnectorShape, ConnectorStyle, PassageGutter};

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

#[cfg(feature = "motion")]
use nativeview_abi::Key64;
use nativeview_engine::LayoutRect;
#[cfg(feature = "motion")]
use nativeview_motion::{NodeMotionExt, ScrollTimelineSource};
use nativeview_reactive::{create_effect, on_cleanup, untrack, LocalSignal, Memo, ReadSignal, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AnchorPlacement, ScrollAxes};
use nativeview_view::{scroll_to, table_effect, Node, ScrollProps};

/// One of the two surfaces a [`PassageLinks`] connects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkSide {
    /// The surface at the inline start.
    Start,
    /// The surface at the inline end.
    End,
}

impl LinkSide {
    /// The surface across.
    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::Start => Self::End,
            Self::End => Self::Start,
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Start => 0,
            Self::End => 1,
        }
    }
}

/// Where a surface stands, from [`PassageLinks::frame`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceFrame {
    /// Its top edge in the window.
    pub top: f32,
    /// How high it is.
    pub height: f32,
    /// How high the content is that it scrolls.
    pub content: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Surface {
    left: f32,
    width: f32,
    top: f32,
    height: f32,
    content: f32,
    /// Every binding of a key by its number. A passage may run over several nodes.
    /// Their places are those in the window as if nothing were scrolled.
    passages: HashMap<Rc<str>, Vec<(u32, LayoutRect)>>,
}

impl Surface {
    fn displayed(&self) -> Option<&Self> {
        (self.width > 0.0 && self.height > 0.0).then_some(self)
    }

    fn seen(&self, scroll: f32) -> SurfaceBox {
        SurfaceBox { top: self.top, height: self.height, scroll }
    }

    fn passage(&self, key: &str) -> Option<PassageBox> {
        let parts = self.passages.get(key)?;
        let top = parts.iter().map(|(_, part)| part.y).reduce(f32::min)?;
        let bottom = parts.iter().map(|(_, part)| part.y + part.height).reduce(f32::max)?;
        Some(PassageBox { top: top - self.top, height: bottom - top })
    }

    /// The left and the right edge of a passage.
    #[cfg(feature = "svg")]
    fn sides(&self, key: &str) -> Option<(f32, f32)> {
        let parts = self.passages.get(key)?;
        let left = parts.iter().map(|(_, part)| part.x).reduce(f32::min)?;
        Some((left, parts.iter().map(|(_, part)| part.x + part.width).reduce(f32::max)?))
    }

    /// Puts the place of one binding, or takes it out.
    fn put(&mut self, key: &Rc<str>, binding: u32, place: Option<LayoutRect>) {
        let parts = self.passages.entry(Rc::clone(key)).or_default();
        parts.retain(|(known, _)| *known != binding);
        parts.extend(place.map(|place| (binding, place)));
        if parts.is_empty() {
            self.passages.remove(key);
        }
    }

    /// An offset the surface can really take, once the size of its content is known.
    fn reachable(&self, offset: f32) -> f32 {
        let end = self.content - self.height;
        if end > 0.0 { offset.clamp(0.0, end) } else { offset.max(0.0) }
    }
}

/// The name by which a note finds the node of the passage `key`. A hash, because a key may hold any text and a name not.
fn anchor_name(key: &str) -> String {
    format!("passage-{:x}", nativeview_abi::xxh64(key.as_bytes(), 0))
}

/// Handle of [`use_passage_links`]. `Copy`: hand it to every row.
#[derive(Clone, Copy, PartialEq)]
pub struct PassageLinks {
    /// What layout says. Scrolling changes none of it, so whoever only places things does no work while it goes on.
    surfaces: [LocalSignal<Surface>; 2],
    scrolls: [LocalSignal<f32>; 2],
    /// The bindings of every key, in the order in which they were made. The first one is the anchor of the passage.
    bound: [LocalSignal<HashMap<Rc<str>, Vec<u32>>>; 2],
    /// `(offset, sequence number)`; a new number scrolls once, also to the same offset.
    requests: [LocalSignal<(f32, u32)>; 2],
    /// A passage to bring up as soon as both of its places are known; `true` keeps still what is in sight.
    pending: LocalSignal<Option<(LinkSide, Rc<str>, bool)>>,
    /// How far a part begins below the top of its node, for the first binding of a key.
    insides: [LocalSignal<HashMap<Rc<str>, f32>>; 2],
    bindings: StoredValue<u32>,
    /// By which scroll timelines find the two surfaces.
    #[cfg(feature = "motion")]
    names: [Key64; 2],
}

/// The name of a node as an anchor, `None` while another node of the same passage has it.
type AnchorName = Memo<Option<Cow<'static, str>>>;

mod node {
    use nativeview_engine::LayoutRect;

    use super::AnchorName;

    /// What [`super::PassageLinks::passage`] can bind: a box, or words as a `Text`, also in an `AttributedText`.
    pub trait PassageNode: Sized {
        /// Gives the node `name` as an anchor, and tells `place` where it is after every layout, `None` while it is not displayed.
        #[doc(hidden)]
        fn measured(self, name: AnchorName, place: impl Fn(Option<LayoutRect>) + 'static) -> Self;
    }

    macro_rules! impl_passage_node {
        ($($ty:ty: $is_shown:expr),*) => {$(
            impl PassageNode for $ty {
                fn measured(self, name: AnchorName, place: impl Fn(Option<LayoutRect>) + 'static) -> Self {
                    self.anchor_name(move || name.get()).on_layout(move |cx| {
                        let event = cx.event();
                        let rect = LayoutRect { x: event.x(), y: event.y(), width: event.width(), height: event.height() };
                        place(Some(rect).filter($is_shown));
                    })
                }
            }
        )*};
    }
    // A node that is not displayed has no size. Browsers do not tell the size of words in a line, only where they are.
    impl_passage_node!(
        nativeview_view::Node: |rect| rect.width > 0.0 || rect.height > 0.0,
        nativeview_view::TextView: |rect| *rect != LayoutRect::default()
    );
}
pub use node::PassageNode;

/// Connects two scrolling surfaces. Call once in the component that holds both.
#[must_use]
pub fn use_passage_links() -> PassageLinks {
    PassageLinks {
        surfaces: [LocalSignal::new(Surface::default()), LocalSignal::new(Surface::default())],
        scrolls: [LocalSignal::new(0.0), LocalSignal::new(0.0)],
        bound: [LocalSignal::new(HashMap::new()), LocalSignal::new(HashMap::new())],
        requests: [LocalSignal::new((0.0, 0)), LocalSignal::new((0.0, 0))],
        pending: LocalSignal::new(None),
        insides: [LocalSignal::new(HashMap::new()), LocalSignal::new(HashMap::new())],
        bindings: StoredValue::new(0),
        #[cfg(feature = "motion")]
        names: [Key64::unique(), Key64::unique()],
    }
}

impl PassageLinks {
    /// Makes `node` the vertically scrolling surface on `side`.
    ///
    /// Give it exactly one child that grows with its content, bound with [`Self::content`].
    #[must_use]
    pub fn surface(self, side: LinkSide, node: Node) -> Node {
        let surface = self.surfaces[side.index()];
        let (request, scrolled) = (self.requests[side.index()], self.scrolls[side.index()]);
        #[cfg(feature = "motion")]
        let node = node.scroll_name(self.names[side.index()]);
        node.with(ScrollProps::new().axes(ScrollAxes::Vertical))
            .with(table_effect(
                move || request.get(),
                |tx, node, &(offset, sequence)| {
                    if sequence != 0 {
                        scroll_to(tx, node, None, Some(offset));
                    }
                },
            ))
            .on_layout(move |cx| {
                let event = cx.event();
                let (left, top, width, height) = (event.x(), event.y(), event.width(), event.height());
                surface.with_mut(|s| {
                    s.left = left;
                    s.width = width;
                    s.top = top;
                    s.height = height;
                });
                self.settle();
            })
            .on_scroll(move |cx| {
                let event = cx.event();
                let (scroll, content) = (event.y(), event.height());
                scrolled.set_if_changed(scroll);
                if untrack(|| surface.with(|s| s.content != content)) {
                    surface.with_mut(|s| s.content = content);
                }
            })
    }

    /// Binds what the surface on `side` scrolls.
    ///
    /// It gets a box of its own, in which notes find the passages of this side by name.
    #[must_use]
    pub fn content(self, side: LinkSide, node: Node) -> Node {
        let surface = self.surfaces[side.index()];
        Node::new()
            .anchor_scope_all()
            .style(TypedStyle::col().position_relative().width_pct(100.0).flex_shrink(0.0))
            .on_layout(move |cx| {
                let height = cx.event().height();
                surface.with_mut(|s| s.content = height);
                self.settle();
            })
            .child(node)
    }

    /// Binds `node` as the passage `key` on `side`, until the calling scope ends.
    ///
    /// Several nodes may bind the same key: the passage then reaches from the top of the first to
    /// the bottom of the last. A node can also be some words inside of a text, a `Text` in an `AttributedText`.
    #[must_use]
    pub fn passage<N: PassageNode>(self, side: LinkSide, key: impl Into<Rc<str>>, node: N) -> N {
        let (place, name) = self.bind(side, key.into());
        node.measured(name, place)
    }

    /// Binds a part of `node`, for example some words of a text field, as the passage `key` on
    /// `side`, until the calling scope ends.
    ///
    /// `part` is measured from the top edge of `node` and has to follow the text: wrapping, zoom,
    /// edits. While it is `None` the part does not count.
    #[must_use]
    pub fn passage_part(
        self,
        side: LinkSide,
        key: impl Into<Rc<str>>,
        node: Node,
        part: ReadSignal<Option<PassageBox>>,
    ) -> Node {
        let key = key.into();
        let (place, name) = self.bind(side, Rc::clone(&key));
        let insides = self.insides[side.index()];
        create_effect(move || {
            let inside = part.get().map_or(0.0, |part| part.top);
            if name.with(Option::is_some) && untrack(|| insides.with(|i| i.get(&key).copied().unwrap_or(0.0) != inside)) {
                insides.with_mut(|i| i.insert(Rc::clone(&key), inside));
            }
        });
        let whole = LocalSignal::new(None::<LayoutRect>);
        create_effect(move || {
            let inside = whole.get().zip(part.get());
            place(inside.map(|(whole, part)| LayoutRect { y: whole.y + part.top, height: part.height, ..whole }));
        });
        node.measured(name, move |rect| {
            whole.set_if_changed(rect);
        })
    }

    /// A new binding of `key`: what to call with its place, and with `None` while it has none, and the name of its node.
    fn bind(self, side: LinkSide, key: Rc<str>) -> (impl Fn(Option<LayoutRect>) + 'static, AnchorName) {
        let (surface, bound) = (self.surfaces[side.index()], self.bound[side.index()]);
        let binding = self.bindings.with_mut(|last| {
            *last += 1;
            *last
        });
        bound.with_mut(|b| b.entry(Rc::clone(&key)).or_default().push(binding));
        let gone = Rc::clone(&key);
        on_cleanup(move || {
            if surface.is_alive() {
                surface.with_mut(|s| s.put(&gone, binding, None));
            }
            if bound.is_alive() {
                bound.with_mut(|b| {
                    let others = b.entry(Rc::clone(&gone)).or_default();
                    others.retain(|other| *other != binding);
                    if others.is_empty() {
                        b.remove(&gone);
                    }
                });
            }
        });
        let named = Rc::clone(&key);
        let name = Memo::new(move || {
            let is_first = bound.with(|b| b.get(&named).and_then(|all| all.first()) == Some(&binding));
            is_first.then(|| Cow::Owned(anchor_name(&named)))
        });
        let place = move |place| {
            surface.with_mut(|s| s.put(&key, binding, place));
            self.settle();
        };
        (place, name)
    }

    /// Brings the counterpart of `key` to the height of the passage picked on `from`.
    ///
    /// The side picked from stays still unless its own passage is out of view. Does nothing for a
    /// passage without counterpart; waits for one that is not laid out yet.
    pub fn align(self, from: LinkSide, key: &str) {
        self.pending.set(Some((from, Rc::from(key), false)));
        self.settle();
    }

    /// Like [`Self::align`], but leaves everything where it is when both passages are in sight
    /// already: for a page that opens at a passage nobody has picked by hand.
    pub fn reveal(self, from: LinkSide, key: &str) {
        self.pending.set(Some((from, Rc::from(key), true)));
        self.settle();
    }

    /// Where a connector meets the passage `key` on `side`, in window coordinates. Tracks layout
    /// and scrolling; `None` while the passage or its surface is not displayed, and until both are laid out.
    #[must_use]
    pub fn attachment(self, side: LinkSide, key: &str) -> Option<Attachment> {
        let scroll = self.scrolls[side.index()].get();
        self.surfaces[side.index()].with(|s| Some(attachment(s.displayed()?.seen(scroll), s.passage(key)?)))
    }

    /// Brings the passage `key` on `side` into view, and moves nothing when it is in sight already.
    pub fn show(self, side: LinkSide, key: &str) {
        let index = side.index();
        let place = untrack(|| {
            let scroll = self.scrolls[index].get();
            self.surfaces[index].with(|s| Some((s.seen(scroll), s.passage(key)?)))
        });
        if let Some((surface, passage)) = place.filter(|&(surface, passage)| !in_sight(surface, passage)) {
            self.scroll_to(side, align(surface, passage, surface, passage).other);
        }
    }

    /// The scroll position of the surface on `side`, for a [`ScrollAnimationSpec`](nativeview_motion::ScrollAnimationSpec) of a
    /// node anywhere on the page: a minimap, a second margin, a line that shows how far somebody has read. `range` is in
    /// logical pixels from the top.
    #[cfg(feature = "motion")]
    #[must_use]
    pub fn scroll_timeline(self, side: LinkSide, range: core::ops::Range<f32>) -> ScrollTimelineSource {
        ScrollTimelineSource::named(self.names[side.index()], range)
    }

    /// Places `node` level with the passage of the key on `side`, and below the sibling before it that is placed like this too.
    ///
    /// Layout does that alone, so it also holds in a page from the server. Both have to be inside of what [`Self::content`]
    /// binds. The node has to have `position_absolute` and a width; it stands where its parent begins horizontally, and that
    /// parent must not be positioned itself. While `key` gives `None` the node is not placed.
    #[must_use]
    pub fn beside(self, side: LinkSide, key: impl Fn() -> Option<Cow<'static, str>> + 'static, node: Node) -> Node {
        beside_any(move || (self, side), key, node)
    }

    /// The top of the passage `key` on `side` in the window as if nothing were scrolled. Tracks layout, not scrolling.
    #[must_use]
    pub fn laid_out_top(self, side: LinkSide, key: &str) -> Option<f32> {
        self.surfaces[side.index()].with(|s| Some(s.top + s.passage(key)?.top))
    }

    /// The size of the surface on `side`. Tracks layout, not scrolling.
    #[must_use]
    pub fn frame(self, side: LinkSide) -> SurfaceFrame {
        self.surfaces[side.index()].with(|s| SurfaceFrame { top: s.top, height: s.height, content: s.content })
    }

    /// How far the surface on `side` is scrolled.
    #[must_use]
    pub fn scrolled(self, side: LinkSide) -> f32 {
        self.scrolls[side.index()].get()
    }

    /// Whether the start surface stands on the left.
    #[must_use]
    pub fn runs_rightwards(self) -> bool {
        let [start, end] = self.surfaces.map(|surface| surface.with(|s| s.left));
        start <= end
    }

    /// The passage `key` on `side` as one end of a [`crate::components::ribbon::Ribbon`], in window coordinates. Tracks layout
    /// and scrolling; `None` while the passage or its surface is not displayed.
    #[must_use]
    #[cfg(feature = "svg")]
    pub fn ribbon_end(self, side: LinkSide, key: &str) -> Option<crate::components::ribbon::RibbonEnd> {
        use crate::components::ribbon::RibbonEnd;
        let scroll = self.scrolls[side.index()].get();
        self.surfaces[side.index()].with(|s| {
            let (place, (left, right)) = (s.displayed()?.passage(key)?, s.sides(key)?);
            Some(RibbonEnd {
                area: LayoutRect { x: s.left, y: s.top, width: s.width, height: s.height },
                block: LayoutRect { x: left, y: s.top + place.top - scroll, width: right - left, height: place.height },
            })
        })
    }

    fn settle(self) {
        let Some((from, key, only_reveal)) = untrack(|| self.pending.get()) else {
            return;
        };
        let place = |side: LinkSide| {
            untrack(|| {
                let scroll = self.scrolls[side.index()].get();
                self.surfaces[side.index()].with(|s| {
                    (s.height > 0.0).then_some(())?;
                    Some((s.seen(scroll), s.passage(&key)?))
                })
            })
        };
        let (Some((picked_surface, picked)), Some((other_surface, counterpart))) = (place(from), place(from.other()))
        else {
            return;
        };
        self.pending.set(None);
        if only_reveal && in_sight(picked_surface, picked) && in_sight(other_surface, counterpart) {
            return;
        }
        let target = align(picked_surface, picked, other_surface, counterpart);
        if let Some(offset) = target.picked {
            self.scroll_to(from, offset);
        }
        self.scroll_to(from.other(), target.other);
    }

    fn scroll_to(self, side: LinkSide, offset: f32) {
        let surface = self.surfaces[side.index()];
        let offset = untrack(|| surface.with(|s| s.reachable(offset)));
        // Hosts may not echo a programmatic scroll, so the target counts at once.
        self.scrolls[side.index()].set_if_changed(offset);
        let request = self.requests[side.index()];
        let sequence = untrack(|| request.get()).1;
        request.set((offset, sequence.wrapping_add(1).max(1)));
    }
}

/// [`PassageLinks::beside`] for links and a side that can change, such as one margin for several texts.
#[must_use]
pub fn beside_any(
    links: impl Fn() -> (PassageLinks, LinkSide) + 'static, key: impl Fn() -> Option<Cow<'static, str>> + 'static, node: Node,
) -> Node {
    let key = Memo::new(key);
    node.anchor_target(move || key.with(|key| key.as_deref().map(|key| Cow::Owned(anchor_name(key)))))
        .anchor_placement(AnchorPlacement::Stack)
        .anchor_offset(move || {
            let (links, side) = links();
            let insides = links.insides[side.index()];
            key.with(|key| insides.with(|insides| key.as_deref().and_then(|key| insides.get(key).copied()).unwrap_or(0.0)))
        })
}
