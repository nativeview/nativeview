use super::*;
use nativeview_abi::{InteractionEvent, ScrollEvent};
use nativeview_tables::tables::{Direction, Display, Interaction, Transform};

fn drain_scroll_ys(backend: &mut WebBackend, scroller: NodeId) -> Vec<f32> {
    drain_scrolls(backend, scroller).into_iter().map(|(y, _)| y).collect()
}

/// Every offset that was told, and whether the container still waits for content.
fn drain_scrolls(backend: &mut WebBackend, scroller: NodeId) -> Vec<(f32, bool)> {
    let mut batch = EventBatchBuf::new();
    backend.drain_events(&mut batch);
    batch
        .as_validated()
        .iter()
        .filter(|e| e.node() == scroller && e.scroll_event() == Some(ScrollEvent::Scroll))
        .map(|e| (e.y(), e.flags().contains(nativeview_abi::EventFlags::SCROLL_HELD)))
        .collect()
}

#[wasm_bindgen_test]
async fn scroll_ancestor_seeds_already_scrolled_offset_without_layout_events_and_delivers_programmatic_updates() {
    let container = make_mount_container("nv-wasm-lo-scroll-seed");
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut backend = WebBackend::mount_into(container.clone());
    // Plain scroll container with ZERO LayoutEvent subscriptions (proving seeding is gated on
    // `scroll_used()` independently of `layout_events_used()` / `LayoutObserver`).
    let scroller = {
        let mut tx = store.tx();
        let (sc, tall) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.set_children(sc, &[tall]);
        tx.edit::<Layout>(sc).width(Length::points(200.0)).height(Length::points(100.0));
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(tall).width(Length::points(180.0)).height(Length::points(400.0)).flex_shrink(0.0);
        tx.commit_into(&mut changes);
        sc
    };
    backend.commit(&store, &changes).expect("mount");
    assert!(!backend.has_layout_observer(), "zero layout listeners must keep LayoutObserver idle");
    wait_frames(2).await;

    let scroller_el = container
        .query_selector(&format!("[data-nv-id=\"{}\"]", scroller.raw()))
        .expect("query")
        .expect("scroller el");
    scroller_el.set_scroll_top(40);
    wait_frames(2).await;
    assert_eq!(scroller_el.scroll_top(), 40);

    // 1. Late ScrollEvent::Scroll subscription (ZERO Layout/Resize listeners) seeds y=40 once!
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroller).listeners(EventSet::one(ScrollEvent::Scroll));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("subscribe scroll");
    assert!(!backend.has_layout_observer(), "scroll-only subscription must not wake LayoutObserver");
    let seeded = drain_scroll_ys(&mut backend, scroller);
    assert_eq!(seeded.len(), 1, "expected 1 initial seed event, got {seeded:?}");
    assert!((seeded[0] - 40.0).abs() <= 1.0, "expected y=40, got {seeded:?}");

    // 2. Whoever asks for a place knows it already, unless the container cannot go there, or the app heard of another one
    // in the events that the request answers.
    for (seq, asked, at, is_told) in [
        (1, 110.0, 110, true),
        (2, 900.0, 300, true),
        (3, 900.0, 300, true),
        (4, 300.0, 300, false),
        (5, -20.0, 0, true),
        (6, -20.0, 0, true),
    ] {
        {
            let mut tx = store.tx();
            tx.edit::<Scroll>(scroller).requested_scroll_y(Some(asked)).requested_scroll_seq(seq);
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("programmatic scroll");
        assert_eq!(scroller_el.scroll_top(), at, "{asked}");
        let expected = if is_told { vec![(at as f32, false)] } else { vec![] };
        assert_eq!(drain_scrolls(&mut backend, scroller), expected, "{asked}");
        wait_frames(3).await;
        assert_eq!(drain_scrolls(&mut backend, scroller), [], "the browser's own event says nothing new: {asked}");
    }
    drop(backend);
    container.remove();
}

