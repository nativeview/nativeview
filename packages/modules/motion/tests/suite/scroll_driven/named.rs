//! Tracks that follow a scroll container by its name, wherever it stands on the surface.

use nativeview_abi::{Key64, NvSceneView};
use nativeview_engine::TickPriority;
use nativeview_motion::{
    write_scroll_animations, write_scroll_name, DeclarativeMotionTickHook, Motion, ScrollAnimationSpec, ScrollAnimations,
    ScrollDrivenProperty, ScrollTimelineSource,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{Display, FlexDirection, Layout, Scroll, ScrollAxes, Transform};
use nv_runtime::SurfaceRuntime;

use crate::common::{CAbiRuntime, make_counting_runtime, read_prop, submit_delta};

const TEXT: Key64 = Key64::of("text");
const OTHER: Key64 = Key64::of("other");

fn follow(name: Key64) -> ScrollAnimationSpec {
    let source = ScrollTimelineSource::named(name, -100.0..900.0);
    ScrollAnimationSpec::from_to(ScrollDrivenProperty::TranslateY, source, 100.0, -900.0)
}

/// Two texts beside each other, and a node outside of both.
struct Page {
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
    rt: SurfaceRuntime,
    /// The same page through the C ABI, as the native hosts have it.
    abi: CAbiRuntime,
    now_ms: u64,
    texts: [NodeId; 2],
    follower: NodeId,
}

impl Page {
    fn new(write: impl FnOnce(&mut Transaction<'_>, [NodeId; 2], NodeId)) -> Self {
        let (mut rt, _) = make_counting_runtime();
        rt.add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new())).expect("hook");
        let abi = CAbiRuntime::with_viewport(400.0, 200.0);
        abi.install_motion();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(400.0)).height(Length::points(200.0)).flex_direction(FlexDirection::Row);
        // The follower comes first, before any container has a name.
        let follower = tx.create();
        tx.edit::<Layout>(follower).width(Length::points(100.0)).height(Length::points(100.0));
        let texts = [(); 2].map(|()| {
            let scroller = tx.create();
            tx.edit::<Layout>(scroller).width(Length::points(100.0)).height(Length::points(200.0)).flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
            let text = tx.create();
            tx.edit::<Layout>(text).width(Length::points(100.0)).height(Length::points(1_000.0)).flex_shrink(0.0);
            tx.set_children(scroller, &[text]);
            scroller
        });
        tx.set_children(NodeId::ROOT, &[follower, texts[0], texts[1]]);
        write(&mut tx, texts, follower);
        tx.commit_into(&mut changes);
        let mut page = Self { store, changes, enc: WireEncoder::default(), buf: Vec::new(), rt, abi, now_ms: 0, texts, follower };
        page.submit();
        page
    }

    fn change(&mut self, write: impl FnOnce(&mut Transaction<'_>)) {
        self.changes = ChangeSet::default();
        let mut tx = self.store.tx();
        write(&mut tx);
        tx.commit_into(&mut self.changes);
        self.submit();
    }

    fn submit(&mut self) {
        submit_delta(&self.store, &self.changes, &mut self.enc, &mut self.buf, &mut self.rt);
        self.abi.submit_packet(&self.buf);
    }

    fn scroll(&mut self, scroller: NodeId, by: f32) {
        self.rt.scroll_by(scroller, 0.0, by).expect("scroll");
        self.abi.scroll_by(scroller, 0.0, by);
        self.now_ms += 16;
        self.rt.tick_ex(0.016, self.now_ms).expect("tick");
        self.abi.tick_ex(0.016, self.now_ms);
    }

    fn shifts(&self) -> [f32; 2] {
        let read = |view: &NvSceneView| read_prop(view, self.follower, Transform::TRANSLATE_Y).unwrap_or(0.0);
        let guard = self.rt.acquire_scene().expect("scene");
        [read(guard.view()), self.abi.with_scene(read)]
    }

    #[track_caller]
    fn assert_shift(&self, want: f32, why: &str) {
        let shifts = self.shifts();
        assert!(shifts.iter().all(|shift| (shift - want).abs() < 0.01), "{why}: {shifts:?} instead of {want}");
    }
}

#[test]
fn a_node_outside_of_a_container_moves_with_it_by_exactly_what_it_scrolls() {
    let mut page = Page::new(|tx, texts, follower| {
        write_scroll_name(tx, texts[0], Some(TEXT));
        write_scroll_animations(tx, follower, &[follow(TEXT)]);
    });
    page.assert_shift(0.0, "nothing is scrolled");
    page.scroll(page.texts[0], 130.0);
    page.assert_shift(-130.0, "the text was scrolled");
    page.scroll(page.texts[1], 70.0);
    page.assert_shift(-130.0, "another text was scrolled");
}

