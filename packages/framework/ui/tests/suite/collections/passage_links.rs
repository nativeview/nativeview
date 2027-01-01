//! `use_passage_links` with real layout: picking, aligning, scrolling, growing, and disappearing passages.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, EventBatchBuf};
use nativeview_engine::StoreBackend;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_svg::{Svg, SvgPicture, VectorPathCmd};
use nativeview_tables::tables::Display;
use nativeview_ui::components::passage_links::{
    use_passage_links, ConnectorShape, ConnectorStyle, LinkSide, PassageBox, PassageGutter, PassageLinks,
};
use nativeview_ui::components::ribbon::ribbon_path;
use nativeview_view::{For, Node, View};

use crate::common::UiHarness;

const COUNT: usize = 60;

#[derive(Clone, Copy)]
struct Probe {
    links: PassageLinks,
    /// Height of every block on the end side.
    end_height: LocalSignal<f32>,
    end_keys: LocalSignal<Vec<usize>>,
    selected: LocalSignal<usize>,
    /// What the selected passage is drawn with.
    shape: LocalSignal<ConnectorShape>,
    /// A block or a surface that is not displayed.
    hidden: LocalSignal<&'static str>,
}

impl Probe {
    fn shown(self, name: &str, style: TypedStyle) -> TypedStyle {
        if self.hidden.get() == name { style.display(Display::None) } else { style }
    }
}

fn side(probe: Probe, side: LinkSide) -> impl View {
    let name = if side == LinkSide::Start { "start" } else { "end" };
    let keys = move || if side == LinkSide::Start { (0..COUNT).collect() } else { probe.end_keys.get() };
    let content = Node::new().style(TypedStyle::new().flex_col().width_pct(100.0).flex_shrink(0.0)).child(For::new(
        keys,
        |key| *key,
        move |key| {
            let key = nativeview_reactive::untrack(|| key.get());
            let height = move || if side == LinkSide::Start { 80.0 } else { probe.end_height.get() };
            let id = format!("{name}-{key}");
            let block = Node::new()
                .test_id(id.clone())
                .style(move || probe.shown(&id, TypedStyle::new().width_pct(100.0).height_px(height()).flex_shrink(0.0)));
            probe.links.passage(side, format!("p{key}"), block)
        },
    ));
    probe.links.surface(
        side,
        Node::new()
            .test_id(name)
            .style(move || probe.shown(name, TypedStyle::new().flex_col().width_px(300.0).height_px(600.0)))
            .child(probe.links.content(side, content)),
    )
}

fn mount() -> (UiHarness, Probe) {
    let slot: Rc<std::cell::OnceCell<Probe>> = Rc::default();
    let filled = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        let probe = Probe {
            links: use_passage_links(),
            end_height: LocalSignal::new(50.0),
            end_keys: LocalSignal::new((0..COUNT).collect()),
            selected: LocalSignal::new(0),
            shape: LocalSignal::new(ConnectorShape::Line),
            hidden: LocalSignal::new(""),
        };
        let _ = filled.set(probe);
        let keys: Vec<Rc<str>> = (0..COUNT).map(|key| Rc::from(format!("p{key}"))).collect();
        Node::new()
            .style(TypedStyle::new().flex_row().width_px(800.0).height_px(600.0))
            .child(side(probe, LinkSide::Start))
            .child(
                PassageGutter::builder()
                    .links(probe.links)
                    .keys(keys)
                    .style_of(Rc::new(move |key: &str| ConnectorStyle {
                        color: ColorRgba::rgb(1, 2, 3),
                        width: 2.0,
                        dashed: false,
                        shape: if key == format!("p{}", probe.selected.get()) { probe.shape.get() } else { ConnectorShape::Tick },
                    }) as Rc<dyn Fn(&str) -> ConnectorStyle>)
                    .test_id("gutter")
                    .nv_style(TypedStyle::new().width_px(46.0).height_pct(100.0))
                    .build(),
            )
            .child(side(probe, LinkSide::End))
    });
    settle(&mut h);
    (h, *slot.get().expect("mounted"))
}

/// Hands what was laid out and scrolled back to the application, until nothing moves any more.
fn settle(h: &mut UiHarness) {
    for _ in 0..4 {
        h.render();
        let mut batch = EventBatchBuf::new();
        h.backend.drain_events(&mut batch);
        h.dispatch_events(batch.as_validated());
    }
    h.render();
}

