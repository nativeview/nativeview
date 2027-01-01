//! `AnchoredMargin` with real layout: notes level with blocks and with words, the active note, the margin that rests at the
//! top, the list on narrow screens, and the page from the server.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_engine::{LayoutRect, StoreBackend};
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::Display;
use nativeview_ui::components::passage_links::{LinkSide, PassageBox, PassageLinks, use_passage_links};
use nativeview_ui::components::reading::{AnchoredMargin, AnchoredMarginEntry, MarginListRule};
use nativeview_ui::AttributedText;
use nativeview_view::{AnyView, Node, ReactiveSurface, Text, View, IntoTextProp};

use crate::common::UiHarness;

#[derive(Clone, Copy)]
struct Page {
    links: PassageLinks,
    active: LocalSignal<Option<String>>,
    rest_at_top: LocalSignal<bool>,
    /// Some words inside of the fourth block.
    part: LocalSignal<Option<PassageBox>>,
    note_height: LocalSignal<f32>,
    /// How much higher the active note is.
    active_grows: LocalSignal<f32>,
    /// What stands above the first block.
    heading: LocalSignal<f32>,
    /// What stands above the text and the margin.
    above: LocalSignal<f32>,
    block_height: LocalSignal<f32>,
    /// Without one, the text is as high as its content and does not scroll.
    text_height: LocalSignal<Option<f32>>,
}

/// Thirty blocks of 100 below a heading of 50, and a note of 40 for each of `keys`.
fn page(keys: &'static [&'static str], rule: MarginListRule, out: Rc<std::cell::OnceCell<Page>>) -> impl View {
    let page = Page {
        links: use_passage_links(),
        active: LocalSignal::new(None),
        rest_at_top: LocalSignal::new(false),
        part: LocalSignal::new(None),
        note_height: LocalSignal::new(40.0),
        active_grows: LocalSignal::new(0.0),
        heading: LocalSignal::new(50.0),
        above: LocalSignal::new(0.0),
        block_height: LocalSignal::new(100.0),
        text_height: LocalSignal::new(Some(600.0)),
    };
    let _ = out.set(page);
    let links = page.links;
    let block = |height: LocalSignal<f32>| {
        Node::new().style(move || TypedStyle::new().width_pct(100.0).height_px(height.get()).flex_shrink(0.0))
    };
    let mut text = Node::new().style(TypedStyle::col().flex_1()).child(block(page.heading));
    for i in 0..30 {
        let row = links.passage(LinkSide::Start, format!("b{i}"), block(page.block_height).test_id(format!("b{i}")));
        text = text.child(if i == 3 { links.passage_part(LinkSide::Start, "words", row, page.part.read_only()) } else { row });
    }
    let entries: Vec<_> = keys
        .iter()
        .enumerate()
        .map(|(i, key)| {
            AnchoredMarginEntry::new(format!("n{i}"), *key, move |on| {
                let more = move || if on { page.active_grows.get() } else { 0.0 };
                AnyView::new(Node::new().style(move || TypedStyle::new().height_px(page.note_height.get() + more())))
            })
        })
        .collect();
    let margin = AnchoredMargin::builder()
        .links(links)
        .entries(entries)
        .active(move || page.active.get())
        .rest_at_top(move || page.rest_at_top.get())
        .list_when(rule)
        .width_px(200.0)
        .test_id("margin")
        .build();
    let row = Node::new().style(TypedStyle::row().width_pct(100.0)).child(text).child(margin);
    let all = Node::new().test_id("content").style(TypedStyle::col().width_pct(100.0)).child(block(page.above)).child(row);
    links.surface(
        LinkSide::Start,
        Node::new()
            .test_id("text")
            .style(move || {
                let style = TypedStyle::col().width_px(800.0).flex_shrink(0.0);
                page.text_height.get().map_or(style.clone(), |height| style.height_px(height))
            })
            .child(links.content(LinkSide::Start, all)),
    )
}

