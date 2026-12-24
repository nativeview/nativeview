//! Passages that belong together across scrolling surfaces: two texts side by side, a source and
//! its translation, a comment and the line it is about.
//!
//! [`use_passage_links`] measures where every bound passage stands. From that
//! [`PassageLinks::align`] brings the counterpart of a picked passage to the same height, and
//! [`PassageGutter`] draws a line between the two that follows while either side scrolls.
//!
//! Which passages belong together is decided by their key alone: bind the same key on each surface.
//! What is selected, and how a selected passage looks, stays with the application.

mod geometry;
#[cfg(feature = "svg")]
mod gutter;

pub use geometry::{align, attachment, in_sight, Alignment, Attachment, PassageBox, SurfaceBox};
#[cfg(feature = "svg")]
pub use gutter::{ConnectorStyle, PassageGutter};

use std::collections::HashMap;
use std::rc::Rc;

use nativeview_reactive::{create_effect, on_cleanup, untrack, LocalSignal, ReadSignal, StoredValue};
use nativeview_tables::tables::{Scroll, ScrollAxes};
use nativeview_view::{table_effect, Node, ScrollProps};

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

/// A passage as laid out: its top edge in the window as if nothing were scrolled, and its height.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LaidOut {
    top: f32,
    height: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Surface {
    top: f32,
    height: f32,
    scroll: f32,
    content: f32,
    /// Every binding of a key by its number. A passage may run over several nodes.
    passages: HashMap<Rc<str>, Vec<(u32, LaidOut)>>,
}

impl Surface {
    fn seen(&self) -> SurfaceBox {
        SurfaceBox { top: self.top, height: self.height, scroll: self.scroll }
    }

    fn passage(&self, key: &str) -> Option<PassageBox> {
        let parts = self.passages.get(key)?;
        let top = parts.iter().map(|(_, part)| part.top).reduce(f32::min)?;
        let bottom = parts.iter().map(|(_, part)| part.top + part.height).reduce(f32::max)?;
        Some(PassageBox { top: top - self.top, height: bottom - top })
    }

    /// Puts the place of one binding, or takes it out.
    fn put(&mut self, key: &Rc<str>, binding: u32, place: Option<LaidOut>) {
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

/// Handle of [`use_passage_links`]. `Copy`: hand it to every row.
#[derive(Clone, Copy)]
pub struct PassageLinks {
    surfaces: [LocalSignal<Surface>; 2],
    /// `(offset, sequence number)`; a new number scrolls once, also to the same offset.
    requests: [LocalSignal<(f32, u32)>; 2],
    /// A passage to bring up as soon as both of its places are known; `true` keeps still what is in sight.
    pending: LocalSignal<Option<(LinkSide, Rc<str>, bool)>>,
    bindings: StoredValue<u32>,
}

/// Connects two scrolling surfaces. Call once in the component that holds both.
#[must_use]
pub fn use_passage_links() -> PassageLinks {
    PassageLinks {
        surfaces: [LocalSignal::new(Surface::default()), LocalSignal::new(Surface::default())],
        requests: [LocalSignal::new((0.0, 0)), LocalSignal::new((0.0, 0))],
        pending: LocalSignal::new(None),
        bindings: StoredValue::new(0),
    }
}

impl PassageLinks {
    /// Makes `node` the vertically scrolling surface on `side`.
    ///
    /// Give it exactly one child that grows with its content, bound with [`Self::content`].
    #[must_use]
    pub fn surface(self, side: LinkSide, node: Node) -> Node {
        let surface = self.surfaces[side.index()];
        let request = self.requests[side.index()];
        node.with(ScrollProps::new().axes(ScrollAxes::Vertical))
            .with(table_effect(
                move || request.get(),
                |tx, node, &(offset, sequence)| {
                    if sequence != 0 {
                        tx.edit::<Scroll>(node)
                            .requested_scroll_y(Some(offset))
                            .requested_scroll_seq(sequence);
                    }
                },
            ))
            .on_layout(move |cx| {
                let event = cx.event();
                let (top, height) = (event.y(), event.height());
                surface.with_mut(|s| {
                    s.top = top;
                    s.height = height;
                });
                self.settle();
            })
            .on_scroll(move |cx| {
                let event = cx.event();
                let (scroll, content) = (event.y(), event.height());
                surface.with_mut(|s| {
                    s.scroll = scroll;
                    s.content = content;
                });
            })
    }

    /// Binds the one child of the surface on `side` that holds its content.
    #[must_use]
    pub fn content(self, side: LinkSide, node: Node) -> Node {
        let surface = self.surfaces[side.index()];
        node.on_layout(move |cx| {
            let height = cx.event().height();
            surface.with_mut(|s| s.content = height);
            self.settle();
        })
    }

    /// Binds `node` as the passage `key` on `side`, until the calling scope ends.
    ///
    /// Several nodes may bind the same key: the passage then reaches from the top of the first to
    /// the bottom of the last.
    #[must_use]
    pub fn passage(self, side: LinkSide, key: impl Into<Rc<str>>, node: Node) -> Node {
        let place = self.bind(side, key.into());
        node.on_layout(move |cx| {
            let event = cx.event();
            place(Some(LaidOut { top: event.y(), height: event.height() }));
        })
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
        let place = self.bind(side, key.into());
        let top = LocalSignal::new(None::<f32>);
        create_effect(move || {
            let inside = top.get().zip(part.get());
            place(inside.map(|(top, part)| LaidOut { top: top + part.top, height: part.height }));
        });
        node.on_layout(move |cx| {
            let y = cx.event().y();
            top.set_if_changed(Some(y));
        })
    }

    /// A new binding of `key`: what to call with its place, and with `None` while it has none.
    fn bind(self, side: LinkSide, key: Rc<str>) -> impl Fn(Option<LaidOut>) + 'static {
        let surface = self.surfaces[side.index()];
        let binding = self.bindings.with_mut(|last| {
            *last += 1;
            *last
        });
        let gone = Rc::clone(&key);
        on_cleanup(move || {
            if surface.is_alive() {
                surface.with_mut(|s| s.put(&gone, binding, None));
            }
        });
        move |place| {
            surface.with_mut(|s| s.put(&key, binding, place));
            self.settle();
        }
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
    /// and scrolling; `None` until the passage is laid out.
    #[must_use]
    pub fn attachment(self, side: LinkSide, key: &str) -> Option<Attachment> {
        self.surfaces[side.index()].with(|s| Some(attachment(s.seen(), s.passage(key)?)))
    }

    fn settle(self) {
        let Some((from, key, only_reveal)) = untrack(|| self.pending.get()) else {
            return;
        };
        let place = |side: LinkSide| {
            untrack(|| {
                self.surfaces[side.index()].with(|s| {
                    (s.height > 0.0).then_some(())?;
                    Some((s.seen(), s.passage(&key)?))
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
        surface.with_mut(|s| s.scroll = offset);
        let request = self.requests[side.index()];
        let sequence = untrack(|| request.get()).1;
        request.set((offset, sequence.wrapping_add(1).max(1)));
    }
}
