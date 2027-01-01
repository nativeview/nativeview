//! Pinned headers lie in the scroller, so a finger or a wheel on them scrolls it, and the host keeps them in view.

use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_style::TypedStyle;
use nativeview_view::{IntoAnyView, Node, Text};
use nativeview_virtual_list::{
    Axis, InlineDirection, ItemKey, PositioningMode, RowContent, Sliver, SliverController, SliverControllerConfig,
    SliverScrollView, StickyHeaderPlacement, StickyMode, VirtualList, VirtualListController, VirtualListControllerConfig,
    sticky_specs_from_indices,
};

use super::support::{Host, NO_OVERSCAN, raised};

/// What `Host` shows.
const VIEW: f32 = 400.0;
const ITEM: f32 = 40.0;
/// Every tenth item is a header.
const SECTION: usize = 10;

#[derive(Clone, Copy, Debug)]
struct Case {
    axis: Axis,
    direction: InlineDirection,
}

const CASES: [Case; 3] = [
    Case { axis: Axis::Vertical, direction: InlineDirection::Ltr },
    Case { axis: Axis::Horizontal, direction: InlineDirection::Ltr },
    Case { axis: Axis::Horizontal, direction: InlineDirection::Rtl },
];

impl Case {
    fn list(self, positioning: PositioningMode) -> Host {
        Host::new(move || {
            let ctrl = VirtualListController::new(VirtualListControllerConfig {
                item_count: 1_000,
                fixed_item_size: Some(ITEM),
                axis: self.axis,
                direction: self.direction,
                positioning,
                row_content: RowContent::Exact,
                overscan: NO_OVERSCAN,
                sticky_mode: StickyMode::Push,
                ..VirtualListControllerConfig::default()
            });
            VirtualList::builder()
                .controller(ctrl)
                .viewport_override(VIEW)
                .test_id("list")
                .sticky_headers(sticky_specs_from_indices(&(0..1_000).step_by(SECTION).collect::<Vec<_>>()))
                .render_sticky_header(|pinned: StickyHeaderPlacement| {
                    let style = || TypedStyle::new().min_width_px(ITEM).min_height_px(ITEM);
                    Node::new().style(style).child(Text(pinned.index.to_string())).into_any_view()
                })
                .render_item(|index: usize| raised(format!("item {index}")))
                .build()
        })
    }

    /// Scrolls as a host does: its own offset counts from the right edge where text runs from right to left.
    fn scroll(self, host: &mut Host, by: f32) {
        let scroller = host.find("list");
        let (x, y) = match (self.axis, self.direction) {
            (Axis::Vertical, _) => (0.0, by),
            (Axis::Horizontal, InlineDirection::Ltr) => (by, 0.0),
            (Axis::Horizontal, InlineDirection::Rtl) => (-by, 0.0),
        };
        host.backend.set_scroll_offset(scroller, x, y);
        host.scroll(scroller, x, y);
    }

    /// How far a node is from the edge at which the list begins.
    fn start_of(self, rect: LayoutRect) -> f32 {
        match (self.axis, self.direction) {
            (Axis::Vertical, _) => rect.y,
            (Axis::Horizontal, InlineDirection::Ltr) => rect.x,
            (Axis::Horizontal, InlineDirection::Rtl) => VIEW - rect.x - rect.width,
        }
    }

    /// The node on top, this far from the start.
    fn touched(self, host: &Host, start_of: f32) -> NodeId {
        let (x, y) = match (self.axis, self.direction) {
            (Axis::Vertical, _) => (5.0, start_of),
            (Axis::Horizontal, InlineDirection::Ltr) => (start_of, 5.0),
            (Axis::Horizontal, InlineDirection::Rtl) => (VIEW - start_of, 5.0),
        };
        host.backend.scene().hit_test_painted(host.surface.store(), x, y).expect("something at the start")
    }
}

fn is_in(host: &Host, node: NodeId, around: NodeId) -> bool {
    std::iter::successors(Some(node), |&at| host.surface.store().parent(at)).any(|at| at == around)
}

#[test]
fn a_header_stays_at_the_start_until_the_next_one_pushes_it() {
    for case in CASES {
        for positioning in [PositioningMode::FlowSpacers, PositioningMode::PositionedCanvas] {
            let mut host = case.list(positioning);
            for (scroll, header, at) in [
                (0.0, 0, 0.0),
                (100.0, 0, 0.0),
                (370.0, 0, -10.0),
                (400.0, 10, 0.0),
                (8_390.0, 200, -30.0),
                (39_600.0, 990, 0.0),
                (20.0, 0, 0.0),
            ] {
                case.scroll(&mut host, scroll);
                let node = host.find(&format!("list-sticky-{header}"));
                let rect = host.backend.scene().visual_rect_of(host.surface.store(), node).expect("a laid out header");
                let label = format!("{case:?} {positioning:?} at {scroll}");
                assert!((case.start_of(rect) - at).abs() < 0.1, "{label}: {rect:?}");
                assert!(is_in(&host, case.touched(&host, 2.0), node), "{label}: something covers the header");
                assert!(is_in(&host, node, host.find("list")), "{label}: a swipe on the header scrolls nothing");
            }
        }
    }
}

#[test]
fn the_headers_of_slivers_lie_in_the_scroller_too() {
    let mut host = Host::new(|| {
        let ctrl = SliverController::new(SliverControllerConfig::default());
        let section = |key: u64| {
            [
                Sliver::sticky_header(ItemKey(key), ITEM, StickyMode::Push, || Text("header").into_any_view())
                    .fixed_extent(true),
                Sliver::list(ItemKey(key + 1), 50)
                    .fixed_item_size(ITEM)
                    .render_item(|index: usize| raised(format!("item {index}"))),
            ]
        };
        SliverScrollView::builder()
            .controller(ctrl)
            .viewport_override(VIEW)
            .viewport_cross_override(VIEW)
            .test_id("list")
            .slivers([section(1), section(11)].into_iter().flatten().collect::<Vec<_>>())
            .build()
    });
    let case = CASES[0];
    for (scroll, header) in [(300.0, 1), (2_300.0, 11)] {
        case.scroll(&mut host, scroll);
        let node = host.find(&format!("list-sticky-{header}"));
        let rect = host.backend.scene().visual_rect_of(host.surface.store(), node).expect("a laid out header");
        assert!(rect.y.abs() < 0.1 && (rect.width - VIEW).abs() < 0.1, "at {scroll}: {rect:?}");
        assert!(is_in(&host, case.touched(&host, 2.0), node), "at {scroll}: something covers the header");
        assert!(is_in(&host, node, host.find("list")), "at {scroll}: a swipe on the header scrolls nothing");
    }
}
