//! The rows of a [`super::VirtualGrid2D`] on the web, for screen readers.
//!
//! The cells of a row are in up to two layers, since frozen columns lie above the others. No node can contain them all.
//! So a node of its own stands for each row and names its cells (`aria-owns`): a browser does not take cells without
//! rows for a grid. Other hosts read the numbers of the cells.

use std::fmt::Write as _;
use std::ops::Range;
use std::sync::Arc;

use nativeview_accessibility::{AriaTableIndex, TableSemantics};
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, on_cleanup};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Display, PointerEvents, Position};
use nativeview_view::{AnyView, AriaProps, ForKeyed, IntoAnyView, Node, table_effect};

use crate::estimator::ItemType;
use crate::layout::CellCoord;
use crate::recycle::{SlotId, SlotRequest};
use crate::view::grid2d::controller::VirtualGrid2DController;
use crate::view::grid2d::engine::{Band, CellBand};
use crate::view::slot::{Slot, SlotBinding, SlotSet, set_if_changed};
use crate::view::sync_signal_vec;

/// The slot of a cell. Its node is named after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CellSlot {
    pub(crate) band: CellBand,
    pub(crate) id: SlotId,
}

impl CellSlot {
    /// Writes the id of the node.
    pub(crate) fn write_name(self, grid: &str, out: &mut String) {
        let _ = write!(out, "{grid}-slot-{}-{}", self.band as u8, self.id.raw());
    }
}

/// Signals of the node of a row.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RowSignals {
    binding: SlotBinding<usize>,
    cells: LocalSignal<Vec<CellSlot>>,
}

impl Slot<usize> for RowSignals {
    fn binding(&self) -> SlotBinding<usize> {
        self.binding
    }
}

/// The rows that have cells now, and the nodes that stand for them.
pub(crate) struct Rows {
    slots: SlotSet<usize, RowSignals>,
    order: LocalSignal<Vec<SlotId>>,
    /// The mounted cells, in the order in which people read them.
    cells: Vec<(CellCoord, CellSlot)>,
    /// The rows and their parts of `cells`.
    rows: Vec<(usize, Range<usize>)>,
    /// The cells of one row, reused.
    names: Vec<CellSlot>,
}

impl Rows {
    fn new() -> Self {
        Self {
            slots: SlotSet::new(64),
            order: LocalSignal::new(Vec::with_capacity(64)),
            cells: Vec::with_capacity(256),
            rows: Vec::with_capacity(64),
            names: Vec::with_capacity(32),
        }
    }

    /// Finds the rows of the cells that have a slot now, and a node for each.
    pub(crate) fn assign(&mut self, bands: &[Band; 4], is_scrolling: bool) {
        self.cells.clear();
        for (band, cells) in CellBand::ALL.into_iter().zip(bands) {
            self.cells.extend(cells.placed().map(|(cell, id)| (cell, CellSlot { band, id })));
        }
        self.cells.sort_unstable_by_key(|(cell, _)| (cell.row, cell.col));
        self.rows.clear();
        let mut start = 0;
        for row in self.cells.chunk_by(|(a, _), (b, _)| a.row == b.row) {
            self.rows.push((row[0].0.row, start..start + row.len()));
            start += row.len();
        }
        let requests = self.rows.iter().enumerate();
        self.slots.assign(
            requests.map(|(index, (row, _))| SlotRequest { index, key: *row, item_type: ItemType::DEFAULT }),
            |_, _| 0,
            is_scrolling,
        );
    }

    /// Tells every node which row it stands for.
    pub(crate) fn show(&mut self) {
        let Self { slots, order, cells, rows, names } = self;
        for (assigned, (row, range)) in slots.active().iter().zip(rows.iter()) {
            let Some(slot) = slots.get(assigned.slot_id) else {
                continue;
            };
            names.clear();
            names.extend(cells[range.clone()].iter().map(|(_, slot)| *slot));
            sync_signal_vec(slot.cells, names);
            set_if_changed(slot.binding.shown, Some(*row));
            set_if_changed(slot.binding.assigned, Some(*row));
        }
        for slot in slots.pooled() {
            set_if_changed(slot.binding.assigned, None);
        }
        sync_signal_vec(*order, slots.order());
    }

    fn initial(&self, id: SlotId) -> RowSignals {
        let row = self.slots.active_slot(id).and_then(|slot| self.rows.get(slot.index));
        let cells = row.map_or(&[][..], |(_, range)| &self.cells[range.clone()]);
        RowSignals {
            binding: SlotBinding::new(row.map(|(row, _)| *row)),
            cells: LocalSignal::new(cells.iter().map(|(_, slot)| *slot).collect()),
        }
    }
}

impl VirtualGrid2DController {
    /// Starts to keep an account of the rows; the order of their nodes.
    fn keep_rows(self) -> LocalSignal<Vec<SlotId>> {
        self.engine.with_mut(|engine| {
            let mut rows = Rows::new();
            rows.assign(&engine.bands, false);
            rows.show();
            let order = rows.order;
            engine.rows = Some(rows);
            order
        })
    }

    fn forget_rows(self) {
        let _ = self.engine.try_write(|engine| engine.rows = None);
    }

    fn mount_row(self, id: SlotId) -> RowSignals {
        self.engine.with_mut(|engine| {
            let rows = engine.rows.as_mut().expect("nodes of rows are gone before their account");
            let row = rows.initial(id);
            rows.slots.mounted(id, row);
            row
        })
    }

    fn unmount_row(self, id: SlotId) {
        let _ = self.engine.try_write(|engine| engine.rows.as_mut().map(|rows| rows.slots.unmounted(id)));
    }
}

/// The nodes of all rows. They have no size: a browser takes the place of a row from its cells.
///
/// `semantics` says what a row is beyond its number.
pub(crate) fn rows(
    ctrl: VirtualGrid2DController,
    grid: Arc<str>,
    semantics: Option<Callback<ReadSignal<Option<usize>>, AriaProps>>,
) -> AnyView {
    let order = ctrl.keep_rows();
    on_cleanup(move || ctrl.forget_rows());
    let rows = ForKeyed::from_signal(order.read_only(), move |id: SlotId| {
        let row = ctrl.mount_row(id);
        on_cleanup(move || ctrl.unmount_row(id));
        self::row(row, grid.clone(), semantics)
    });
    Node::new()
        .style(TypedStyle::new().position(Position::Absolute).pointer_events(PointerEvents::None))
        .child(rows)
        .into_any_view()
}

fn row(row: RowSignals, grid: Arc<str>, semantics: Option<Callback<ReadSignal<Option<usize>>, AriaProps>>) -> AnyView {
    let at = row.binding.assigned.read_only();
    let cells = move || {
        row.cells.with(|cells| {
            let mut names = String::with_capacity(cells.len() * (grid.len() + 12));
            for (at, cell) in cells.iter().enumerate() {
                if at > 0 {
                    names.push(' ');
                }
                cell.write_name(&grid, &mut names);
            }
            names
        })
    };
    let props = semantics.and_then(|semantics| semantics.try_call(at)).unwrap_or_default();
    Node::new()
        .aria(props.role(AriaRole::Row).owns(cells))
        .with(table_effect(
            move || at.get().map_or(0, |row| row + 1),
            |tx, node, row: &usize| {
                tx.edit::<TableSemantics>(node).row_index(AriaTableIndex(*row as u32));
            },
        ))
        .style(move || {
            let style = TypedStyle::new().position(Position::Absolute);
            if at.get().is_some() { style } else { style.display(Display::None) }
        })
        .into_any_view()
}
