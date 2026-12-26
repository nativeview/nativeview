//! [`ScrollEdge::Hold`]: a sticky layer that keeps the placed rows in the viewport while the
//! browser scrolls ahead of the app.
//!
//! The layer covers exactly the placed rows. Its insets are negative by the part of it that is
//! larger than the viewport, so it scrolls like everything else until the viewport reaches its
//! edge, and sticks there. The browser does that on the thread that scrolls; the app only moves the
//! layer when it places rows.

use nativeview_reactive::LocalSignal;
use nativeview_style::{PlatformKind, TypedStyle};
use nativeview_tables::tables::Position;
use nativeview_view::{AnyView, IntoAnyView, Node};

use crate::layout::{Axis, InlineDirection};
use crate::view::rendering::ScrollEdge;

impl ScrollEdge {
    /// Whether placed rows need a layer to stay in view. Other platforms scroll and place rows in
    /// the same frame, so there is no edge to hold.
    pub(crate) fn holds(self) -> bool {
        self == Self::Hold && PlatformKind::runtime().is_web()
    }
}

/// The part of the canvas a hold layer covers, along one axis and from its left or top edge: the
/// placed rows and the viewport the app placed them for. Padding and gaps at the edge of that
/// viewport belong to it, or the layer would push them out of view.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PlacedSpan {
    pub start: f32,
    pub end: f32,
    /// Where the viewport starts.
    pub view: f32,
    /// Length of the canvas.
    pub total: f32,
}

impl PlacedSpan {
    /// The span of the viewport alone. `mirrored` when `scroll` counts from the right edge.
    #[inline]
    pub(crate) fn of_viewport(scroll: f64, viewport: f32, total: f64, mirrored: bool) -> Self {
        let view = if mirrored { (total - f64::from(viewport) - scroll).max(0.0) } else { scroll };
        let end = (view + f64::from(viewport)).min(total);
        Self { start: view as f32, end: end as f32, view: view as f32, total: total as f32 }
    }

    #[inline]
    pub(crate) fn include(&mut self, start: f32, size: f32) {
        self.start = self.start.min(start).max(0.0);
        self.end = self.end.max(start + size).min(self.total);
    }
}

/// What holding needs to know about one scroll axis.
#[derive(Clone, Copy)]
pub(crate) struct HoldAxis {
    pub axis: Axis,
    pub direction: InlineDirection,
    pub placed: LocalSignal<PlacedSpan>,
    pub viewport: LocalSignal<f32>,
    pub frozen: Option<FrozenBand>,
}

/// Frozen rows or columns, which lie outside the scroller and move with the app's frames.
#[derive(Clone, Copy)]
pub(crate) struct FrozenBand {
    /// Extent of the band that covers the start of the viewport on this axis.
    pub covers: LocalSignal<f32>,
    /// Extent of the band that shows the other half of the lines this axis scrolls: the frozen
    /// columns when rows scroll.
    pub beside: LocalSignal<f32>,
}

impl HoldAxis {
    /// The layer's insets from the start and the end of the viewport, or `None` when the canvas
    /// does not scroll.
    fn insets(self) -> Option<(f32, f32)> {
        let span = self.placed.get();
        let (size, viewport) = (span.end - span.start, self.viewport.get());
        if viewport <= 0.0 || span.total <= viewport {
            return None;
        }
        // Beside a frozen band the rows move with the band. Scrolling ahead of it would put one
        // row's frozen cells next to another row's data.
        if self.frozen.is_some_and(|band| band.beside.get() > 0.0) {
            let start = span.start - span.view;
            return Some((start, viewport - start - size));
        }
        let covered = self.frozen.map_or(0.0, |band| band.covers.get()).min(viewport);
        if self.axis == Axis::Horizontal && self.direction == InlineDirection::Rtl {
            let last = covered.max((span.view + viewport) - span.end);
            return Some((viewport - last - size, viewport - size));
        }
        // Rows start below a frozen band only once padding before it has scrolled away.
        let first = covered.max(span.start - span.view);
        Some((viewport - size, viewport - first - size))
    }

    /// Wraps `content` in the layer, behind a spacer that puts it where the placed rows are. A
    /// margin would not do: it belongs to the box that has to stay inside the canvas.
    fn wrap(self, content: AnyView) -> AnyView {
        let vertical = self.axis == Axis::Vertical;
        let line = move |px: f32| {
            let style = TypedStyle::new().flex_shrink(0.0);
            // Positioned, so a size that changes per scroll is written inline and adds no rule.
            let style = style.position(Position::Sticky);
            if vertical { style.width_pct(100.0).height_px(px) } else { style.height_pct(100.0).width_px(px) }
        };
        let mirrored = !vertical && self.direction == InlineDirection::Rtl;
        let spacer = Node::new().style(move || {
            let span = self.placed.get();
            line(if mirrored { span.total - span.end } else { span.start }.max(0.0))
        });
        let layer = Node::new()
            .style(move || {
                let span = self.placed.get();
                let style = line(span.end - span.start);
                let insets = self.insets();
                // The content is as large as the canvas and must not extend it while it sticks.
                let style = if insets.is_some() { style.overflow_clip() } else { style };
                match (insets, vertical) {
                    (None, _) => style,
                    (Some((start, end)), true) => style.inset_top_px(start).inset_bottom_px(end),
                    (Some((start, end)), false) => style.inset_left_px(start).inset_right_px(end),
                }
            })
            .child(content);
        let flow = TypedStyle::new().width_pct(100.0).height_pct(100.0);
        Node::new()
            .style(if vertical { flow.flex_col() } else { flow.flex_row() })
            .child((spacer, layer))
            .into_any_view()
    }
}

/// Puts `rows`, placed in canvas coordinates, into one layer per axis.
///
/// The box around them is as large as the canvas and composited on its own. Rows then keep their
/// place in it when the layer moves, so the browser paints only new rows. Without that it paints
/// the whole layer again for every move, and shows an empty one until it is done.
pub(crate) fn hold(rows: AnyView, axes: &[HoldAxis]) -> AnyView {
    let placed = |axis: Axis| axes.iter().find(|a| a.axis == axis).map(|a| a.placed);
    let (x, y) = (placed(Axis::Horizontal), placed(Axis::Vertical));
    let canvas = Node::new()
        .style(move || {
            let (x, y) = (x.map(|s| s.get()), y.map(|s| s.get()));
            let style = TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(0.0)
                .inset_left_px(0.0)
                .translate(-x.map_or(0.0, |s| s.start), -y.map_or(0.0, |s| s.start))
                .backface_hidden();
            let style = match x {
                Some(span) => style.width_px(span.total),
                None => style.width_pct(100.0),
            };
            match y {
                Some(span) => style.height_px(span.total),
                None => style.height_pct(100.0),
            }
        })
        .child(rows)
        .into_any_view();
    axes.iter().fold(canvas, |content, axis| axis.wrap(content))
}