/// An app asks for a place while nobody sees the list. It goes there when its page is shown, as on every other host.
#[wasm_bindgen_test]
async fn a_scroll_request_waits_until_the_container_is_shown() {
    let mut page = Waiting::new("nv-wasm-lo-hidden-request", (180.0, 400.0), |tx, scroller| {
        tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical).requested_scroll_y(Some(40.0));
    });
    assert_eq!((page.at(), page.told()), ((0, 40), vec![(40.0, false)]));
    page.change(|tx, scroller, _| { tx.edit::<Layout>(scroller).display(Display::None); });
    page.change(|tx, scroller, _| {
        tx.edit::<Scroll>(scroller).requested_scroll_y(Some(110.0)).requested_scroll_seq(2).requested_scroll_held_seq(0);
    });
    wait_frames(2).await;
    assert_eq!(page.told(), [], "it is not there, so it has nothing to say");
    page.change(|tx, scroller, _| { tx.edit::<Layout>(scroller).display(Display::Flex); });
    assert_eq!((page.at(), page.told()), ((0, 110), vec![]));
    // It was one request. People go on from there.
    page.element().set_scroll_top(70);
    wait_frames(3).await;
    assert_eq!(page.told(), [(70.0, false)]);
    page.change(|tx, scroller, _| { tx.edit::<Visual>(scroller).opacity(0.5); });
    assert_eq!((page.at(), page.told()), ((0, 70), vec![]));
}

/// People leave a page, and its list is hidden. It keeps its place, and the app does not hear of another one.
#[wasm_bindgen_test]
async fn a_list_that_gets_hidden_says_nothing() {
    for is_measured in [false, true] {
        let mut page = Waiting::new("nv-wasm-lo-hidden-list", (180.0, 400.0), |tx, scroller| {
            tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical).requested_scroll_y(Some(40.0));
            if is_measured {
                tx.edit::<Layout>(scroller).listeners(EventSet::one(LayoutEvent::Layout));
            }
        });
        wait_frames(3).await;
        page.element().set_scroll_top(70);
        wait_frames(3).await;
        assert_eq!(page.told().last(), Some(&(70.0, false)), "measured: {is_measured}");
        // The event of this scroll comes when the list is gone already.
        page.element().set_scroll_top(75);
        page.change(|tx, scroller, _| { tx.edit::<Layout>(scroller).display(Display::None); });
        wait_frames(3).await;
        assert_eq!(page.told(), [], "measured: {is_measured}");
        page.change(|tx, scroller, _| { tx.edit::<Layout>(scroller).display(Display::Flex); });
        wait_frames(3).await;
        assert_eq!(page.at(), (0, 75), "measured: {is_measured}");
        let told = page.told();
        assert!(told.iter().all(|&(y, _)| y == 75.0), "measured: {is_measured}: {told:?}");
    }
}

#[wasm_bindgen_test]
async fn initial_subscribe_and_seek_in_one_commit_emits_once() {
    let container = make_mount_container("nv-wasm-lo-sub-and-seek");
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut backend = WebBackend::mount_into(container.clone());
    let scroller = {
        let mut tx = store.tx();
        let (sc, tall) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.set_children(sc, &[tall]);
        tx.edit::<Layout>(sc).width(Length::points(200.0)).height(Length::points(100.0));
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .listeners(EventSet::one(ScrollEvent::Scroll))
            .requested_scroll_y(Some(85.0))
            .requested_scroll_seq(1);
        tx.edit::<Layout>(tall).width(Length::points(180.0)).height(Length::points(400.0)).flex_shrink(0.0);
        tx.commit_into(&mut changes);
        sc
    };
    backend.commit(&store, &changes).expect("mount with initial subscribe + seek");
    let ys = drain_scroll_ys(&mut backend, scroller);
    assert_eq!(ys.len(), 1, "initial subscribe + seek in one commit must emit ONCE, got {ys:?}");
    assert!((ys[0] - 85.0).abs() <= 1.0, "expected committed y=85, got {ys:?}");
    wait_frames(3).await;
    assert!(drain_scroll_ys(&mut backend, scroller).is_empty(), "async DOM echo must stay suppressed");
    drop(backend);
    container.remove();
}