/// Does something a handler would do.
fn act(h: &mut UiHarness, f: impl FnOnce()) {
    h.surface.in_root_scope(f);
    settle(h);
}

/// Offset the surface was last told to take.
fn told(h: &UiHarness, surface: &str) -> Option<f32> {
    h.scroll_requested(h.find(surface)).and_then(|(offset, sequence)| offset.filter(|_| sequence != 0))
}

fn connect(h: &UiHarness, probe: Probe, key: usize) -> (f32, f32) {
    h.surface.in_root_scope(|| {
        let at = |side| probe.links.attachment(side, &format!("p{key}")).expect("laid out").y;
        (at(LinkSide::Start), at(LinkSide::End))
    })
}

#[test]
fn picking_moves_the_other_side_only() {
    let (mut h, probe) = mount();
    act(&mut h, || probe.links.align(LinkSide::Start, "p4"));
    assert_eq!(told(&h, "start"), None, "the side picked from stays still");
    // p4: 320 px down on the start side, 200 px down on the end side, which cannot scroll above its start.
    assert_eq!(told(&h, "end"), Some(0.0));

    h.scroll("start", 1200.0);
    settle(&mut h);
    act(&mut h, || probe.links.align(LinkSide::Start, "p18"));
    assert_eq!(told(&h, "start"), None);
    let (start, end) = connect(&h, probe, 18);
    // Attached beside the first lines: half of min(height, 60).
    assert_eq!(start - 30.0, end - 25.0);
}

#[test]
fn opening_at_a_passage_moves_nothing_that_is_in_sight() {
    let (mut h, probe) = mount();
    act(&mut h, || probe.links.reveal(LinkSide::Start, "p4"));
    assert_eq!((told(&h, "start"), told(&h, "end")), (None, None));
    act(&mut h, || probe.links.reveal(LinkSide::Start, "p40"));
    let (start, end) = connect(&h, probe, 40);
    assert_eq!(start - 30.0, end - 25.0);
}

#[test]
fn picking_from_a_list_brings_both_into_view() {
    let (mut h, probe) = mount();
    act(&mut h, || probe.links.align(LinkSide::End, "p40"));
    let (start, end) = connect(&h, probe, 40);
    assert_eq!(start - 30.0, end - 25.0);
    assert!((0.0..600.0).contains(&start));
}

#[test]
fn a_passage_that_grows_pushes_the_ones_below() {
    let (mut h, probe) = mount();
    let before = connect(&h, probe, 5).1;
    act(&mut h, || probe.end_height.set(70.0));
    assert_eq!(connect(&h, probe, 5).1 - before, 5.0 * 20.0 + 5.0);
}

#[test]
fn a_counterpart_that_does_not_exist_yet_is_awaited_and_a_removed_one_forgotten() {
    let (mut h, probe) = mount();
    act(&mut h, || probe.end_keys.set((0..COUNT).filter(|key| *key != 50).collect()));
    assert!(h.surface.in_root_scope(|| probe.links.attachment(LinkSide::End, "p50")).is_none());
    act(&mut h, || probe.links.align(LinkSide::Start, "p50"));
    assert_eq!(told(&h, "end"), None);
    act(&mut h, || probe.end_keys.set((0..COUNT).collect()));
    let (start, end) = connect(&h, probe, 50);
    assert_eq!(start - 30.0, end - 25.0);
}

#[test]
fn the_gutter_draws_one_line_across_and_a_tick_per_visible_passage() {
    let (mut h, probe) = mount();
    let shapes = |h: &UiHarness| {
        let store = h.surface.store();
        let frame = h.find("gutter");
        assert!(store.try_row::<Svg>(frame).is_none(), "the measured frame draws nothing itself");
        let picture = store.try_row::<Svg>(store.children(frame)[0]).and_then(|row| store.resource::<SvgPicture>(row.picture()));
        picture.map_or(0, |picture| picture.shapes().count())
    };
    // 600 px show 8 of the start side (80 px each); the selected one is among them.
    assert_eq!(shapes(&h), 8);
    act(&mut h, || probe.selected.set(30));
    assert_eq!(shapes(&h), 9, "the line stays although its passage is out of view");
}