/// A text with some words in it.
fn paragraph<M>(before: impl IntoTextProp<M>, words: impl View + 'static) -> Node {
    Node::new().child(AttributedText::builder().children(AnyView::new((Text(before), words))).build())
}

fn never() -> MarginListRule {
    MarginListRule::Media(MediaQuery::max_width(1))
}

fn mount(keys: &'static [&'static str], rule: MarginListRule) -> (UiHarness, Page) {
    let slot: Rc<std::cell::OnceCell<Page>> = Rc::default();
    let filled = Rc::clone(&slot);
    let mut h = UiHarness::new(move || page(keys, rule, filled));
    settle(&mut h);
    (h, *slot.get().expect("mounted"))
}

fn settle(h: &mut UiHarness) {
    for _ in 0..4 {
        h.render();
        let mut batch = EventBatchBuf::new();
        h.backend.drain_events(&mut batch);
        h.dispatch_events(batch.as_validated());
    }
    h.render();
}

fn act(h: &mut UiHarness, f: impl FnOnce()) {
    h.surface.in_root_scope(f);
    settle(h);
}

fn scroll_to(h: &mut UiHarness, y: f32) {
    let text = h.find("text");
    h.backend.set_scroll_offset(text, 0.0, y);
    h.scroll("text", y);
    settle(h);
}

fn rect(h: &UiHarness, id: &str) -> LayoutRect {
    h.backend.layout_of(h.find(id)).expect("laid out")
}

fn tops(h: &UiHarness, count: usize) -> Vec<f32> {
    (0..count).map(|i| rect(h, &format!("margin-item-n{i}")).y).collect()
}

#[test]
fn notes_stand_level_with_their_passages_in_the_first_frame() {
    let slot = Rc::default();
    let mut h = UiHarness::new(move || page(&["b0", "b1", "b1", "", "b9"], never(), slot));
    let first = tops(&h, 5);
    assert_eq!(first, [50.0, 150.0, 198.0, 246.0, 950.0]);
    settle(&mut h);
    assert_eq!(tops(&h, 5), first, "measuring moves nothing");
    let (text, note) = (rect(&h, "b0"), rect(&h, "margin-item-n0"));
    assert_eq!((note.x, note.width), (text.x + text.width, 200.0));
}

#[test]
fn a_note_stands_level_with_words_inside_of_a_block() {
    let (mut h, page) = mount(&["words"], never());
    act(&mut h, || page.part.set(Some(PassageBox { top: 60.0, height: 20.0 })));
    assert_eq!(tops(&h, 1), [50.0 + 300.0 + 60.0]);
    act(&mut h, || page.part.set(Some(PassageBox { top: 20.0, height: 20.0 })));
    assert_eq!(tops(&h, 1), [50.0 + 300.0 + 20.0], "the words moved");
}

#[test]
fn a_note_stands_level_with_words_of_a_running_text() {
    let mut h = UiHarness::new(|| {
        let links = use_passage_links();
        let words = links.passage(LinkSide::Start, "words", Text("some words").test_id("words"));
        let text = Node::new().style(TypedStyle::col().width_px(120.0)).child(
            paragraph("A long first part that takes several lines before the words come, then ", words).test_id("text"),
        );
        let note = AnchoredMarginEntry::new("n0", "words", |_| AnyView::new(Text("note")));
        let margin = AnchoredMargin::builder().links(links).entries(vec![note]).list_when(never()).test_id("margin").build();
        let row = Node::new().style(TypedStyle::row()).child(text).child(margin);
        links.surface(LinkSide::Start, Node::new().style(TypedStyle::col().height_px(600.0)).child(links.content(LinkSide::Start, row)))
    });
    settle(&mut h);
    let (text, note) = (rect(&h, "text"), rect(&h, "margin-item-n0"));
    let line = h.backend.scene().visual_rect_of(h.surface.store(), h.find("words")).expect("the words stand somewhere");
    assert!(line.y > text.y, "not in the first line");
    assert_eq!(note.y, line.y);
}