#[wasm_bindgen_test]
async fn held_scroll_request_emits_attained_offset_on_content_growth() {
    let container = make_mount_container("nv-wasm-lo-held-growth");
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut backend = WebBackend::mount_into(container.clone());
    let (scroller, content) = {
        let mut tx = store.tx();
        let (sc, body) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.set_children(sc, &[body]);
        tx.edit::<Layout>(sc).width(Length::points(200.0)).height(Length::points(100.0));
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .listeners(EventSet::one(ScrollEvent::Scroll))
            .requested_scroll_y(Some(180.0))
            .requested_scroll_seq(1)
            .requested_scroll_held_seq(1);
        tx.edit::<Layout>(body).width(Length::points(180.0)).height(Length::points(160.0)).flex_shrink(0.0);
        tx.commit_into(&mut changes);
        (sc, body)
    };
    backend.commit(&store, &changes).expect("mount clamped held scroll");
    let initial = drain_scrolls(&mut backend, scroller);
    assert_eq!(initial.len(), 1, "initial clamped held request must emit once: {initial:?}");
    assert!((initial[0].0 - 60.0).abs() <= 1.5 && initial[0].1, "clamped initial scroll should wait at ~60, got {initial:?}");

    // Grow content from 160px -> 400px: held request advances from 60 -> 180 and delivers y=180
    // while suppressing the browser's async DOM scroll echo.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(content).height(Length::points(400.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("grow content for held scroll");
    let grown = drain_scrolls(&mut backend, scroller);
    assert!(
        grown.iter().any(|&(y, is_held)| (y - 180.0).abs() <= 1.5 && !is_held),
        "held scroll progress after content growth must emit attained y=180, got {grown:?}"
    );
    wait_frames(3).await;
    assert!(drain_scroll_ys(&mut backend, scroller).is_empty(), "held progress echo must stay suppressed");
    drop(backend);
    container.remove();
}

/// A container of 200 × 100 whose request waits for content, in a page of its own.
struct Waiting {
    container: web_sys::Element,
    store: NodeStore,
    backend: WebBackend,
    scroller: NodeId,
    content: NodeId,
}

impl Waiting {
    fn new(id: &str, content: (f32, f32), ask: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId)) -> Self {
        let container = make_mount_container(id);
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let mut backend = WebBackend::mount_into(container.clone());
        let mut tx = store.tx();
        let (scroller, inside) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.set_children(scroller, &[inside]);
        tx.edit::<Layout>(scroller).width(Length::points(200.0)).height(Length::points(100.0));
        tx.edit::<Scroll>(scroller)
            .listeners(EventSet::one(ScrollEvent::Scroll))
            .requested_scroll_seq(1)
            .requested_scroll_held_seq(1);
        tx.edit::<Layout>(inside).width(Length::points(content.0)).height(Length::points(content.1)).flex_shrink(0.0);
        ask(&mut tx, scroller);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("mount");
        Self { container, store, backend, scroller, content: inside }
    }

    fn down(id: &str) -> Self {
        Self::new(id, (180.0, 160.0), |tx, scroller| {
            tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical).requested_scroll_y(Some(180.0));
        })
    }

    fn change(&mut self, edit: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId, NodeId)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        edit(&mut tx, self.scroller, self.content);
        tx.commit_into(&mut changes);
        self.backend.commit(&self.store, &changes).expect("commit");
    }

    fn fill(&mut self, width: f32, height: f32) {
        self.change(|tx, _, content| {
            tx.edit::<Layout>(content).width(Length::points(width)).height(Length::points(height));
        });
    }

    fn element(&self) -> web_sys::Element {
        self.container
            .query_selector(&format!("[data-nv-id=\"{}\"]", self.scroller.raw()))
            .expect("query")
            .expect("scroller")
    }

    /// Where it is.
    fn at(&self) -> (i32, i32) {
        let el = self.element();
        (el.scroll_left(), el.scroll_top())
    }

    fn told(&mut self) -> Vec<(f32, bool)> {
        drain_scrolls(&mut self.backend, self.scroller)
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.container.remove();
    }
}

