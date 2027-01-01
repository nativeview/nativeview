//! A collection as a table: columns that people sort, move and resize, and cells that they select and edit.
//!
//! All cells are in one [`VirtualGrid2D`], which only has those that are on the screen. Its first row is the header.
//! Below it come the lines of the [`UseTable`](nativeview_collection_view::prelude::UseTable), then the line that adds
//! a record, and the totals. Cells are used again when people scroll, so each follows the place that it stands for.

mod boxes;
mod end;
mod header;
mod heading;
mod keys;
mod marks;
mod menu;
mod pointer;
mod record;
mod size;

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_accessibility::{AriaTableIndex, TableSemantics};
use nativeview_collection_view::prelude::{CellAt, EditOn, Field, Line};
use nativeview_reactive::{LocalSignal, Memo, ReadSignal, StoredValue, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, AriaTriState, UserSelect};
use nativeview_view::{
    AriaProps, IntoAnyView, KeyedRemount, Modifier, Node, NodeRef, Show, View, table_effect, use_node_ref,
};
use nativeview_virtual_list::{
    CellCoord, Grid2DControllerConfig, InlineDirection, RecycledCell, ScrollAlign, VirtualGrid2D,
    VirtualGrid2DController,
};

use self::marks::Selected;
use self::menu::Opened;
use self::pointer::{Drag, Hand};
use super::CollectionFrame;
use super::act;
use super::edges;
use super::footer::footer_of_table;
use super::parts::nothing;
use crate::components::control_chrome::use_is_rtl;
use crate::components::interactive::InteractionProps;
use nativeview_primitives::pan::PanNodeExt;
use crate::theme::use_theme;

/// Rows of the grid above the first line: the header.
const HEADER_ROWS: usize = 1;

/// Shows a collection as a table. A layout of an app can have it as a part.
pub fn layout(frame: CollectionFrame) -> impl View {
    let is_rtl = Memo::new(|| use_is_rtl(None));
    let node = use_node_ref();
    let edges = edges::follow(frame, node);
    Node::new()
        .node_ref(node)
        .test_id(frame.id(format_args!("table")))
        .style(move || {
            let edges = edges.get();
            TypedStyle::new()
                .padding_left(edges.left)
                .padding_right(edges.right)
                .flex_col()
                .flex_grow(1.0)
                .width_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(0.0)
                .bg(use_theme().surface.base)
        })
        // A grid keeps the side that it starts on.
        .child(KeyedRemount::new(move || is_rtl.get(), move |is_rtl: &bool| Sheet::new(frame, *is_rtl).view()))
        .child(footer_of_table(frame))
        .child(
            Node::new()
                .test_id(frame.id(format_args!("below")))
                .style(move || TypedStyle::new().flex_shrink(0.0).min_height_px(edges.get().below + edges.get().room)),
        )
}

/// What the parts of a table share.
#[derive(Clone, Copy)]
struct Sheet {
    frame: CollectionFrame,
    grid: VirtualGrid2DController,
    is_rtl: bool,
    node: NodeRef,
    columns: Memo<Columns>,
    /// What stands below the lines.
    ends: Memo<Ends>,
    selected: Memo<Option<Selected>>,
    /// The first column stays where it is while the others scroll.
    is_frozen: LocalSignal<bool>,
    /// Content is hidden behind the first column.
    is_scrolled: Memo<bool>,
    /// The row under the pointer.
    hovered: LocalSignal<Option<usize>>,
    /// What people drag.
    drag: LocalSignal<Option<Drag>>,
    hand: StoredValue<Hand>,
    /// The column whose edge people drag, and how wide it is meanwhile.
    resized: LocalSignal<Option<(String, f32)>>,
    /// The menu of a column.
    menu: LocalSignal<Option<Opened>>,
}

/// The fields that have a column, in order.
#[derive(Clone, PartialEq)]
struct Columns(Rc<[Rc<Field>]>);

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Ends {
    lines: usize,
    adds: bool,
    totals: bool,
}

impl Ends {
    fn rows(self) -> usize {
        HEADER_ROWS + self.lines + usize::from(self.adds) + usize::from(self.totals)
    }
}

/// What stands in a row of the grid.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Header,
    Heading,
    Record,
    Adds,
    Totals,
    Nothing,
}

