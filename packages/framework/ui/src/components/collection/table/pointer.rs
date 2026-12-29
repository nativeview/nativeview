//! What people do by dragging: select cells, fill them from the corner of the selection, and move columns.

use std::rc::Rc;

use nativeview_abi::{InteractionEvent, NV_POINTER_TYPE_TOUCH, TimestampUs, ValidatedEvent};
use nativeview_collection_view::prelude::{CellAt, Line};
use nativeview_primitives::dnd::{
    AutoScrollConfig, DndContainerId, DndPoint, DndRect, ScrollContainerState, compute_auto_scroll_velocity,
};
use nativeview_query::EntityId;
use nativeview_reactive::{Memo, untrack};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Interaction;
use nativeview_view::{EventCx, Modifier, Node, Show, TypedEventModifier, View, use_frame_loop, use_node_rect};
use nativeview_virtual_list::RecycledCell;

use super::{HEADER_ROWS, Sheet};
use crate::components::pan::{PanEvent, PanPhase};
use crate::theme::use_theme;

/// What the pointer went down on.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Grip {
    /// The cell of a record.
    Cell(EntityId, String),
    /// The corner of the selection.
    Knob,
    /// The header of a field.
    Column(String),
}

/// What people drag.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Drag {
    /// The end of the selection.
    Select,
    /// The corner of the selection, to this record.
    Fill(usize),
    /// The column of a field, to the gap in front of this column.
    Column(String, usize),
}

/// What the pointer did last. Only events read this.
#[derive(Default)]
pub(super) struct Hand {
    grip: Option<Grip>,
    /// The pointer and the time of the grip, because an event passes several nodes.
    event: Option<(u32, TimestampUs)>,
    /// Nobody has asked yet whether a drag starts from the grip.
    is_new: bool,
    pub(super) is_finger: bool,
    pub(super) has_shift: bool,
    /// It went somewhere since it went down, so what follows is no click.
    was_dragged: bool,
    /// Where it is, in pixels from the top left corner of the table.
    at: Option<(f32, f32)>,
}

impl Sheet {
    /// Notes what the pointer went down on. Says no if something inside took it, if people drag already, or if this is
    /// not the button that they click with.
    pub(super) fn grab(self, cx: &EventCx<'_, ValidatedEvent<'_>>, grip: Grip) -> bool {
        let ev = cx.event();
        let event = Some((ev.pointer_id(), ev.timestamp()));
        if ev.pointer_button() != 0 || self.is_dragged() || self.hand.with(|hand| hand.event == event) {
            return false;
        }
        let (is_finger, has_shift) = (ev.pointer_type() == NV_POINTER_TYPE_TOUCH, ev.shift());
        let grip = Some(grip);
        self.hand.set(Hand { grip, event, is_new: true, is_finger, has_shift, was_dragged: false, at: None });
        true
    }

    /// Ends a click. It returns what the pointer went down on, or none in `Some` if nothing did, as when a screen
    /// reader clicks. After a drag it returns none.
    pub(super) fn click(self) -> Option<Option<Grip>> {
        self.hand.with_mut(|hand| {
            let grip = hand.grip.take();
            (!std::mem::take(&mut hand.was_dragged)).then_some(grip)
        })
    }

    /// Whether a drag starts here. A finger scrolls, unless it is on the knob.
    pub(super) fn is_draggable(self) -> bool {
        self.hand.with_mut(|hand| {
            let is_new = std::mem::take(&mut hand.is_new);
            is_new && hand.grip.as_ref().is_some_and(|grip| *grip == Grip::Knob || !hand.is_finger)
        })
    }

    /// Whether people drag something.
    pub(super) fn is_dragged(self) -> bool {
        self.drag.with_untracked(Option::is_some)
    }