#[test]
fn a_note_follows_words_that_move_inside_of_a_paragraph_of_the_same_size() {
    let slot: Rc<std::cell::OnceCell<(PassageLinks, LocalSignal<String>)>> = Rc::default();
    let filled = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        let links = use_passage_links();
        let before = LocalSignal::new(String::from("short "));
        let _ = filled.set((links, before));
        let words = links.passage(LinkSide::Start, "words", Text("words").test_id("words"));
        let text = paragraph(before, words).style(TypedStyle::new().width_px(120.0).height_px(200.0));
        links.surface(LinkSide::Start, Node::new().style(TypedStyle::col().height_px(600.0)).child(links.content(LinkSide::Start, Node::new().child(text))))
    });
    settle(&mut h);
    let (links, before) = *slot.get().expect("mounted");
    let y = |h: &UiHarness| h.surface.in_root_scope(|| links.attachment(LinkSide::Start, "words")).expect("laid out").y;
    let first = y(&h);
    act(&mut h, || before.set("much more text than there was, which takes several lines ".into()));
    assert!(y(&h) > first, "the paragraph kept its box, the words did not keep their line");
}

#[test]
fn the_active_note_is_level_with_its_passage_and_comes_back_afterwards() {
    let (mut h, page) = mount(&["b1", "b1", "b1", "b2"], never());
    let before = tops(&h, 4);
    assert_eq!(before, [150.0, 198.0, 246.0, 294.0]);
    act(&mut h, || page.active.set(Some("b2".into())));
    assert_eq!(tops(&h, 4), [106.0, 154.0, 202.0, 250.0]);
    act(&mut h, || page.active.set(None));
    assert_eq!(tops(&h, 4), before);
}

thread_local! {
    /// The nodes whose style asks for a transition.
    static IN_TRANSITION: RefCell<HashSet<NodeId>> = RefCell::default();
}

/// Fills [`IN_TRANSITION`] from now on.
fn use_transitions() {
    nativeview_style::register_motion_style_hook(
        |style, _, _, node| {
            IN_TRANSITION.with_borrow_mut(|nodes| if style.target.is_some() { nodes.insert(node) } else { nodes.remove(&node) });
        },
        |_, _, node| {
            IN_TRANSITION.with_borrow_mut(|nodes| nodes.remove(&node));
        },
    );
}

fn moves(h: &UiHarness) -> bool {
    IN_TRANSITION.with_borrow(|nodes| nodes.contains(&h.find("margin-item-n1")))
}

#[test]
fn notes_move_when_another_one_is_picked_and_jump_when_the_layout_changes() {
    use_transitions();
    let (mut h, page) = mount(&["b1", "b1", "b2"], never());
    assert!(!moves(&h), "the first placement");
    act(&mut h, || page.active.set(Some("b2".into())));
    assert!(moves(&h), "another one is picked");
    act(&mut h, || page.heading.set(90.0));
    assert!(!moves(&h), "the text moved, and its notes stay with it");
    act(&mut h, || page.active.set(None));
    assert!(moves(&h));
    act(&mut h, || page.note_height.set(44.0));
    assert!(!moves(&h), "a note grew");
}

#[test]
fn a_note_that_is_larger_while_it_is_active_moves_like_the_others() {
    use_transitions();
    let (mut h, page) = mount(&["b1", "b1", "b2", "b3"], never());
    act(&mut h, || page.active_grows.set(60.0));
    for key in ["b2", "b3", "b1"] {
        act(&mut h, || page.active.set(Some(key.into())));
        assert!(moves(&h), "{key} is picked");
    }
    act(&mut h, || page.active.set(None));
    assert!(moves(&h), "the last one got smaller");
    act(&mut h, || page.heading.set(90.0));
    assert!(!moves(&h));
}