/// The app does not want to go there any more, so the content that comes later scrolls nothing.
#[wasm_bindgen_test]
async fn a_held_scroll_request_that_is_let_go_stays_where_it_is() {
    type Edit = fn(&mut nativeview_store::Transaction<'_>, NodeId, NodeId);
    let ways: [(&str, Edit, i32); 4] = [
        ("not held", |tx, scroller, _| { tx.edit::<Scroll>(scroller).requested_scroll_held_seq(0); }, 60),
        ("no request", |tx, scroller, _| { tx.edit::<Scroll>(scroller).requested_scroll_seq(0); }, 60),
        ("another place", |tx, scroller, _| {
            tx.edit::<Scroll>(scroller).requested_scroll_y(Some(20.0)).requested_scroll_seq(2);
        }, 20),
        ("another place it cannot reach", |tx, scroller, _| {
            tx.edit::<Scroll>(scroller).requested_scroll_y(Some(90.0)).requested_scroll_seq(2);
        }, 60),
    ];
    for (name, let_go, stays_at) in ways {
        let mut page = Waiting::down("nv-wasm-lo-held-let-go");
        assert_eq!(page.at(), (0, 60), "{name}");
        page.change(let_go);
        wait_frames(3).await;
        let _ = page.told();
        page.fill(180.0, 400.0);
        wait_frames(3).await;
        assert_eq!(page.at(), (0, stays_at), "{name}");
        assert_eq!(page.told(), [], "{name}: nothing scrolls");
    }
}

/// People who scroll are not pulled away by content that comes later, not even when they are back where it waited.
#[wasm_bindgen_test]
async fn a_held_scroll_request_ends_when_people_scroll() {
    let mut page = Waiting::down("nv-wasm-lo-held-user");
    assert_eq!(page.told(), [(60.0, true)]);
    wait_frames(3).await;
    for y in [20, 60] {
        page.element().set_scroll_top(y);
        wait_frames(3).await;
        assert_eq!(page.told(), [(y as f32, false)], "it waits for nothing any more");
    }
    page.fill(180.0, 400.0);
    wait_frames(3).await;
    assert_eq!(page.at(), (0, 60));
    assert_eq!(page.told(), []);
}

/// From right to left, offsets are below 0. Content that shrinks pulls them back, and nobody did that.
#[wasm_bindgen_test]
async fn a_held_scroll_request_waits_while_content_shrinks_in_both_directions() {
    for (direction, sign) in [(Direction::Ltr, 1), (Direction::Rtl, -1)] {
        let mut page = Waiting::new("nv-wasm-lo-held-shrink", (400.0, 80.0), |tx, scroller| {
            tx.edit::<Layout>(scroller).direction(direction);
            tx.edit::<Scroll>(scroller).axes(ScrollAxes::Horizontal).requested_scroll_x(Some(300.0 * sign as f32));
        });
        assert_eq!(page.at(), (200 * sign, 0), "{direction:?}: as far as it goes");
        for (width, reached, is_waiting) in [(300.0, 100, true), (450.0, 250, true), (600.0, 300, false)] {
            wait_frames(3).await;
            let _ = page.told();
            page.fill(width, 80.0);
            assert_eq!(page.at(), (reached * sign, 0), "{direction:?}, {width} wide");
            let told = page.told();
            assert!(told.iter().all(|&(_, is_held)| is_held == is_waiting), "{direction:?}, {width} wide: {told:?}");
        }
        // It got there: what comes now moves nothing.
        page.fill(900.0, 80.0);
        assert_eq!(page.at(), (300 * sign, 0));
    }
}

/// Nothing ever scrolls along an axis that does not scroll, so there is nothing to wait for.
#[wasm_bindgen_test]
async fn a_held_scroll_request_does_not_wait_for_an_axis_that_does_not_scroll() {
    let mut page = Waiting::new("nv-wasm-lo-held-axis", (180.0, 400.0), |tx, scroller| {
        tx.edit::<Scroll>(scroller)
            .axes(ScrollAxes::Vertical)
            .requested_scroll_x(Some(50.0))
            .requested_scroll_y(Some(180.0));
    });
    assert_eq!(page.at(), (0, 180));
    assert_eq!(page.told(), [(180.0, false)]);
}

#[wasm_bindgen_test]
async fn held_scroll_browser_growth_reentrant_on_event_commit_does_not_panic() {
    use std::cell::RefCell;

    let container = make_mount_container("nv-wasm-lo-held-reentrant");
    let store = Rc::new(RefCell::new(NodeStore::new()));
    let backend = Rc::new(RefCell::new(WebBackend::mount_into(container.clone())));
    let mut changes = ChangeSet::default();
    let (scroller, content) = {
        let mut st = store.borrow_mut();
        let mut tx = st.tx();
        let (sc, body) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.set_children(sc, &[body]);
        tx.edit::<Layout>(sc).width(Length::points(200.0)).height(Length::points(100.0));
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .listeners(EventSet::one(ScrollEvent::Scroll))
            .requested_scroll_y(Some(180.0))
            .requested_scroll_seq(1)
            .requested_scroll_held_seq(1);
        tx.edit::<Layout>(body).width(Length::points(180.0)).height(Length::points(160.0)).flex_shrink(0.0);
        tx.commit_into(&mut changes);
        (sc, body)
    };
    backend.borrow_mut().commit(&store.borrow(), &changes).expect("mount held");
    let _ = drain_scroll_ys(&mut backend.borrow_mut(), scroller);
    wait_frames(2).await;
    let _ = drain_scroll_ys(&mut backend.borrow_mut(), scroller);

    // Synchronous `set_on_event` callback drains events AND commits a real store mutation
    // (re-entering `WebBackend::commit` -> `HeldScrolls::follow_commit`!). Mutate `scroller`
    // (not `content`) so re-syncing `content` does not overwrite its DOM-driven `height: 400px`.
    let attained = Rc::new(Cell::new(-1.0f32));
    let committed_reentrant = Rc::new(Cell::new(false));
    let (bk_cb, st_cb, att_cb, com_cb) = (
        Rc::clone(&backend), Rc::clone(&store), Rc::clone(&attained), Rc::clone(&committed_reentrant),
    );
    backend.borrow_mut().set_on_event(move || {
        let ys = drain_scroll_ys(&mut bk_cb.borrow_mut(), scroller);
        if let Some(&y) = ys.last() {
            att_cb.set(y);
            if !com_cb.get() {
                let mut ch = ChangeSet::default();
                {
                    let mut st = st_cb.borrow_mut();
                    let mut tx = st.tx();
                    tx.edit::<Visual>(scroller).opacity(0.75);
                    tx.commit_into(&mut ch);
                }
                bk_cb.borrow_mut().commit(&st_cb.borrow(), &ch).expect("reentrant commit");
                com_cb.set(true);
            }
        }
    });

    // Browser-driven content growth outside Rust commit fires `GrowthObserver`'s `ResizeObserver`.
    let content_el = container
        .query_selector(&format!("[data-nv-id=\"{}\"]", content.raw()))
        .expect("query")
        .expect("content el");
    content_el
        .dyn_ref::<web_sys::HtmlElement>()
        .expect("html el")
        .style()
        .set_property("height", "400px")
        .expect("grow via DOM");
    wait_frames(3).await;

    assert!(committed_reentrant.get(), "synchronous re-entrant commit inside on_event must succeed");
    assert!((attained.get() - 180.0).abs() <= 1.5, "expected browser-growth attained y=180, got {}", attained.get());
    assert!(drain_scroll_ys(&mut backend.borrow_mut(), scroller).is_empty(), "async DOM echo must stay suppressed");
    drop(backend);
    container.remove();
}

#[wasm_bindgen_test]
async fn non_origin_mount_transformed_node_reports_pre_transform_layout_and_surface_pointer_coords() {
    let container = make_mount_container("nv-wasm-lo-non-origin-tf");
    let _ = container.set_attribute("style", "position:relative;margin-left:30px;margin-top:50px;");
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut backend = WebBackend::mount_into(container.clone());
    let (scroller, inner) = {
        let mut tx = store.tx();
        let (sc, spacer, box_id, tail) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.set_children(sc, &[spacer, box_id, tail]);
        tx.edit::<Layout>(sc).width(Length::points(360.0)).height(Length::points(180.0));
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(spacer).width(Length::points(360.0)).height(Length::points(40.0)).flex_shrink(0.0);
        tx.edit::<Layout>(box_id)
            .width(Length::points(200.0)).height(Length::points(100.0)).flex_shrink(0.0)
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<Layout>(tail).width(Length::points(360.0)).height(Length::points(240.0)).flex_shrink(0.0);
        tx.edit::<Transform>(box_id).translate_x(40.0).translate_y(20.0).scale_x(1.2).scale_y(1.2);
        tx.edit::<Interaction>(box_id).listeners(EventSet::one(InteractionEvent::PointerDown));
        tx.commit_into(&mut changes);
        (sc, box_id)
    };
    backend.commit(&store, &changes).expect("mount transformed");
    wait_frames(3).await;
    let scroller_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", scroller.raw())).expect("q").expect("sc");
    scroller_el.set_scroll_top(40);
    wait_frames(2).await;
    assert_eq!(scroller_el.scroll_top(), 40);

    let layout_evs = drain_layout_events(&mut backend);
    let (_, lx, ly, lw, lh) = layout_evs.iter().rev().find(|e| e.0 == inner).copied().expect("inner layout");
    assert!((lx - 0.0).abs() <= 1.0 && (ly - 40.0).abs() <= 1.0, "Layout must report pre-transform/pre-scroll (0,40), got ({lx},{ly})");
    assert!((lw - 200.0).abs() <= 1.0 && (lh - 100.0).abs() <= 1.0, "border-box size must stay (200,100), got ({lw},{lh})");

    // Dispatch a browser PointerEvent at visual transformed point (mount_origin + (252.8, 118.0)):
    // backend must normalize coordinates into mount-root surface space (~252.8, ~118.0).
    let root_rect = container.get_bounding_client_rect();
    let inner_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", inner.raw())).expect("q").expect("in");
    let dispatch = js_sys::Function::new_with_args(
        "el,cx,cy",
        "el.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true,pointerId:1,pointerType:'mouse',isPrimary:true,button:0,buttons:1,clientX:cx,clientY:cy}));",
    );
    let _ = dispatch.call3(
        &wasm_bindgen::JsValue::UNDEFINED,
        inner_el.as_ref(),
        &wasm_bindgen::JsValue::from_f64((root_rect.left() + 252.8).round()),
        &wasm_bindgen::JsValue::from_f64((root_rect.top() + 118.0).round()),
    );
    let mut ptr_batch = EventBatchBuf::new();
    backend.drain_events(&mut ptr_batch);
    let ev = ptr_batch.as_validated().iter().find(|e| e.interaction() == Some(InteractionEvent::PointerDown)).expect("pointerdown");
    assert!((ev.x() - 252.8).abs() <= 1.5 && (ev.y() - 118.0).abs() <= 1.5, "Web pointer must be mount-root surface space ~(252.8,118), got ({},{})", ev.x(), ev.y());
    drop(backend);
    container.remove();
}

/// An event says where the container was when it was queued. If the app asks for another place while it hears that, it also
/// hears where the container went, once.
#[wasm_bindgen_test]
async fn the_last_place_an_app_hears_of_is_where_the_container_is() {
    let ask = |page: &mut Waiting, y: f32| {
        page.change(|tx, scroller, _| {
            let seq = tx.store().try_row::<Scroll>(scroller).map_or(0, |row| row.requested_scroll_seq()) + 1;
            tx.edit::<Scroll>(scroller).requested_scroll_y(Some(y)).requested_scroll_seq(seq);
        });
    };
    let mut page = Waiting::new("nv-wasm-lo-last-place", (180.0, 400.0), |tx, scroller| {
        tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical).requested_scroll_y(Some(40.0));
        tx.edit::<Layout>(scroller).listeners(EventSet::one(LayoutEvent::Layout));
    });
    wait_frames(3).await;
    let _ = page.told();
    let _ = page.told();

    // It gets another size, and the app asks when it hears of that.
    page.change(|tx, scroller, _| { tx.edit::<Layout>(scroller).width(Length::points(190.0)); });
    wait_frames(3).await;
    assert_eq!(page.told(), [(40.0, false)]);
    ask(&mut page, 110.0);
    assert_eq!((page.at().1, page.told()), (110, vec![(110.0, false)]));
    // What answers a request is no reason to answer the next one: two containers that follow each other come to rest.
    ask(&mut page, 90.0);
    wait_frames(3).await;
    assert_eq!((page.at().1, page.told()), (90, vec![]));

    // But among other events an answer can be out of date too: the handler of another node asks for one more place.
    page.change(|tx, scroller, content| {
        tx.edit::<Layout>(scroller).width(Length::points(185.0));
        tx.edit::<Layout>(content).listeners(EventSet::one(LayoutEvent::Layout));
    });
    wait_frames(3).await;
    assert_eq!(page.told(), [(90.0, false)]);
    page.change(|tx, scroller, content| {
        tx.edit::<Layout>(content).height(Length::points(420.0));
        tx.edit::<Scroll>(scroller).requested_scroll_y(Some(100.0)).requested_scroll_seq(50);
    });
    wait_frames(3).await;
    assert_eq!(page.told(), [(100.0, false)]);
    ask(&mut page, 95.0);
    assert_eq!((page.at().1, page.told()), (95, vec![(95.0, false)]));
    let _ = page.told();

    // People scroll, and the app asks in `on_scroll`: for another place, and for the one where it is.
    for (people, asked, answer) in [(70, 30.0, vec![(30.0, false)]), (80, 80.0, vec![])] {
        page.element().set_scroll_top(people);
        wait_frames(3).await;
        assert_eq!(page.told(), [(people as f32, false)]);
        ask(&mut page, asked);
        wait_frames(3).await;
        assert_eq!((page.at().1 as f32, page.told()), (asked, answer));
    }

    // Two requests go out before the app hears of anything.
    page.element().set_scroll_top(60);
    wait_frames(3).await;
    ask(&mut page, 20.0);
    ask(&mut page, 50.0);
    assert_eq!(page.told().last(), Some(&(50.0, false)));
    // What the app has heard of is over with the next events, also if there are none.
    let _ = page.told();
    ask(&mut page, 10.0);
    assert_eq!((page.at().1, page.told()), (10, vec![]));
}