    /// Follows the pointer over the table while it is down.
    pub(super) fn drags(self) -> impl Fn(PanEvent) + 'static {
        let rect = use_node_rect(self.node);
        let edge = use_frame_loop(move |seconds| self.scroll_at_edge(seconds));
        move |pan| match pan.phase {
            PanPhase::Start => self.begin(),
            PanPhase::Move => {
                let size = untrack(|| (self.grid.viewport_width().get(), self.grid.viewport_height().get()));
                let corner = untrack(|| rect.get()).map_or((0.0, 0.0), |rect| (rect.x, rect.y));
                let x = pan.norm_x.map_or(pan.x - corner.0, |x| x * size.0);
                let y = pan.norm_y.map_or(pan.y - corner.1, |y| y * size.1);
                self.hand.with_mut(|hand| hand.at = Some((if self.is_rtl { size.0 - x } else { x }, y)));
                self.follow();
                edge.start();
            }
            PanPhase::End => self.drop_here(),
            PanPhase::Cancel => self.let_go(),
        }
    }

    fn begin(self) {
        let grip = self.hand.with_mut(|hand| {
            hand.was_dragged = true;
            hand.grip.take()
        });
        let drag = match grip {
            Some(Grip::Cell(..)) => Some(Drag::Select),
            Some(Grip::Knob) => untrack(|| self.selected.get()).map(|selected| Drag::Fill(selected.last.record)),
            Some(Grip::Column(field)) => untrack(|| self.column_of(&field)).map(|at| Drag::Column(field, at)),
            None => None,
        };
        self.hovered.set(None);
        self.drag.set(drag);
    }

    /// Takes the drag to where the pointer is, which is somewhere else when either of them moved.
    pub(super) fn follow(self) {
        let Some((x, y)) = self.hand.with(|hand| hand.at) else {
            return;
        };
        let table = self.frame.table;
        let next = match self.drag.peek() {
            None => return,
            Some(Drag::Select) => {
                let cell = self.record_near(y).map(|record| CellAt { record, field: self.column_near(x) });
                if let Some(cell) = cell.filter(|cell| untrack(|| table.selection(|now| now.end())) != Some(*cell)) {
                    table.extend(cell);
                }
                return;
            }
            Some(Drag::Fill(at)) => Drag::Fill(self.record_near(y).unwrap_or(at)),
            Some(Drag::Column(field, _)) => Drag::Column(field, self.gap_near(x)),
        };
        if self.drag.with_untracked(|drag| drag.as_ref() != Some(&next)) {
            self.drag.set(Some(next));
        }
    }

    fn drop_here(self) {
        let drag = self.drag.peek();
        self.let_go();
        let table = self.frame.table;
        match drag {
            Some(Drag::Fill(to)) => {
                let range =
                    untrack(|| self.selected.get()).map(|selected| (selected.first.record, selected.last.record));
                if range.is_some_and(|(first, last)| !(first..=last).contains(&to)) {
                    table.fill(to);
                }
            }
            // Somebody can have hidden the column meanwhile.
            Some(Drag::Column(field, gap)) => {
                if let Some(from) = untrack(|| self.column_of(&field)).filter(|from| moves(*from, gap)) {
                    table.show(&field, if gap > from { gap - 1 } else { gap });
                }
            }
            Some(Drag::Select) | None => {}
        }
    }

    /// Ends the drag. What was selected stays, and nothing else changes.
    pub(super) fn let_go(self) {
        self.hand.with_mut(|hand| hand.at = None);
        if self.is_dragged() {
            self.drag.set(None);
        }
    }

    /// Scrolls while people drag to an edge, and says whether that goes on.
    fn scroll_at_edge(self, seconds: f32) -> bool {
        let (grid, drag) = (self.grid, self.drag.peek());
        let (Some((x, y)), Some(drag)) = (self.hand.with(|hand| hand.at), drag) else {
            return false;
        };
        let (width, height) = untrack(|| (grid.viewport_width().get(), grid.viewport_height().get()));
        let (total_x, total_y) = untrack(|| (grid.total_width().get(), grid.total_height().get()));
        let before = untrack(|| (grid.scroll_x().get(), grid.scroll_y().get()));
        // What does not scroll is no edge.
        let (left, top) = (self.frozen_width(), grid.row_height(0));
        let area = DndRect::new(left, top, (width - left).max(0.0), (height - top).max(0.0));
        let state = ScrollContainerState {
            container_id: DndContainerId::NULL,
            node_id: NodeId::NULL,
            viewport_rect: area,
            scroll_x: before.0 as f32,
            scroll_y: before.1 as f32,
            content_width: total_x as f32 - left,
            content_height: total_y as f32 - top,
            allow_x: !matches!(drag, Drag::Fill(_)),
            allow_y: !matches!(drag, Drag::Column(..)),
            rtl: false,
            nesting_depth: 0,
        };
        let inside = DndPoint::new(x.clamp(left, width.max(left)), y.clamp(top, height.max(top)));
        let (mut speed_x, speed_y) = compute_auto_scroll_velocity(inside, &state, AutoScrollConfig::default());
        // A selection that begins in the first column runs down there, and does not pull the others back.
        let is_from_frozen =
            || untrack(|| self.selected.get()).is_some_and(|selected| selected.cursor.field < grid.frozen_cols());
        if speed_x < 0.0 && x < left && drag == Drag::Select && is_from_frozen() {
            speed_x = 0.0;
        }
        if speed_x == 0.0 && speed_y == 0.0 {
            return false;
        }
        let step = |from: f64, speed: f32| from + f64::from(speed * seconds);
        grid.set_scroll(step(before.0, speed_x), step(before.1, speed_y));
        self.follow();
        seconds == 0.0 || untrack(|| (grid.scroll_x().get(), grid.scroll_y().get())) != before
    }

    pub(super) fn frozen_width(self) -> f32 {
        (0..self.grid.frozen_cols()).map(|column| self.grid.col_width(column)).sum()
    }

    /// The column at this distance from the side where the first one is, or the last one before it.
    fn column_near(self, x: f32) -> usize {
        let x =
            if x < self.frozen_width() { f64::from(x) } else { f64::from(x) + untrack(|| self.grid.scroll_x().get()) };
        last_from(untrack(|| self.grid.col_count().get()), |column| self.grid.col_offset(column) <= x)
    }

    /// The gap between two columns that is closest.
    fn gap_near(self, x: f32) -> usize {
        let column = self.column_near(x);
        let x =
            if x < self.frozen_width() { f64::from(x) } else { f64::from(x) + untrack(|| self.grid.scroll_x().get()) };
        let middle = self.grid.col_offset(column) + f64::from(self.grid.col_width(column)) / 2.0;
        column + usize::from(x > middle)
    }

    /// The record at this distance from the top, or the closest one if something else is there.
    fn record_near(self, y: f32) -> Option<usize> {
        // Above the header the first record on the screen counts, until the edge scrolls further.
        let y = f64::from(y.max(self.grid.row_height(0))) + untrack(|| self.grid.scroll_y().get());
        let row = last_from(untrack(|| self.grid.row_count().get()), |row| self.grid.row_offset(row) <= y);
        untrack(|| {
            self.frame.table.read(|shown| {
                let record = |line: usize| match shown.outline.line(shown.view, line)? {
                    Line::Record { at, .. } => Some(at),
                    Line::Heading { .. } => None,
                };
                let line = row.saturating_sub(HEADER_ROWS).min(shown.outline.len().checked_sub(1)?);
                (0..=line).rev().find_map(record).or_else(|| (line..shown.outline.len()).find_map(record))
            })
        })
        .flatten()
    }
}