impl Sheet {
    fn new(frame: CollectionFrame, is_rtl: bool) -> Self {
        let table = frame.table;
        let ends = Memo::new(move || {
            let lines = table.lines();
            let is_grouped = table.spec().with(|spec| !spec.groups.is_empty());
            // An empty table has a better place to say so.
            Ends {
                lines,
                adds: lines > 0 && !is_grouped && table.rules(|rules| rules.add),
                totals: table.view().read(|view| !view.root().is_empty()) == Some(true)
                    && table.spec().with(|spec| !spec.totals.is_empty()),
            }
        });
        let grid = VirtualGrid2DController::new(Grid2DControllerConfig {
            row_count: untrack(|| ends.get()).rows(),
            frozen_rows: HEADER_ROWS,
            frozen_cols: 1,
            overscan_cols: 1,
            direction: if is_rtl { InlineDirection::Rtl } else { InlineDirection::Ltr },
            ..Grid2DControllerConfig::default()
        });
        let (drag, is_frozen) = (LocalSignal::new(None), LocalSignal::new(true));
        Self {
            frame,
            grid,
            is_rtl,
            node: use_node_ref(),
            columns: Memo::new(move || Columns(table.fields().iter().filter_map(|field| frame.field(field)).collect())),
            ends,
            selected: Memo::new(move || Selected::now(table, drag)),
            is_frozen,
            is_scrolled: Memo::new(move || is_frozen.get() && grid.scroll_x().get() > 0.5),
            hovered: LocalSignal::new(None),
            drag,
            hand: StoredValue::new(Hand::default()),
            resized: LocalSignal::new(None),
            menu: LocalSignal::new(None),
        }
    }

    fn view(self) -> impl View {
        let (frame, table) = (self.frame, self.frame.table);
        size::follow(self);
        self.reveal();
        self.keep_editor();
        let active = Memo::new(move || {
            let cursor = self.selected.get().filter(|_| table.editing().is_none())?.cursor;
            Some(CellCoord::new(
                table.read(|shown| shown.outline.line_of(cursor.record)).flatten()? + HEADER_ROWS,
                cursor.field,
            ))
        });
        let is_empty = Memo::new(move || self.ends.get().lines == 0);
        Node::new()
            .node_ref(self.node)
            .debug_id(frame.id(format_args!("grid")))
            .test_id(frame.id(format_args!("grid")))
            .aria(
                AriaProps::new()
                    .role(move || Some(if has_rows() && self.has_levels() { AriaRole::TreeGrid } else { AriaRole::Grid }))
                    .label(move || frame.label())
                    .multiselectable(true)
                    .read_only(move || !frame.can_edit(EditOn::is_possible))
                    .key_shortcuts(keys::SHORTCUTS)
                    .active_descendant(move || active.get().map(|cell| self.cell_id(cell))),
            )
            .with(table_effect(
                move || (self.ends.get().rows(), self.columns.with(|columns| columns.0.len())),
                |tx, node, (rows, columns): &(usize, usize)| {
                    tx.edit::<TableSemantics>(node).row_count(*rows as u32).col_count(*columns as u32);
                },
            ))
            .with(InteractionProps::new().focusable(true).tab_index(0_i16))
            .with(frame.takes_focus())
            .with(act::keys(frame, move || self.is_busy()))
            .with(keys::keys(self))
            .on_focus(move |cx| {
                // Without a cursor, the arrow keys have nowhere to start.
                let is_new = cx.event().flags().focus_visible() && untrack(|| self.selected.get()).is_none();
                if is_new && !self.has_menu() {
                    table.select(CellAt::default());
                }
            })
            .on_pan_in_scroller(move |_| self.is_draggable(), self.drags())
            .on_pointer(InteractionEvent::PointerLeave, move |_| self.hovered.set(None))
            .style(move || {
                let theme = use_theme();
                let style = TypedStyle::new()
                    .position_relative()
                    .flex_col()
                    .flex_grow(1.0)
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .min_height_px(0.0)
                    .overflow_clip()
                    .user_select(UserSelect::None)
                    .font_size(theme.typography.ui.size)
                    .color(theme.text.primary);
                // The cursor shows where the focus is. Without records there is none.
                if is_empty.get() {
                    style.on_focus_visible_with(|ring| ring.outline(2.0, theme.border.focus).outline_offset(-2.0))
                } else {
                    style.on_focus_visible_with(|ring| ring.outline(0.0, theme.border.focus))
                }
            })
            .child(
                VirtualGrid2D::builder()
                    .controller(self.grid)
                    .test_id(frame.id(format_args!("body")))
                    .keyboard_navigation(false)
                    .on_scroll(move |_: (f64, f64)| self.scrolled())
                    .nv_style(TypedStyle::new().flex_grow(1.0))
                    .render_recycled_cell(move |slot: RecycledCell| self.cell(slot).into_any_view())
                    .row_semantics(move |row: ReadSignal<Option<usize>>| self.row(row))
                    .build(),
            )
            .child(pointer::place_of_column(self))
            .child(menu::panel(self))
            .child(Show::new(
                move || is_empty.get(),
                move || nothing(frame, move || self.grid.row_height(0), move || drop(table.add_near(None))),
            ))
    }