#[test]
fn notes_of_hidden_words_and_of_a_hidden_block_stand_below_the_one_before() {
    let shown: Rc<std::cell::OnceCell<LocalSignal<bool>>> = Rc::default();
    let filled = Rc::clone(&shown);
    let mut h = UiHarness::new(move || {
        let links = use_passage_links();
        let is_shown = LocalSignal::new(true);
        let _ = filled.set(is_shown);
        let hides = move |height: f32| TypedStyle::new().height_px(height).display(if is_shown.get() { Display::Flex } else { Display::None });
        let block = |key: &'static str| links.passage(LinkSide::Start, key, Node::new());
        let words = links.passage(LinkSide::Start, "words", Text("words"));
        let text = Node::new().style(TypedStyle::col().width_px(200.0))
            .child(block("a").style(TypedStyle::new().height_px(200.0)))
            .child(block("b").style(move || hides(300.0)))
            .child(Node::new().style(move || hides(300.0)).child(paragraph("some ", words)))
            .child(block("c").style(TypedStyle::new().height_px(200.0)));
        let notes = ["a", "b", "words", "c"].iter().enumerate().map(|(i, key)| {
            AnchoredMarginEntry::new(format!("n{i}"), *key, |_| AnyView::new(Node::new().style(TypedStyle::new().height_px(150.0))))
        });
        let margin = AnchoredMargin::builder().links(links).entries(notes.collect::<Vec<_>>()).list_when(never()).test_id("margin").build();
        let row = Node::new().style(TypedStyle::row()).child(text).child(margin);
        links.surface(LinkSide::Start, Node::new().style(TypedStyle::col().height_px(600.0)).child(links.content(LinkSide::Start, row)))
    });
    settle(&mut h);
    assert_eq!(tops(&h, 4), [0.0, 200.0, 500.0, 800.0]);
    act(&mut h, || shown.get().expect("mounted").set(false));
    assert_eq!(tops(&h, 4), [0.0, 158.0, 316.0, 474.0]);
}

#[test]
fn a_margin_that_rests_in_a_text_without_a_height_of_its_own_does_not_make_it_longer() {
    let (mut h, page) = mount(&["b0", "b1"], never());
    act(&mut h, || page.text_height.set(None));
    let height = rect(&h, "text").height;
    act(&mut h, || page.rest_at_top.set(true));
    for _ in 0..5 {
        settle(&mut h);
    }
    assert_eq!(rect(&h, "text").height, height);
}

#[test]
fn a_margin_that_rests_never_makes_the_text_longer() {
    let content = |h: &UiHarness| rect(h, "content").height;
    for block_height in [0.0, 10.0, 18.0, 19.0, 20.0] {
        let (mut h, page) = mount(&["b0", "b0", "b0", "b0"], never());
        act(&mut h, || {
            page.block_height.set(block_height);
            page.note_height.set(200.0);
            page.rest_at_top.set(true);
        });
        for _ in 0..4 {
            assert_eq!(content(&h), 50.0 + 30.0 * block_height, "the text alone, with blocks of {block_height}");
            settle(&mut h);
        }
        assert_eq!(tops(&h, 4), [50.0, 258.0, 466.0, 674.0]);
        let margin = h.surface.store().children(h.find("margin"))[0];
        let rests = h.surface.store().children(margin)[0];
        assert_eq!(h.backend.layout_of(rests).expect("laid out").height, content(&h).clamp(600.0, 634.0), "down to the end of the surface or of the text");
        h.render();
        assert!(h.surface.last_changes().is_empty(), "it came to rest");
    }
}

#[test]
fn a_text_that_became_shorter_keeps_nothing_of_its_height() {
    let (mut h, page) = mount(&["b2", "b20"], never());
    act(&mut h, || page.rest_at_top.set(true));
    for block_height in [10.0, 100.0, 19.0, 10.0] {
        act(&mut h, || page.block_height.set(block_height));
        assert_eq!(rect(&h, "content").height, 50.0 + 30.0 * block_height);
    }
}