/// Two batches would render twice. And on a busy page the second one comes long after the scroll is over.
#[wasm_bindgen_test]
async fn where_a_scroll_goes_next_comes_together_with_where_it_is() {
    use std::cell::RefCell;

    let container = make_mount_container("nv-wasm-lo-prepare-order");
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let backend = Rc::new(RefCell::new(WebBackend::mount_into(container.clone())));
    let heard = Rc::new(RefCell::new(Vec::new()));
    let (host, batches) = (Rc::downgrade(&backend), Rc::clone(&heard));
    backend.borrow_mut().set_on_event(move || {
        let mut batch = EventBatchBuf::new();
        host.upgrade().expect("backend").borrow_mut().drain_events(&mut batch);
        batches.borrow_mut().push(batch.as_validated().iter().filter_map(|ev| ev.scroll_event()).collect::<Vec<_>>());
    });
    let mut scroller = |listeners: EventSet<ScrollEvent>| {
        let mut tx = store.tx();
        let (scroller, content) = (tx.create(), tx.create());
        tx.append_child(NodeId::ROOT, scroller);
        tx.set_children(scroller, &[content]);
        tx.edit::<Layout>(scroller).width(Length::points(200.0)).height(Length::points(100.0));
        tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical).listeners(listeners);
        tx.edit::<Layout>(content).width(Length::points(180.0)).height(Length::points(900.0)).flex_shrink(0.0);
        tx.commit_into(&mut changes);
        backend.borrow_mut().commit(&store, &changes).expect("mounted");
        scroller
    };
    // Somebody else listens already when the first list comes.
    scroller(EventSet::one(ScrollEvent::Scroll));
    let list = scroller(ScrollEvent::Scroll | ScrollEvent::Prepare);
    wait_frames(3).await;
    backend.borrow_mut().drain_events(&mut EventBatchBuf::new());
    heard.borrow_mut().clear();
    let el = container.query_selector(&format!("[data-nv-id=\"{}\"]", list.raw())).expect("query").expect("list");
    el.set_scroll_top(300);
    wait_frames(3).await;
    assert_eq!(heard.borrow().as_slice(), [[ScrollEvent::Prepare, ScrollEvent::Scroll]]);
    container.remove();
}