    /// Whether lines are below others.
    fn has_levels(self) -> bool {
        self.frame.table.spec().with(|spec| !spec.groups.is_empty() || spec.nest.is_some())
    }

    /// What screen readers hear of a whole line in a browser.
    fn row(self, row: ReadSignal<Option<usize>>) -> AriaProps {
        let table = self.frame.table;
        let place = move || {
            let line = row.get().filter(|_| self.has_levels())?.checked_sub(HEADER_ROWS)?;
            let groups = table.spec().with(|spec| spec.groups.len());
            table.line(line, |_, line| match line {
                Line::Heading { depth, is_open, .. } => (depth, Some(is_open)),
                Line::Record { depth, children, is_open, .. } => (groups + depth, (children > 0).then_some(is_open)),
            })
        };
        AriaProps::new()
            .level(move || place().map(|(depth, _)| u8::try_from(depth + 1).unwrap_or(u8::MAX)))
            .expanded(move || {
                let is_open = place()?.1?;
                Some(if is_open { AriaTriState::True } else { AriaTriState::False })
            })
    }

    /// A slot of the grid. It is only built again if a line of another kind comes to it, or the first column: that one
    /// has the names of the lines, also where it is too wide to stay in sight.
    fn cell(self, slot: RecycledCell) -> impl View {
        let kind = Memo::new(move || {
            slot.cell.get().map_or((Kind::Nothing, false), |cell| (self.kind(cell.row), cell.col == 0))
        });
        KeyedRemount::new(
            move || kind.get(),
            move |&(kind, is_first): &(Kind, bool)| match kind {
                Kind::Header => header::cell(self, slot, is_first).into_any_view(),
                Kind::Heading => heading::cell(self, slot, is_first).into_any_view(),
                Kind::Record => record::cell(self, slot, is_first).into_any_view(),
                Kind::Adds => end::adds(self, slot, is_first).into_any_view(),
                Kind::Totals => end::totals(self, slot, is_first).into_any_view(),
                Kind::Nothing => ().into_any_view(),
            },
        )
    }

    fn kind(self, row: usize) -> Kind {
        let Some(line) = row.checked_sub(HEADER_ROWS) else {
            return Kind::Header;
        };
        match self.frame.table.line(line, |_, line| matches!(line, Line::Heading { .. })) {
            Some(true) => Kind::Heading,
            Some(false) => Kind::Record,
            None => {
                let ends = self.ends.get();
                match (line.saturating_sub(ends.lines), ends.adds, ends.totals) {
                    (0, true, _) => Kind::Adds,
                    (0, false, true) | (1, true, true) => Kind::Totals,
                    _ => Kind::Nothing,
                }
            }
        }
    }

    /// The field of a column. The caller runs again when the columns change.
    fn column(self, at: usize) -> Option<Rc<Field>> {
        self.columns.with(|columns| columns.0.get(at).cloned())
    }

    /// The column of a field.
    fn column_of(self, field: &str) -> Option<usize> {
        self.columns.with(|columns| columns.0.iter().position(|column| column.id == field))
    }

    /// Scrolls to where people go with the keyboard, or by undoing something.
    fn reveal(self) {
        let table = self.frame.table;
        create_effect(move || {
            let Some((line, column)) = table.place_to_reveal() else {
                return;
            };
            untrack(|| {
                // While people drag, the edge of the table scrolls it.
                if self.drag.with(Option::is_some) {
                    return;
                }
                // The headings right above a record say what it belongs to.
                let is_heading = |line| table.line(line, |_, line| matches!(line, Line::Heading { .. })) == Some(true);
                let top = (0..line).rev().take_while(|line| is_heading(*line)).last();
                for line in top.into_iter().chain([line]) {
                    self.grid.scroll_to_cell(line + HEADER_ROWS, column, ScrollAlign::Nearest, ScrollAlign::Nearest);
                }
            });
        });
    }

