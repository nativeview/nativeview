//! A scroller with a border shows its last row and column whole. Hosts report the box with the borders, and what is
//! inside is smaller.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::ColorRgba;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_view::{AnyView, IntoAnyView, Node, Text};
use nativeview_virtual_list::{
    Axis, CellCoord, CellPin, Grid2DControllerConfig, InlineDirection, RowContent, ScrollAlign, Sliver,
    SliverController, SliverControllerConfig, SliverScrollView, VirtualGrid2D, VirtualGrid2DController, VirtualList,
    VirtualListController, VirtualListControllerConfig,
};

use crate::support::Host;

const LAST: usize = 99;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    List(Axis),
    Grid(InlineDirection),
    Sliver,
}

pub const KINDS: [Kind; 5] = [
    Kind::List(Axis::Vertical),
    Kind::List(Axis::Horizontal),
    Kind::Grid(InlineDirection::Ltr),
    Kind::Grid(InlineDirection::Rtl),
    Kind::Sliver,
];

#[derive(Clone, Copy)]
pub enum Ctrl {
    List(VirtualListController),
    Grid(VirtualGrid2DController),
    Sliver(SliverController),
}

fn item(id: String) -> AnyView {
    Node::new().style(|| TypedStyle::new().width_px(40.0).height_px(40.0)).test_id(id).child(Text("item")).into_any_view()
}

/// The scroller, as large as its parent or as the app says.
fn scroller(kind: Kind, said: Option<f32>, style: impl Fn() -> TypedStyle + Copy + 'static) -> (Ctrl, AnyView) {
    let border = move || Some(style());
    match kind {
        Kind::List(axis) => {
            let ctrl = VirtualListController::new(VirtualListControllerConfig {
                item_count: LAST + 1,
                fixed_item_size: Some(40.0),
                axis,
                ..Default::default()
            });
            let view = VirtualList::builder()
                .controller(ctrl)
                .viewport_override(move || said)
                .test_id("scroller")
                .nv_style(border)
                .render_item(|i: usize| item(format!("item-{i}")))
                .build()
                .into_any_view();
            (Ctrl::List(ctrl), view)
        }
        Kind::Grid(direction) => {
            let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
                row_count: LAST + 1,
                col_count: LAST + 1,
                default_row_height: 40.0,
                default_col_width: 40.0,
                frozen_rows: 1,
                frozen_cols: 1,
                row_content: RowContent::Exact,
                direction,
                ..Default::default()
            });
            let view = VirtualGrid2D::builder()
                .controller(ctrl)
                .viewport_width_override(move || said)
                .viewport_height_override(move || said)
                .test_id("scroller")
                .nv_style(border)
                .render_cell(|(c, _): (CellCoord, CellPin)| {
                    item(if c.row == c.col { format!("item-{}", c.row) } else { format!("cell-{}-{}", c.row, c.col) })
                })
                .build()
                .into_any_view();
            (Ctrl::Grid(ctrl), view)
        }
        Kind::Sliver => {
            let ctrl = SliverController::new(SliverControllerConfig::default());
            let view = SliverScrollView::builder()
                .controller(ctrl)
                .viewport_override(move || said)
                .test_id("scroller")
                .nv_style(border)
                .slivers(vec![
                    Sliver::list("rows", LAST + 1).fixed_item_size(40.0).render_item(|i| item(format!("item-{i}"))),
                ])
                .build()
                .into_any_view();
            (Ctrl::Sliver(ctrl), view)
        }
    }
}

pub struct Fx {
    pub host: Host,
    pub ctrl: Ctrl,
    pub kind: Kind,
}

impl Fx {
    pub fn new(kind: Kind, said: Option<f32>, style: impl Fn() -> TypedStyle + Copy + 'static) -> Self {
        let slot = Rc::new(Cell::new(None));
        let out = Rc::clone(&slot);
        let host = Host::new(move || {
            let (ctrl, view) = scroller(kind, said, style);
            out.set(Some(ctrl));
            view
        });
        Self { host, ctrl: slot.get().expect("a controller"), kind }
    }