/// Whether a column goes anywhere if it is dropped in this gap.
const fn moves(from: usize, gap: usize) -> bool {
    gap != from && gap != from + 1
}

/// The last of `count` places for which this is true, if it is true for all before it. The first one if there is none.
fn last_from(count: usize, is_before: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = low + (high - low) / 2;
        if is_before(middle) { low = middle + 1 } else { high = middle }
    }
    low.saturating_sub(1)
}

/// Notes which row the pointer is over. A finger is over none.
pub(super) fn hovers(sheet: Sheet, slot: RecycledCell) -> impl Modifier {
    TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerMove,
        listener: Rc::new(move |cx| {
            let row = untrack(|| slot.cell.get()).map(|cell| cell.row);
            let is_over = cx.event().pointer_type() != NV_POINTER_TYPE_TOUCH && !sheet.is_dragged();
            if is_over {
                sheet.hovered.set_if_changed(row);
            }
        }),
    }
}

/// The line that shows where a column goes when people let go of it.
pub(super) fn place_of_column(sheet: Sheet) -> impl View {
    let grid = sheet.grid;
    let place = Memo::new(move || {
        let drag = sheet.drag.get()?;
        let Drag::Column(field, gap) = drag else {
            return None;
        };
        sheet.column_of(&field).filter(|from| moves(*from, gap))?;
        let last = grid.col_count().get().saturating_sub(1);
        let offset = grid.col_offset(gap.min(last)) + if gap > last { f64::from(grid.col_width(last)) } else { 0.0 };
        let is_frozen = gap < grid.frozen_cols();
        let x = if is_frozen { offset } else { (offset - grid.scroll_x().get()).max(f64::from(sheet.frozen_width())) };
        Some((x as f32 - 1.0).clamp(0.0, (grid.viewport_width().get() - 2.0).max(0.0)))
    });
    Show::new(
        move || place.get().is_some(),
        move || {
            Node::new().test_id(sheet.frame.id(format_args!("place"))).style(move || {
                let x = place.get().unwrap_or_default();
                let style = TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_bottom_px(0.0)
                    .width_px(2.0)
                    .z_index(4)
                    .pointer_events_none()
                    .bg(use_theme().border.focus);
                if sheet.is_rtl { style.inset_right_px(x) } else { style.inset_left_px(x) }
            })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_belongs_to_the_last_that_begins_before_it() {
        let starts = [0, 10, 30];
        let at = |x| last_from(starts.len(), |place| starts[place] <= x);
        assert_eq!([-5, 0, 9, 10, 29, 30, 99].map(at), [0, 0, 0, 1, 1, 2, 2]);
        assert_eq!(last_from(0, |_| true), 0);
    }

    #[test]
    fn a_column_moves_unless_it_is_dropped_beside_itself() {
        assert_eq!([0, 1, 2, 3, 4].map(|gap| moves(2, gap)), [true, true, false, false, true]);
    }
}
