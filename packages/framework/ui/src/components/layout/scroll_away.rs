//! [`ScrollAway`]: bars that lie over something that scrolls, and step back while a person reads on.

use nativeview_abi::Dimension;
use nativeview_reactive::{on_cleanup, untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::Position;
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_view::{Node, View};

/// How far one scrolls until the direction counts, so that a trembling finger moves nothing.
const TURN: f32 = 24.0;
/// A longer way in one step is a jump, such as to a search result, and no reading on.
const JUMP: f32 = 240.0;

/// Follows the offset of what scrolls.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Way {
    last: f32,
    /// Where the direction last changed.
    turn: f32,
    down: bool,
}

impl Way {
    fn to(self, offset: f32, floor: f32) -> Self {
        if !offset.is_finite() {
            return Self::default();
        }
        let top = if floor.is_finite() { floor.max(TURN) } else { TURN };
        let jumped = (offset - self.last).abs() > JUMP;
        let next = Self { last: offset, ..self };
        let onward = (offset > self.last) == self.down && (offset > self.turn) == self.down;
        if offset <= top {
            Self { turn: offset, down: false, ..next }
        } else if jumped || onward {
            // The way back is measured from here.
            Self { turn: offset, ..next }
        } else if (offset - self.turn).abs() >= TURN {
            Self { turn: offset, down: offset > self.turn, ..next }
        } else {
            next
        }
    }
}

/// One bar that is there right now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Bar {
    height: f32,
    stays: bool,
}

/// Bars above something that scrolls. They slide out at the upper edge while a person reads on, and
/// come back as soon as the person turns, jumps, reaches the top, or moves the focus into them.
///
/// The bars lie **over** the content and never take room from it, so the text does not move under
/// the finger when they go or come. What scrolls keeps its top free with [`room`](Self::room). Put
/// the bars and the content into a node with `position_relative()` and `overflow_clip()`: the bars
/// move out over its upper edge.
///
/// A handle is `Copy`; the bars and the content share it. Several bars stack by their `order`.
///
/// ```rust
/// use nativeview_style::TypedStyle;
/// use nativeview_ui::ScrollAway;
/// use nativeview_view::{Node, ScrollProps, Text};
///
/// fn page() -> Node {
///     let bars = ScrollAway::new();
///     Node::new()
///         .style(TypedStyle::new().flex_col().position_relative().overflow_clip())
///         .child(bars.bar(0, Text("Title")))
///         .child(
///             Node::new()
///                 .with(ScrollProps::new())
///                 .on_scroll(move |cx| bars.scrolled_to(cx.event().y()))
///                 .child(Node::new().style(move || bars.room(TypedStyle::new(), 16.0)).child(Text("…"))),
///         )
/// }
/// ```
#[derive(Clone, Copy)]
pub struct ScrollAway {
    way: LocalSignal<Way>,
    away: LocalSignal<bool>,
    bars: LocalSignal<Vec<Bar>>,
    /// Where the bars lie over the content.
    over: MediaQuery,
}

impl Default for ScrollAway {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollAway {
    /// Creates a new [`ScrollAway`] controller whose bars hide on downward scroll.
    #[must_use]
    pub fn new() -> Self {
        Self { way: LocalSignal::new(Way::default()), away: LocalSignal::new(false), bars: LocalSignal::new(Vec::new()), over: MediaQuery::min_width(0) }
    }

    /// The bars lie over the content only where `query` holds, for example in low windows. Elsewhere they
    /// stand above it and stay.
    #[must_use]
    pub fn only(self, query: MediaQuery) -> Self {
        Self { over: query, ..self }
    }

    /// A bar that slides out. The bar with the lowest `order` is at the top.
    pub fn bar(self, order: usize, content: impl View + 'static) -> Node {
        self.lay(order, false, content)
    }

    /// A bar that moves up to the edge with the others and stays there, such as the tabs of a page.
    pub fn staying_bar(self, order: usize, content: impl View + 'static) -> Node {
        self.lay(order, true, content)
    }

