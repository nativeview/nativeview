//! Real pages whose app answers a layout with a scroll request: the last place that `on_scroll` tells is where the container is.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-backend-web-runtime --target wasm32-unknown-unknown --test wasm_scroll_places`

#![cfg(target_arch = "wasm32")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_backend_web_runtime::{WebSurfaceController, mount_reactive_app_with};
use nativeview_reactive::{LocalSignal, create_effect};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::ScrollAxes;
use nativeview_ui::components::passage_links::{Attachment, LinkSide, use_passage_links};
use nativeview_view::{Node, ScrollProps, Text, View, scroll_to, table_effect};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct Page {
    root: web_sys::Element,
    controller: Option<WebSurfaceController>,
}

impl Page {
    async fn open<V: View + 'static>(id: &str, view: impl FnOnce() -> V + 'static) -> Self {
        nativeview_tables::tables::register_core_tables();
        let document = web_sys::window().expect("browser").document().expect("browser");
        let root = document.create_element("div").expect("browser");
        root.set_id(id);
        document.body().expect("browser").append_child(&root).expect("browser");
        let controller = Some(mount_reactive_app_with(view, id, |_| {}).expect("mount"));
        rest().await;
        Self { root, controller }
    }

    fn element(&self, test_id: &str) -> web_sys::Element {
        self.root.query_selector(&format!("[data-testid=\"{test_id}\"]")).expect("browser").expect(test_id)
    }

    async fn press(&self, test_id: &str) {
        self.element(test_id).unchecked_into::<web_sys::HtmlElement>().click();
        rest().await;
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        if let Some(controller) = self.controller.take() {
            controller.unmount();
        }
        self.root.remove();
    }
}

/// Long enough for the observers, what the app answers, and the events of that.
async fn rest() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = web_sys::window().expect("browser").set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 250);
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.expect("browser");
}

/// A pane of forty paragraphs gets narrower. The app keeps the twentieth at its upper edge, as somebody reads there. The
/// request comes from the paragraph, or from the pane itself.
#[wasm_bindgen_test]
async fn a_pane_that_gets_narrower_says_where_the_app_scrolled_it() {
    for by_paragraph in [true, false] {
        let told = Rc::new(RefCell::new(Vec::<f32>::new()));
        let heard = Rc::clone(&told);
        let page = Page::open("nv-scroll-places-pane", move || {
            let is_wide = LocalSignal::new(true);
            let asked = LocalSignal::new(None::<f32>);
            let rows = (0..40).fold(
                Node::new().style(|| TypedStyle::new().flex_col().width_pct(100.0).flex_shrink(0.0)),
                |rows: Node, n: u32| {
                    let row = Node::new()
                        .style(move || TypedStyle::new().width_pct(100.0).height_px(if is_wide.get() { 60.0 } else { 100.0 }));
                    rows.child(row.on_layout(move |cx| {
                        if by_paragraph && n == 20 && cx.event().height() > 80.0 {
                            asked.set(Some(2_000.0));
                        }
                    }))
                },
            );
            let pane = Node::new()
                .test_id("pane")
                .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                .style(move || TypedStyle::new().height_px(300.0).width_px(if is_wide.get() { 420.0 } else { 260.0 }))
                .with(table_effect(move || asked.get(), |tx, node, to: &Option<f32>| {
                    if let Some(y) = *to {
                        scroll_to(tx, node, None, Some(y));
                    }
                }))
                .on_scroll(move |cx| heard.borrow_mut().push(cx.event().y()))
                .on_layout(move |cx| {
                    if !by_paragraph && cx.event().width() < 300.0 {
                        asked.set(Some(2_000.0));
                    }
                })
                .child(rows);
            let narrower = Node::new().test_id("narrower").on_press(move |_| is_wide.set(false)).child(Text("narrower"));
            Node::new().child(narrower).child(pane)
        })
        .await;
        page.element("pane").set_scroll_top(900);
        rest().await;
        assert_eq!(told.borrow().last(), Some(&900.0));
        page.press("narrower").await;
        assert_eq!(page.element("pane").scroll_top(), 2_000);
        assert_eq!(told.borrow().last(), Some(&2_000.0), "by the paragraph: {by_paragraph}, heard {:?}", told.borrow());
    }
}

