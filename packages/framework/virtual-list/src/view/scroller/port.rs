//! The part of a scroller that shows its content: its box without its borders and its scrollbars.
//!
//! Hosts report the whole box of a node. What is inside depends on the cascade (a border can come with a media query or
//! a state) and on the scrollbars of the platform, so a node that fills the inside tells its size.

use nativeview_abi::TimestampUs;
use nativeview_reactive::{StoredValue, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{PointerEvents, Position};
use nativeview_view::{AnyView, IntoAnyView, Node};

use crate::layout::Axis;
use crate::view::pos_finite;

/// The width and height of something that is `main` long and `cross` wide along `axis`.
pub(crate) fn size_along<T>(axis: Axis, main: T, cross: T) -> [T; 2] {
    match axis {
        Axis::Vertical => [cross, main],
        Axis::Horizontal => [main, cross],
    }
}

/// A view that is not displayed reports every node as empty.
fn is_displayed([width, height]: [f32; 2]) -> bool {
    width > 0.0 || height > 0.0
}

/// The sizes the host reported last.
#[derive(Clone, Copy, Default)]
struct Reported {
    /// The whole scroller.
    outer: Option<[f32; 2]>,
    /// Its scrollport, and with which batch that came.
    port: Option<([f32; 2], TimestampUs)>,
}

impl Reported {
    /// What the borders and scrollbars of the last layout take.
    fn frame(self) -> [f32; 2] {
        match (self.outer, self.port) {
            (Some([width, height]), Some(([w, h], _))) => [width - w, height - h],
            _ => [0.0; 2],
        }
    }
}

/// Tells `report` the width and height of the scrollport and the time in milliseconds.
#[derive(Clone, Copy)]
pub(crate) struct Scrollport<R> {
    reported: StoredValue<Reported>,
    report: R,
}

impl<R: Fn(f32, f32, u64) + Copy + 'static> Scrollport<R> {
    /// Until the scroller is laid out, its scrollport has the size that the app `said`.
    pub(crate) fn new(said: impl Fn() -> [Option<f32>; 2] + Copy + 'static, report: R) -> Self {
        let port = Self { reported: StoredValue::new(Reported::default()), report };
        let assume = move || {
            let [width, height] = said().map(|size| pos_finite(size).unwrap_or(0.0));
            if (width > 0.0 || height > 0.0) && port.reported.get().outer.is_none() {
                report(width, height, 0);
            }
        };
        // For the rows of the first commit already.
        untrack(assume);
        create_effect(assume);
        port
    }

    /// Measures `scroller`. Hosts report it before the rows in it, and its scrollport sometimes after them. Rows that
    /// wrap in another width are measured again, so the scroller's size counts at once, less what its frame took before.
    pub(crate) fn of(self, scroller: Node) -> Node {
        scroller.on_resize(move |cx| {
            let (outer, at) = ([cx.event().width(), cx.event().height()], cx.event().timestamp());
            if !is_displayed(outer) {
                return;
            }
            let Some(size) = self.reported.with_mut(|reported| {
                let frame = reported.frame();
                reported.outer = Some(outer);
                let is_known = reported.port.is_some_and(|(_, then)| then == at);
                (!is_known).then(|| [outer[0] - frame[0], outer[1] - frame[1]])
            }) else {
                return;
            };
            (self.report)(size[0].max(0.0), size[1].max(0.0), at.0 / 1_000);
        })
    }

    /// The node that fills the inside of the scroller, next to its content.
    pub(crate) fn node(self) -> AnyView {
        Node::new()
            .style(|| {
                TypedStyle::new()
                    .position(Position::Absolute)
                    .inset_top_px(0.0)
                    .inset_right_px(0.0)
                    .inset_bottom_px(0.0)
                    .inset_left_px(0.0)
                    .pointer_events(PointerEvents::None)
            })
            .on_resize(move |cx| {
                let (size, at) = ([cx.event().width(), cx.event().height()], cx.event().timestamp());
                if !is_displayed(size) {
                    return;
                }
                self.reported.with_mut(|reported| reported.port = Some((size, at)));
                (self.report)(size[0], size[1], at.0 / 1_000);
            })
            .into_any_view()
    }
}