    /// Keeps the cell that is edited on the screen when others change the order of the records. If people scroll it
    /// away themselves, the edit ends and what they typed is kept: its editor is gone.
    ///
    /// This runs after [`reveal`](Self::reveal), which scrolls to an edit that begins out of sight.
    fn keep_editor(self) {
        let table = self.frame.table;
        let edited = Memo::new(move || {
            table.editing()?;
            let cursor = self.selected.get()?.cursor;
            Some((table.read(|shown| shown.outline.line_of(cursor.record)).flatten()? + HEADER_ROWS, cursor.field))
        });
        create_effect(move || {
            // A keyboard on the screen takes room, and so does another window beside this one.
            self.grid.viewport_height().get();
            self.grid.viewport_width().get();
            if let Some((row, column)) = edited.get() {
                self.grid.scroll_to_cell(row, column, ScrollAlign::Nearest, ScrollAlign::Nearest);
            }
        });
        create_effect(move || {
            let seen = self.seen();
            let is_away = |(row, column)| seen.is_some_and(|seen| !self.is_in(seen, row, column));
            if untrack(|| edited.get()).is_some_and(is_away) {
                untrack(|| table.leave());
                self.frame.focus();
            }
        });
    }

    /// The part of the content that people see between the header, the first column and the edges, as start and end
    /// from left to right and from top to bottom. The caller runs again when it changes. None before the layout.
    fn seen(self) -> Option<[(f64, f64); 2]> {
        let grid = self.grid;
        let (width, height) = (f64::from(grid.viewport_width().get()), f64::from(grid.viewport_height().get()));
        let (x, y) = (grid.scroll_x().get(), grid.scroll_y().get());
        let (start, top) = (x + f64::from(self.frozen_width()), y + f64::from(grid.row_height(0)));
        (height > 0.0).then_some([(start, x + width), (top, y + height)])
    }

    /// Whether any of a cell is in this part. The grid also has cells just outside of it.
    fn is_in(self, [across, down]: [(f64, f64); 2], row: usize, column: usize) -> bool {
        let grid = self.grid;
        let is_between = |start: f64, size: f32, (from, to): (f64, f64)| start + f64::from(size) > from && start < to;
        is_between(grid.row_offset(row), grid.row_height(row), down)
            && (column < grid.frozen_cols() || is_between(grid.col_offset(column), grid.col_width(column), across))
    }

    /// What a cell is called in tests, and for screen readers.
    fn cell_id(self, cell: CellCoord) -> String {
        self.frame.id(format_args!("cell-{}-{}", cell.row - HEADER_ROWS, cell.col))
    }

    fn scrolled(self) {
        // Another row is under the pointer now. It says so when it moves.
        if self.hovered.with_untracked(Option::is_some) {
            self.hovered.set(None);
        }
        self.follow();
    }
}

/// Whether the cells of a line belong to a row, which then has the level. Shares
/// [`nativeview_view::is_web_dom_host`] with `VirtualGrid2D` so `Table` and its grid always agree
/// across `wasm32`, native Web SSR (`HostToolkit::WebDom`), and style-only Web previews.
fn has_rows() -> bool {
    nativeview_view::is_web_dom_host()
}

/// Says where a cell is among all, for screen readers.
fn counted(slot: RecycledCell) -> impl Modifier {
    table_effect(
        move || slot.in_use().map_or((0, 0), |cell| (cell.row + 1, cell.col + 1)),
        |tx, node, (row, column): &(usize, usize)| {
            tx.edit::<TableSemantics>(node)
                .row_index(AriaTableIndex(*row as u32))
                .col_index(AriaTableIndex(*column as u32));
        },
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_interop::traits::{HostToolkit, ReactiveTraitStore, TraitStore};
    use nativeview_style::{PlatformKind, scoped_runtime_platform_kind};
    use nativeview_view::{ReactiveSurface, TraitProvider, ViewFn};

    use super::has_rows;

    fn eval_has_rows(toolkit: HostToolkit) -> bool {
        let mut raw = TraitStore::new();
        raw.set::<HostToolkit>(toolkit);
        let traits = ReactiveTraitStore::new_root(raw);
        let seen = Rc::new(Cell::new(false));
        let seen_mount = Rc::clone(&seen);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let seen_inner = Rc::clone(&seen_mount);
            TraitProvider::new(
                traits,
                ViewFn::new(move |_cx, _target| {
                    seen_inner.set(has_rows());
                }),
            )
        });
        let _ = surface.render_nv02_slice(FrameId(1));
        seen.get()
    }

    #[test]
    fn has_rows_matches_web_dom_during_native_ssr() {
        let _native = scoped_runtime_platform_kind(PlatformKind::Macos);
        assert!(
            eval_has_rows(HostToolkit::WebDom),
            "native Web SSR (HostToolkit::WebDom) must emit row wrappers matching wasm32 hydration"
        );
        assert!(
            !eval_has_rows(HostToolkit::Skia),
            "non-Web hosts must keep flat table cells"
        );
    }
}