    /// Scrolls to the end, as the host does that is asked to.
    fn scroll_to_end(&mut self) {
        let node = self.host.find("scroller");
        self.host.report_sizes(node);
        let ctrl = self.ctrl;
        let asked = |host: &Host| {
            host.surface.in_root_scope(|| match ctrl {
                Ctrl::List(ctrl) => (0.0, ctrl.scroll_offset().get()),
                Ctrl::Grid(ctrl) => (ctrl.scroll_x().get(), ctrl.scroll_y().get()),
                Ctrl::Sliver(ctrl) => (0.0, ctrl.scroll_offset().get()),
            })
        };
        self.host.surface.in_root_scope(|| match ctrl {
            Ctrl::List(ctrl) => ctrl.scroll_to_index(LAST, ScrollAlign::Nearest),
            Ctrl::Grid(ctrl) => ctrl.scroll_to_cell(LAST, LAST, ScrollAlign::Nearest, ScrollAlign::Nearest),
            Ctrl::Sliver(ctrl) => ctrl.scroll_to_offset(1_000_000.0),
        });
        self.host.commit();
        let (x, y) = asked(&self.host);
        let (x, y) = match self.kind {
            Kind::List(Axis::Horizontal) => (y, 0.0),
            Kind::Grid(InlineDirection::Rtl) => (-x, y),
            _ => (x, y),
        };
        self.host.backend.set_scroll_offset(node, x as f32, y as f32);
        self.host.scroll(node, x as f32, y as f32);
    }

    /// How much of the last item the inner edges of the scroller hide.
    fn hidden(&self, [top, right, bottom, left]: [f32; 4]) -> f32 {
        let rect = |id: &str| {
            let node = self.host.find(id);
            self.host.backend.scene().visual_rect_of(self.host.surface.store(), node).expect("a place")
        };
        let (port, item) = (rect("scroller"), rect(&format!("item-{LAST}")));
        let over = [
            port.y + top - item.y,
            item.x + item.width - (port.x + port.width - right),
            item.y + item.height - (port.y + port.height - bottom),
            port.x + left - item.x,
        ];
        over.into_iter().fold(0.0, f32::max)
    }
}

#[test]
fn the_last_item_is_whole_whatever_the_border() {
    for kind in KINDS {
        for said in [None, Some(240.0)] {
            for width in [0.0, 1.0, 4.0] {
                let mut f = Fx::new(kind, said, move || TypedStyle::new().border(width, ColorRgba::BLACK));
                f.scroll_to_end();
                assert_eq!(f.hidden([width; 4]), 0.0, "{kind:?}, size {said:?}, border {width}");
            }
        }
    }
}

#[test]
fn a_border_on_some_sides_counts_for_those() {
    for kind in KINDS {
        let mut f = Fx::new(kind, None, || {
            TypedStyle::new().border_bottom_width(6.0).border_right_width(3.0)
        });
        f.scroll_to_end();
        assert_eq!(f.hidden([0.0, 3.0, 6.0, 0.0]), 0.0, "{kind:?}");
    }
}

/// The box of the scroller stays as it is then, and only its inside changes.
#[test]
fn a_border_that_comes_later_counts_too() {
    for kind in KINDS {
        let slot = Rc::new(Cell::new(None));
        let out = Rc::clone(&slot);
        let signal = Rc::new(Cell::new(None::<LocalSignal<f32>>));
        let made = Rc::clone(&signal);
        let host = Host::new(move || {
            let width = LocalSignal::new(0.0);
            made.set(Some(width));
            let (ctrl, view) = scroller(kind, None, move || TypedStyle::new().border(width.get(), ColorRgba::BLACK));
            out.set(Some(ctrl));
            view
        });
        let mut f = Fx { host, ctrl: slot.get().expect("a controller"), kind };
        f.scroll_to_end();
        assert_eq!(f.hidden([0.0; 4]), 0.0, "{kind:?}: without");
        let width = signal.get().expect("a signal");
        for px in [5.0, 2.0] {
            f.host.surface.in_root_scope(|| width.set(px));
            f.host.commit();
            f.scroll_to_end();
            assert_eq!(f.hidden([px; 4]), 0.0, "{kind:?}: {px}");
        }
    }
}