    fn lay(self, order: usize, stays: bool, content: impl View + 'static) -> Node {
        let bars = self.bars;
        let set = move |bar: Bar| {
            if untrack(|| bars.with(|bars| bars.get(order).copied().unwrap_or_default())) != bar {
                bars.with_mut(|bars| {
                    if bars.len() <= order {
                        bars.resize(order + 1, Bar::default());
                    }
                    bars[order] = bar;
                });
                let way = untrack(|| self.way.get());
                let floor = untrack(|| self.sliding());
                let top = if floor.is_finite() { floor.max(TURN) } else { TURN };
                if !way.last.is_finite() {
                    self.way.set(Way::default());
                    self.away.set_if_changed(false);
                } else if way.last <= top && (way.down || way.turn != way.last) {
                    self.way.set(Way { turn: way.last, down: false, ..way });
                    self.away.set_if_changed(false);
                }
            }
        };
        on_cleanup(move || set(Bar::default()));
        Node::new()
            .data_slot("scroll-away-bar")
            .style(move || {
                let above = self.sum(|at, _| at < order);
                let top = if self.is_away() { above - self.sliding() } else { above };
                TypedStyle::new()
                    .flex_col()
                    .width_pct(100.0)
                    .flex_shrink(0.0)
                    .z_index(1)
                    .at(self.over, RowPatch::new().position(Position::Absolute).inset_top(Dimension::Points(top)))
                    .on_state(InteractionState::FOCUS_WITHIN, RowPatch::new().inset_top(Dimension::Points(above)))
            })
            .on_resize(move |cx| {
                let h = cx.event().height();
                let height = if h.is_finite() { h.max(0.0) } else { 0.0 };
                set(Bar { height, stays });
            })
            .child(content)
    }

    fn sliding(self) -> f32 {
        self.sum(|_, bar| !bar.stays)
    }

    fn sum(self, counts: impl Fn(usize, &Bar) -> bool) -> f32 {
        self.bars.with(|bars| bars.iter().enumerate().filter(|(at, bar)| counts(*at, bar)).map(|(_, bar)| bar.height).sum())
    }

    /// Whether a person is reading on and the bars are gone. Tracks.
    #[must_use]
    pub fn is_away(self) -> bool {
        self.away.get()
    }

    /// The height of all bars together, whether they show or not. Tracks.
    #[must_use]
    pub fn covered(self) -> f32 {
        self.sum(|_, _| true)
    }

    /// Adds the top padding of what scrolls: `padding`, and below bars that lie over it their height.
    /// It is the same whether the bars show or not.
    #[must_use]
    pub fn room(self, style: TypedStyle, padding: f32) -> TypedStyle {
        style.padding_top(padding).at(self.over, RowPatch::new().padding_top(padding + self.covered()))
    }

    /// For the node that scrolls: what the keyboard brings into view stops below the bars.
    #[must_use]
    pub fn stop_below(self, style: TypedStyle) -> TypedStyle {
        style.at(self.over, RowPatch::new().scroll_padding_top(self.covered()))
    }

    /// Call it from `on_scroll` of what scrolls.
    pub fn scrolled_to(self, offset: f32) {
        let floor = untrack(|| self.sliding());
        let way = untrack(|| self.way.get()).to(offset, floor);
        self.way.set(way);
        self.away.set_if_changed(way.down);
    }

    /// Something else came to the front, with an offset of its own: the bars are back.
    pub fn show(self) {
        self.way.set(Way::default());
        self.away.set_if_changed(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(offsets: &[f32]) -> bool {
        offsets.iter().fold(Way::default(), |way, offset| way.to(*offset, 0.0)).down
    }

    #[test]
    fn reading_on_makes_room_and_turning_back_ends_it() {
        assert!(!after(&[]));
        assert!(after(&[30.0, 60.0, 90.0]));
        assert!(!after(&[30.0, 60.0, 200.0, 190.0, 170.0]));
        assert!(after(&[30.0, 60.0, 200.0, 190.0, 210.0]), "a tremble is no turn");
    }

    #[test]
    fn slow_scrolling_counts_as_well() {
        let slow: Vec<f32> = (0..80u8).map(|step| f32::from(step) * 2.0).collect();
        assert!(after(&slow));
        let back: Vec<f32> = slow.iter().copied().chain((0..20u8).map(|step| 158.0 - f32::from(step) * 2.0)).collect();
        assert!(!after(&back));
    }

    #[test]
    fn at_the_top_and_after_a_jump_nothing_is_hidden() {
        assert!(!after(&[60.0, 120.0, 10.0]));
        assert!(!after(&[3000.0]), "opened far down");
        assert!(after(&[3000.0, 3040.0]), "reading on from there");
        assert!(!after(&[60.0, 120.0, -30.0]), "pulled over the top edge");
    }

    #[test]
    fn non_finite_offsets_reset_cleanly_and_recover() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let w = Way::default().to(30.0, 0.0).to(60.0, 0.0).to(bad, 0.0);
            assert_eq!(w, Way::default());
            assert!(w.to(30.0, 0.0).to(60.0, 0.0).down);
        }
    }
}