#[test]
fn a_ribbon_follows_both_surfaces_and_ends_when_both_passages_are_out_of_view() {
    let (mut h, probe) = mount();
    // The left or right edge, the top and the bottom of both ends, as drawn.
    let ends = |h: &UiHarness, key: &str| {
        h.surface.in_root_scope(|| {
            let side = |side| probe.links.ribbon_end(side, key);
            let path = ribbon_path(side(LinkSide::Start)?, side(LinkSide::End)?, 7.0)?;
            let [VectorPathCmd::MoveTo(x1, top), VectorPathCmd::CubicTo(.., x2, end_top), VectorPathCmd::LineTo(_, end_bottom), VectorPathCmd::CubicTo(.., bottom), VectorPathCmd::Close] = path[..] else {
                panic!("{path:?}")
            };
            Some([(x1, top, bottom), (x2, end_top, end_bottom)])
        })
    };
    // p2 covers 160 to 240 on the start side and 100 to 150 on the end side, which begins after the gutter.
    assert_eq!(ends(&h, "p2"), Some([(300.0, 160.0, 240.0), (346.0, 100.0, 150.0)]));
    h.scroll("start", 200.0);
    settle(&mut h);
    assert_eq!(ends(&h, "p2"), Some([(300.0, 0.0, 40.0), (346.0, 100.0, 150.0)]), "cut off at the edge");
    h.scroll("start", 400.0);
    settle(&mut h);
    assert_eq!(ends(&h, "p2"), Some([(300.0, 0.0, 7.0), (346.0, 100.0, 150.0)]), "a stub");
    h.scroll("end", 400.0);
    settle(&mut h);
    assert_eq!(ends(&h, "p2"), None, "nothing to point at");
    assert_eq!(ends(&h, "no such passage"), None);
}

#[test]
fn nothing_is_connected_with_a_passage_or_a_surface_that_is_not_displayed() {
    for hidden in ["end-2", "end"] {
        let (mut h, probe) = mount();
        let ends = |h: &UiHarness| {
            h.surface.in_root_scope(|| (probe.links.ribbon_end(LinkSide::End, "p2"), probe.links.attachment(LinkSide::End, "p2")))
        };
        let before = ends(&h);
        assert!(before.0.is_some() && before.1.is_some());
        act(&mut h, || probe.hidden.set(hidden));
        assert_eq!(ends(&h), (None, None), "{hidden} is hidden");
        act(&mut h, || probe.hidden.set(""));
        assert_eq!(ends(&h), before, "{hidden} is back");
    }
}

/// The links, the part of a node they mark, and whether the last node is there.
type Marked = (PassageLinks, LocalSignal<Option<PassageBox>>, LocalSignal<bool>);

#[test]
fn a_part_of_a_node_and_a_passage_over_several_nodes() {
    let slot: Rc<std::cell::OnceCell<Marked>> = Rc::default();
    let filled = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        let links = use_passage_links();
        let part = LocalSignal::new(None::<PassageBox>);
        let last = LocalSignal::new(true);
        let _ = filled.set((links, part, last));
        let block = |height: f32| Node::new().style(TypedStyle::new().width_pct(100.0).height_px(height).flex_shrink(0.0));
        let content = Node::new()
            .style(TypedStyle::new().flex_col().width_pct(100.0).flex_shrink(0.0))
            .child(links.passage(LinkSide::Start, "wide", block(100.0)))
            .child(links.passage_part(LinkSide::Start, "part", block(200.0), part.read_only()))
            .child(nativeview_view::Show::new(move || last.get(), move || links.passage(LinkSide::Start, "wide", block(50.0))));
        links.surface(
            LinkSide::Start,
            Node::new().style(TypedStyle::new().flex_col().width_px(300.0).height_px(600.0)).child(links.content(LinkSide::Start, content)),
        )
    });
    settle(&mut h);
    let (links, part, last) = *slot.get().expect("mounted");
    let y = |h: &UiHarness, key: &str| h.surface.in_root_scope(|| links.attachment(LinkSide::Start, key)).map(|a| a.y);

    assert_eq!(y(&h, "part"), None, "no place yet");
    act(&mut h, || part.set(Some(PassageBox { top: 40.0, height: 20.0 })));
    assert_eq!(y(&h, "part"), Some(100.0 + 40.0 + 10.0));
    act(&mut h, || part.set(None));
    assert_eq!(y(&h, "part"), None, "the words are gone");

    // From the top of the first block to the bottom of the last: 350 px, attached beside its first lines.
    assert_eq!(y(&h, "wide"), Some(30.0));
    act(&mut h, || last.set(false));
    assert_eq!(y(&h, "wide"), Some(30.0), "one binding ends, the other stays");
}