/// A list that only stops at whole rows: the app corrects people in `on_scroll`. It hears where the list is, and rests.
#[wasm_bindgen_test]
async fn a_list_that_the_app_corrects_in_on_scroll_says_where_it_is() {
    let told = Rc::new(RefCell::new(Vec::<f32>::new()));
    let heard = Rc::clone(&told);
    let page = Page::open("nv-scroll-places-rows", move || {
        let asked = LocalSignal::new((0.0_f32, 0_u32));
        let count = Cell::new(0_u32);
        Node::new()
            .test_id("list")
            .with(ScrollProps::new().axes(ScrollAxes::Vertical))
            .style(|| TypedStyle::new().width_px(200.0).height_px(300.0))
            .with(table_effect(move || asked.get(), |tx, node, to: &(f32, u32)| {
                if to.1 != 0 {
                    scroll_to(tx, node, None, Some(to.0));
                }
            }))
            .on_scroll(move |cx| {
                let y = cx.event().y();
                heard.borrow_mut().push(y);
                count.set(count.get() + 1);
                asked.set(((y / 50.0).round() * 50.0, count.get()));
            })
            .child(Node::new().style(|| TypedStyle::new().width_pct(100.0).height_px(4_000.0).flex_shrink(0.0)))
    })
    .await;
    told.borrow_mut().clear();
    page.element("list").set_scroll_top(730);
    rest().await;
    assert_eq!(page.element("list").scroll_top(), 750);
    assert_eq!(*told.borrow(), [730.0, 750.0]);
}

/// Two texts side by side open at a passage further down. Where the line between them is drawn is where the passage is.
#[wasm_bindgen_test]
async fn linked_passages_that_open_further_down_know_where_they_are() {
    const ROWS: u32 = 30;
    let known = Rc::new(Cell::new([None::<Attachment>; 2]));
    let drawn = Rc::clone(&known);
    let page = Page::open("nv-scroll-places-links", move || {
        let links = use_passage_links();
        create_effect(move || {
            drawn.set([LinkSide::Start, LinkSide::End].map(|side| links.attachment(side, "k20")));
        });
        let side = |side: LinkSide, name: &'static str| {
            let column = Node::new()
                .style(|| TypedStyle::new().flex_col().width_pct(100.0).flex_shrink(0.0).padding_bottom(300.0));
            let rows = (0..ROWS).fold(column, |rows, n| {
                let row = Node::new()
                    .test_id(format!("{name}-{n}"))
                    .style(|| TypedStyle::new().width_pct(100.0).height_px(60.0));
                rows.child(links.passage(side, format!("k{n}"), row))
            });
            let pane = Node::new().test_id(name).style(|| TypedStyle::new().width_px(200.0).height_px(300.0));
            links.surface(side, pane.child(links.content(side, rows)))
        };
        let (start, end) = (side(LinkSide::Start, "start"), side(LinkSide::End, "end"));
        links.reveal(LinkSide::Start, "k20");
        Node::new().style(|| TypedStyle::new().flex_row()).child(start).child(end)
    })
    .await;
    let top = page.root.get_bounding_client_rect().top();
    for (attachment, name) in known.get().into_iter().zip(["start", "end"]) {
        assert!(page.element(name).scroll_top() > 0, "{name} went to the passage");
        let row = page.element(&format!("{name}-20")).get_bounding_client_rect();
        let attachment = attachment.expect("laid out");
        assert!(attachment.visible, "{name}: {attachment:?}");
        let y = f64::from(attachment.y) + top;
        assert!(y >= row.top() && y <= row.bottom(), "{name}: {attachment:?}, and the row is at {}..{}", row.top(), row.bottom());
    }
}