#[test]
fn a_node_changes_to_another_container_and_takes_over_its_offset() {
    let mut page = Page::new(|tx, texts, follower| {
        write_scroll_name(tx, texts[0], Some(TEXT));
        write_scroll_name(tx, texts[1], Some(OTHER));
        write_scroll_animations(tx, follower, &[follow(TEXT)]);
    });
    let [text, other] = page.texts;
    page.scroll(text, 130.0);
    page.scroll(other, 40.0);
    let follower = page.follower;
    page.change(|tx| write_scroll_animations(tx, follower, &[follow(OTHER)]));
    page.assert_shift(-40.0, "it follows the other one");
    page.scroll(text, 10.0);
    page.assert_shift(-40.0, "the first one no longer counts");
    page.scroll(other, 10.0);
    page.assert_shift(-50.0, "the other one does");
}

#[test]
fn a_name_can_come_later_move_on_and_go() {
    let mut page = Page::new(|tx, _, follower| write_scroll_animations(tx, follower, &[follow(TEXT)]));
    let [text, other] = page.texts;
    page.scroll(text, 130.0);
    page.scroll(other, 40.0);
    page.assert_shift(0.0, "nobody has the name");
    page.change(|tx| write_scroll_name(tx, text, Some(TEXT)));
    page.assert_shift(-130.0, "the text got it");
    page.change(|tx| write_scroll_name(tx, other, Some(TEXT)));
    page.assert_shift(-40.0, "of two, the one that got it last counts");
    page.change(|tx| write_scroll_name(tx, other, None));
    page.assert_shift(-130.0, "the first one has it alone again");
    page.change(|tx| tx.remove(text));
    page.assert_shift(0.0, "the container is gone");
}

#[test]
fn without_a_container_that_is_shown_the_offset_is_0() {
    let source = ScrollTimelineSource::named(TEXT, -100.0..100.0);
    let track = ScrollAnimationSpec::from_to(ScrollDrivenProperty::TranslateY, source, 0.0, 80.0);
    let mut page = Page::new(|tx, _, follower| write_scroll_animations(tx, follower, &[track]));
    let text = page.texts[0];
    page.assert_shift(40.0, "nobody has the name");
    page.change(|tx| write_scroll_name(tx, text, Some(TEXT)));
    page.scroll(text, 50.0);
    page.assert_shift(60.0, "the text was scrolled");
    page.change(|tx| {
        tx.edit::<Layout>(text).display(Display::None);
    });
    page.assert_shift(40.0, "the text is hidden");
    page.change(|tx| tx.remove(text));
    page.assert_shift(40.0, "the text is gone");
}

#[test]
fn reduced_motion_ends_what_is_for_show_and_keeps_what_has_to_follow() {
    for (needed, want) in [(false, 0.0), (true, -130.0)] {
        let mut page = Page::new(|tx, texts, follower| {
            write_scroll_name(tx, texts[0], Some(TEXT));
            write_scroll_animations(tx, follower, &[follow(TEXT).reduced_motion_instant(!needed)]);
        });
        page.rt.set_reduced_motion(true).expect("preference");
        page.abi.set_reduced_motion(true);
        page.scroll(page.texts[0], 130.0);
        page.assert_shift(want, "reduced motion");
    }
}

#[test]
fn a_name_is_kept_in_the_words_and_only_where_it_belongs() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    let near = ScrollAnimationSpec::from_to(ScrollDrivenProperty::Opacity, ScrollTimelineSource::nearest_scroll(false), 0.0, 1.0);
    write_scroll_animations(&mut tx, node, &[follow(TEXT), near.clone()]);
    write_scroll_name(&mut tx, node, Some(OTHER));
    tx.commit_into(&mut ChangeSet::default());
    let row = store.row::<Motion>(node);
    assert_eq!(row.scroll_name(), OTHER.0);
    let sources: Vec<_> = store.resource::<ScrollAnimations>(row.scroll_animations()).expect("specs").iter().map(|spec| spec.timeline()).collect();
    assert_eq!(sources, [follow(TEXT).timeline, near.timeline]);

    let mut words = Vec::new();
    assert!(ScrollAnimations::new([follow(TEXT)]).write_words(&mut words));
    assert!(ScrollAnimations::validate(&words));
    // The header of the only track begins after the count.
    words[1 + 4] = 0;
    words[1 + 5] = 0;
    assert!(!ScrollAnimations::validate(&words), "a named timeline without a name");
    let mut words = Vec::new();
    assert!(ScrollAnimations::new([near.clone()]).write_words(&mut words));
    words[1 + 4] = 7;
    assert!(!ScrollAnimations::validate(&words), "a name on another timeline");

    let mut tx = store.tx();
    write_scroll_animations(&mut tx, node, &[]);
    write_scroll_name(&mut tx, node, None);
    tx.commit_into(&mut ChangeSet::default());
    assert!(store.try_row::<Motion>(node).is_none(), "nothing is left of the row");
}