#[test]
fn the_first_note_rests_at_the_same_place_when_something_stands_above_the_text() {
    let (mut h, page) = mount(&["b0", "b20"], never());
    act(&mut h, || {
        page.above.set(120.0);
        page.rest_at_top.set(true);
    });
    let shown = |h: &UiHarness, id: &str| h.backend.scene().visual_rect_of(h.surface.store(), h.find(id)).expect("shown").y;
    for (scroll, top) in [(0.0, 170.0), (100.0, 70.0), (154.0, 16.0), (155.0, 16.0), (2_570.0, 16.0)] {
        scroll_to(&mut h, scroll);
        assert_eq!(shown(&h, "margin-item-n0"), top, "scrolled by {scroll}");
    }
    scroll_to(&mut h, 2_000.0);
    act(&mut h, || page.active.set(Some("b20".into())));
    assert_eq!(shown(&h, "margin-item-n1"), shown(&h, "b20"));
}

#[test]
fn a_note_that_grows_pushes_the_ones_below() {
    let (mut h, page) = mount(&["b0", "b1"], never());
    act(&mut h, || page.note_height.set(130.0));
    assert_eq!(tops(&h, 2), [50.0, 188.0]);
}

#[test]
fn the_first_note_rests_at_the_top_while_the_text_goes_on() {
    let (mut h, page) = mount(&["b0", "b1", "b20"], never());
    let places = tops(&h, 3);
    act(&mut h, || page.rest_at_top.set(true));
    assert_eq!(tops(&h, 3), places, "resting changes no place");
    let shown = |h: &UiHarness, id: &str| h.backend.scene().visual_rect_of(h.surface.store(), h.find(id)).expect("shown").y;
    for (scroll, top) in [(0.0, 50.0), (20.0, 30.0), (34.0, 16.0), (35.0, 16.0), (900.0, 16.0), (2_400.0, 16.0)] {
        scroll_to(&mut h, scroll);
        assert_eq!(shown(&h, "margin-item-n0"), top, "scrolled by {scroll}");
    }
    scroll_to(&mut h, 1_900.0);
    act(&mut h, || page.active.set(Some("b20".into())));
    assert_eq!(shown(&h, "margin-item-n2"), shown(&h, "b20"), "the active note comes level with its passage");
}

#[test]
fn on_a_narrow_screen_the_notes_are_a_list() {
    let (h, _) = mount(&["b9", "b1", ""], MarginListRule::Media(MediaQuery::max_width(900)));
    let margin = rect(&h, "margin").y;
    assert_eq!(tops(&h, 3), [margin, margin + 48.0, margin + 96.0], "in their order, one below the other");
}

#[test]
fn nothing_is_placed_anew_while_the_text_scrolls() {
    let (mut h, _) = mount(&["b0", "b1", "b9"], never());
    let places = tops(&h, 3);
    h.scroll("text", 500.0);
    h.render();
    assert!(h.surface.last_changes().is_empty(), "a scrolled text writes nothing");
    assert_eq!(tops(&h, 3), places);
}

#[test]
fn an_empty_margin_is_not_there() {
    let (h, _) = mount(&[], never());
    assert!(h.maybe_find("margin").is_none());
}

#[test]
fn the_page_from_the_server_places_the_notes_by_style_rules_and_hydrates() {
    let slot = Rc::default();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || page(&["b0", "b1"], MarginListRule::default(), slot));
    let mut web = WebBackend::new();
    surface.commit_to(FrameId(1), &mut web).expect("committed");
    let ssr = web.render_ssr(surface.store());
    let page = format!("{}{}", ssr.style_css, ssr.html);
    assert_eq!(page.matches("anchor-name:--nv-stack-").count(), 3, "a name for each note and for their column: {page}");
    assert_eq!(page.matches(" top,0px)),anchor(--nv-stack-").count(), 1, "the second one waits for the first");
    assert!(page.contains("@supports not ((anchor-name:--a) and (position-area:bottom center) and (anchor-scope:all))"), "a list without support: {page}");
    assert!(!page.contains("transition"), "the first placement does not move");
    assert!(page.contains("position:static"), "a list by a media rule");
    let mut hydrated = WebBackend::hydrate_from_ssr(&ssr);
    hydrated.commit(surface.store(), surface.last_changes()).expect("hydrated");
    assert!(hydrated.hydration_report().mismatches.is_empty());
}
