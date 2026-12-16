use super::*;

#[wasm_bindgen_test]
fn nested_rows_keep_scroll_anchor_style_and_geometry_reads_bounded() {
    let container = make_mount_container("nv-wasm-dom-scroll-probe");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    let (scroller, rows, first, second) = {
        let mut tx = store.tx();
        let scroller = tx.create();
        tx.edit::<Layout>(scroller)
            .width(Length::points(300.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroller)
            .axes(ScrollAxes::Vertical)
            .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(0)));

        let mut rows = Vec::new();
        let mut parts = None;
        for i in 0..1000 {
            let row = tx.create();
            tx.edit::<Layout>(row)
                .height(Length::points(40.0))
                .flex_direction(FlexDirection::Column)
                .flex_shrink(0.0);
            let first = tx.create();
            tx.edit::<Layout>(first)
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            if i == 599 {
                let second = tx.create();
                tx.edit::<Layout>(second)
                    .height(Length::points(40.0))
                    .flex_shrink(0.0);
                tx.set_children(row, &[first, second]);
                parts = Some((first, second));
            } else {
                tx.set_children(row, &[first]);
            }
            rows.push(row);
        }
        tx.set_children(scroller, &rows);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
        let (first, second) = parts.expect("wrapper children");
        (scroller, rows, first, second)
    };
    backend.commit(&store, &changes).expect("mount nested rows");

    let scroller_el = query_node(&container, scroller).expect("scroller");
    let wrapper = query_node(&container, rows[599]).expect("wrapper");
    let first_el = query_node(&container, first).expect("first child");
    let hinted_el = query_node(&container, rows[600]).expect("hinted row");

    // Isolate engine compensation from Chrome's built-in scroll anchoring.
    scroller_el
        .dyn_ref::<web_sys::HtmlElement>()
        .expect("HTML scroller")
        .style()
        .set_property_with_priority("overflow-anchor", "none", "important")
        .expect("disable browser anchoring");
    scroller_el.set_scroll_top(24_000);

    let mut resize = |id, height| {
        let mut tx = store.tx();
        tx.edit::<Layout>(id).height(Length::points(height));
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes)
    };
    resize(rows[0], 50.0).expect("prime anchor");
    assert_eq!(
        scroller_el.scroll_top(),
        24_010,
        "prime row 600 as the hint"
    );

    let stop_counting = js_sys::Function::new_no_args(
        r#"
        const getStyle = window.getComputedStyle;
        const getRect = Element.prototype.getBoundingClientRect;
        const calls = { style: 0, geometry: 0 };
        window.getComputedStyle = function (...args) {
            calls.style++;
            return getStyle.apply(this, args);
        };
        Element.prototype.getBoundingClientRect = function (...args) {
            calls.geometry++;
            return getRect.apply(this, args);
        };
        return () => {
            window.getComputedStyle = getStyle;
            Element.prototype.getBoundingClientRect = getRect;
            return calls;
        };
        "#,
    )
    .call0(&wasm_bindgen::JsValue::UNDEFINED)
    .expect("install counters")
    .dyn_into::<js_sys::Function>()
    .expect("counter cleanup");

    let resized = resize(rows[0], 60.0);
    let counts = stop_counting
        .call0(&wasm_bindgen::JsValue::UNDEFINED)
        .expect("restore browser methods");
    resized.expect("resize with a valid hint");
    let count = |key| {
        js_sys::Reflect::get(&counts, &wasm_bindgen::JsValue::from_str(key))
            .expect("counter")
            .as_f64()
            .expect("numeric counter")
    };
    assert_eq!(scroller_el.scroll_top(), 24_020);

    // Change the browser cascade outside the store, ahead of the cached hint. The first
    // visible child of the now-boxless row stays in place when its following sibling grows.
    wrapper
        .dyn_ref::<web_sys::HtmlElement>()
        .expect("HTML wrapper")
        .style()
        .set_property_with_priority("display", "contents", "important")
        .expect("make wrapper boxless");
    scroller_el.set_scroll_top(599 * 40 + 20 + 10);
    let first_bottom = first_el.get_bounding_client_rect().bottom();
    let hinted_top = hinted_el.get_bounding_client_rect().top();
    let viewport = scroller_el.get_bounding_client_rect();
    assert!(first_bottom > viewport.top() && hinted_top < viewport.bottom());
    resize(second, 80.0).expect("grow the second child");
    assert_eq!(first_el.get_bounding_client_rect().bottom(), first_bottom);
    assert_eq!(
        hinted_el.get_bounding_client_rect().top(),
        hinted_top + 40.0
    );

    let (styles, geometry) = (count("style"), count("geometry"));
    wasm_bindgen_test::console_log!("nested hinted capture: {styles} style, {geometry} geometry");
    assert!(
        (1.0..=10.0).contains(&styles),
        "hinted capture used {styles} computed-style reads"
    );
    assert!(
        (1.0..=10.0).contains(&geometry),
        "hinted capture used {geometry} geometry reads"
    );

    drop(backend);
    container.remove();
}
