//! Real `wasm32` DOM tests for flat-clipped `<rect>` strips & padding-box `EdgeStripe` inside
//! `BoxShapeOverlayManager` SVG chrome, plus the dynamic inline `.squircle()` border regression.

use super::*;
use nativeview_engine::shape::{BoxShapeExt, Cutout};
use nativeview_tables::tables::{
    BorderCornerJoin, BoxBorders, CornerCurve, Direction, EdgeStripe, EdgeStripeSide, Overflow,
};
use nativeview_tables::{BoxShape, BoxShapeRes, Corner};
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;

async fn wait_frames(n: usize) {
    for _ in 0..n {
        let promise = js_sys::Promise::new(&mut |resolve, _| {
            let win = web_sys::window().expect("window");
            let cb = Closure::once_into_js(move || {
                let _ = resolve.call0(&wasm_bindgen::JsValue::NULL);
            });
            let _ = win.request_animation_frame(cb.unchecked_ref());
        });
        let _ = JsFuture::from(promise).await;
    }
}

#[wasm_bindgen_test]
async fn box_shape_chrome_renders_flat_clip_rects_rtl_and_edge_stripe() {
    let container = make_mount_container("nv-wasm-flat-clip-stripe");
    let _ = container.set_attribute("style", "position:fixed;inset:0;padding:24px;background:#0b1120;z-index:99999;");
    nativeview_tables::usage::BOX_BORDERS.mark();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    let cutout = BoxShape::rect(12.0)
        .cutout(Corner::TopLeft, Cutout::circle(24.0).gap(4.0).hug_deg(180.0));

    let (rtl_host, flat_card, stripe_card, squircle_card) = {
        let mut tx = store.tx();
        let rtl_host = tx.create();
        let flat_card = tx.create();
        let stripe_card = tx.create();
        let squircle_card = tx.create();

        // 1. Cutout card with logical Start flat-clipped border (4px) inside RTL-toggleable host.
        let mut bb_flat = BoxBorders::EMPTY;
        bb_flat.logical_inline = true;
        bb_flat.set_side_width(3, 4.0);
        bb_flat.set_side_color(3, Rgba::rgb(37, 99, 235));
        tx.edit::<Layout>(flat_card).width(Length::points(200.0)).height(Length::points(100.0));
        tx.edit::<Visual>(flat_card)
            .background(Rgba::rgb(30, 41, 59))
            .border_shape(Some(&BoxShapeRes(cutout.clone())))
            .box_borders(Some(&bb_flat));
        tx.set_children(rtl_host, &[flat_card]);

        // 2. Cutout card with full 2px border + logical Start EdgeStripe (5px).
        let mut bb_stripe = BoxBorders::EMPTY;
        bb_stripe.set_stripe(EdgeStripe::new(EdgeStripeSide::Start, 5.0, Rgba::rgb(16, 185, 129)));
        tx.edit::<Layout>(stripe_card).width(Length::points(200.0)).height(Length::points(100.0));
        tx.edit::<Visual>(stripe_card)
            .background(Rgba::rgb(30, 41, 59))
            .border_width(2.0)
            .border_color(Rgba::rgb(148, 163, 184))
            .border_shape(Some(&BoxShapeRes(cutout)))
            .box_borders(Some(&bb_stripe));

        // 3. Dynamic `.squircle()` + `overflow-hidden` + `border(2px, #d7d7db)` (Wave 12G-3 regression).
        tx.edit::<Layout>(squircle_card).width(Length::points(200.0)).height(Length::points(100.0));
        tx.edit::<Visual>(squircle_card)
            .background(Rgba::rgb(15, 23, 42))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .border_width(2.0)
            .border_color(Rgba::rgb(0xd7, 0xd7, 0xdb))
            .border_radius(16.0)
            .corner_curve(CornerCurve::Continuous);

        tx.set_children(NodeId::ROOT, &[rtl_host, stripe_card, squircle_card]);
        tx.commit_into(&mut changes);
        (rtl_host, flat_card, stripe_card, squircle_card)
    };

    backend.commit(&store, &changes).expect("mount");
    wait_frames(3).await;

    let win = web_sys::window().expect("window");

    // 1a. LTR flat-clipped cutout card renders <rect data-nv-shape-flat="1"> at x=0, width=4 and NO curved ring path.
    let flat_el = query_node(&container, flat_card).expect("flat el");
    let flat_svg = flat_el.query_selector(":scope > [data-nv-shape-chrome=\"1\"]").unwrap().expect("svg chrome");
    assert!(flat_svg.query_selector("[data-nv-shape-outer=\"1\"]").unwrap().is_none(), "flat-clipped cutout must NOT emit ring path");
    let flat_rect = flat_svg.query_selector("[data-nv-shape-flat=\"1\"]").unwrap().expect("flat rect");
    assert_eq!(flat_rect.get_attribute("x").as_deref(), Some("0"));
    assert_eq!(flat_rect.get_attribute("width").as_deref(), Some("4"));
    let flat_cs = win.get_computed_style(&flat_rect).unwrap().unwrap();
    assert_eq!(flat_cs.get_property_value("fill").unwrap(), "rgb(37, 99, 235)");

    // 1b. Flipping ancestor to RTL moves logical Start flat rect to right edge (x = 196, width = 4).
    { let mut tx = store.tx(); tx.edit::<Layout>(rtl_host).direction(Direction::Rtl); tx.commit_into(&mut changes); }
    backend.commit(&store, &changes).expect("rtl flip");
    wait_frames(2).await;
    let flat_rect_rtl = flat_svg.query_selector("[data-nv-shape-flat=\"1\"]").unwrap().expect("flat rect rtl");
    assert_eq!(flat_rect_rtl.get_attribute("x").as_deref(), Some("196"));
    assert_eq!(flat_rect_rtl.get_attribute("width").as_deref(), Some("4"));

    // 1c. Switching to FollowCurve removes flat rect and restores curved even-odd ring path.
    { let mut tx = store.tx(); tx.edit::<Visual>(flat_card).border_corner_join(BorderCornerJoin::FollowCurve); tx.commit_into(&mut changes); }
    backend.commit(&store, &changes).expect("follow curve");
    wait_frames(2).await;
    assert!(flat_svg.query_selector("[data-nv-shape-flat=\"1\"]").unwrap().is_none());
    assert!(flat_svg.query_selector("[data-nv-shape-outer=\"1\"]").unwrap().is_some());

    // 2. EdgeStripe on cutout card renders padding-box clipped <g data-nv-shape-stripe="1"><rect .../></g>.
    let stripe_el = query_node(&container, stripe_card).expect("stripe el");
    let stripe_g = stripe_el.query_selector(":scope > [data-nv-shape-chrome=\"1\"] > [data-nv-shape-stripe=\"1\"]").unwrap().expect("stripe group");
    let stripe_rect = stripe_g.query_selector("rect").unwrap().expect("stripe rect");
    assert_eq!(stripe_rect.get_attribute("x").as_deref(), Some("2"));
    assert_eq!(stripe_rect.get_attribute("y").as_deref(), Some("2"));
    assert_eq!(stripe_rect.get_attribute("width").as_deref(), Some("5"));
    assert_eq!(stripe_rect.get_attribute("height").as_deref(), Some("96"));
    assert_eq!(win.get_computed_style(&stripe_rect).unwrap().unwrap().get_property_value("fill").unwrap(), "rgb(16, 185, 129)");

    // 3. Dynamic churning `.squircle()` keeps its 2px `#d7d7db` border visible after inline fallback!
    for bg in [Rgba::rgb(30, 41, 59), Rgba::rgb(51, 65, 85), Rgba::rgb(71, 85, 105)] {
        let mut tx = store.tx();
        tx.edit::<Visual>(squircle_card).background(bg);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("churn squircle");
    }
    wait_frames(2).await;
    if nativeview_backend_web::web_caps().has(nativeview_backend_web::WebCap::CornerShape) {
        let sq_el = query_node(&container, squircle_card).expect("squircle el");
        let inline_style = sq_el.get_attribute("style").unwrap_or_default();
        assert!(
            inline_style.contains("--nv-bs-eff-bc"),
            "churning squircle must route inline border color via --nv-bs-eff-bc: {inline_style}"
        );
        let sq_cs = win.get_computed_style(&sq_el).unwrap().unwrap();
        assert_eq!(
            sq_cs.get_property_value("border-top-color").unwrap(),
            "rgb(215, 215, 219)",
            "churning inline .squircle() must keep 2px outer border visible under @supports"
        );
        assert_eq!(
            sq_cs.get_property_value("clip-path").unwrap(),
            "none",
            "churning inline .squircle() must keep fallback clip-path cleared under @supports"
        );
    }

    drop(backend);
    container.remove();
}

#[wasm_bindgen_test]
async fn pure_css_flat_clip_edge_stripe_rtl_angles_and_non_inheriting_vars_in_live_chrome() {
    use nativeview_abi::ColorRgba;
    use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient};
    use nativeview_tables::tables::BackgroundFillRes;

    let container = make_mount_container("nv-wasm-pure-css-flat-stripe");
    let _ = container.set_attribute("style", "position:fixed;inset:0;padding:24px;background:#0b1120;z-index:99999;");
    nativeview_tables::usage::BOX_BORDERS.mark();
    nativeview_tables::usage::BACKGROUND_FILL.mark();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    let grad = BackgroundFillRes(BackgroundFill::Linear(LinearGradient::new(
        135.0,
        vec![
            GradientStop::new(0.0, ColorRgba::rgb(14, 165, 233)),
            GradientStop::new(1.0, ColorRgba::rgb(99, 102, 241)),
        ],
    )));

    let (rtl_wrap, flat_parent, flat_child, stripe_card) = {
        let mut tx = store.tx();
        let rtl_wrap = tx.create();
        let flat_parent = tx.create();
        let flat_child = tx.create();
        let stripe_card = tx.create();

        // Parent: rounded-xl + bg-linear + logical Start flat-clipped border (4px blue).
        let mut bb_flat = BoxBorders::EMPTY;
        bb_flat.logical_inline = true;
        bb_flat.set_side_width(3, 4.0);
        bb_flat.set_side_color(3, Rgba::rgb(37, 99, 235));
        tx.edit::<Layout>(flat_parent).width(Length::points(220.0)).height(Length::points(100.0));
        tx.edit::<Visual>(flat_parent)
            .border_radius(12.0)
            .background_fill(Some(&grad))
            .box_borders(Some(&bb_flat));

        // Child inside flat_parent: rounded-xl + solid white bg + logical Start flat-clipped border (2px red).
        // Must NEVER inherit parent's `--nv-bg-img` gradient!
        let mut bb_child = BoxBorders::EMPTY;
        bb_child.logical_inline = true;
        bb_child.set_side_width(3, 2.0);
        bb_child.set_side_color(3, Rgba::rgb(239, 68, 68));
        tx.edit::<Layout>(flat_child).width(Length::points(120.0)).height(Length::points(40.0));
        tx.edit::<Visual>(flat_child)
            .border_radius(8.0)
            .background(Rgba::WHITE)
            .box_borders(Some(&bb_child));
        tx.set_children(flat_parent, &[flat_child]);

        // Pure-CSS EdgeStripe card: 1px solid border + logical Start 4px green stripe.
        let mut bb_stripe = BoxBorders::EMPTY;
        bb_stripe.set_stripe(EdgeStripe::new(EdgeStripeSide::Start, 4.0, Rgba::rgb(16, 185, 129)));
        tx.edit::<Layout>(stripe_card).width(Length::points(220.0)).height(Length::points(80.0));
        tx.edit::<Visual>(stripe_card)
            .border_radius(12.0)
            .border_width(1.0)
            .border_color(Rgba::rgb(203, 213, 225))
            .background(Rgba::rgb(30, 41, 59))
            .box_borders(Some(&bb_stripe));

        tx.set_children(rtl_wrap, &[flat_parent, stripe_card]);
        tx.set_children(NodeId::ROOT, &[rtl_wrap]);
        tx.commit_into(&mut changes);
        (rtl_wrap, flat_parent, flat_child, stripe_card)
    };

    backend.commit(&store, &changes).expect("mount pure css cards");
    wait_frames(2).await;

    let win = web_sys::window().expect("window");
    let fp_el = query_node(&container, flat_parent).expect("flat parent");
    let fc_el = query_node(&container, flat_child).expect("flat child");
    let st_el = query_node(&container, stripe_card).expect("stripe card");

    // LTR: calc(90deg + 180deg * 0) resolves to 90deg in Chrome computed background-image!
    let fp_cs = win.get_computed_style(&fp_el).unwrap().unwrap();
    assert_eq!(fp_cs.get_property_value("border-left-width").unwrap(), "4px");
    assert_eq!(fp_cs.get_property_value("border-left-color").unwrap(), "rgba(0, 0, 0, 0)");
    assert_eq!(fp_cs.get_property_value("background-origin").unwrap(), "border-box");
    assert_eq!(fp_cs.get_property_value("background-clip").unwrap(), "border-box");
    let fp_img_ltr = fp_cs.get_property_value("background-image").unwrap();
    assert!(
        fp_img_ltr.contains("linear-gradient(90deg, rgb(37, 99, 235) 4px")
            && fp_img_ltr.contains("linear-gradient(135deg, rgb(14, 165, 233)"),
        "LTR flat-clip + BackgroundFill computed background-image: {fp_img_ltr}"
    );

    // Child inside gradient flat-clipped parent must NOT inherit parent's 135deg gradient!
    let fc_img = win.get_computed_style(&fc_el).unwrap().unwrap().get_property_value("background-image").unwrap();
    assert!(
        fc_img.contains("linear-gradient(90deg, rgb(239, 68, 68) 2px") && !fc_img.contains("135deg"),
        "nested flat-clipped child must not inherit parent --nv-bg-img: {fc_img}"
    );

    // EdgeStripe LTR: full 1px border intact + padding-box 90deg stripe!
    let st_cs = win.get_computed_style(&st_el).unwrap().unwrap();
    assert_eq!(st_cs.get_property_value("border-left-width").unwrap(), "1px");
    assert_eq!(st_cs.get_property_value("border-left-color").unwrap(), "rgb(203, 213, 225)");
    assert_eq!(st_cs.get_property_value("background-origin").unwrap(), "padding-box, border-box");
    assert_eq!(
        st_cs.get_property_value("background-clip").unwrap(),
        "padding-box, border-box",
        "only the stripe clips to the padding box; the card background stays under the border"
    );
    let st_img_ltr = st_cs.get_property_value("background-image").unwrap();
    assert!(st_img_ltr.contains("linear-gradient(90deg, rgb(16, 185, 129) 4px"), "LTR stripe: {st_img_ltr}");

    // Flip ancestor to RTL -> pure-CSS --nv-rtl flips BOTH flat-clip AND EdgeStripe to 270deg!
    { let mut tx = store.tx(); tx.edit::<Layout>(rtl_wrap).direction(Direction::Rtl); tx.commit_into(&mut changes); }
    backend.commit(&store, &changes).expect("rtl flip");
    wait_frames(2).await;

    let fp_cs_rtl = win.get_computed_style(&fp_el).unwrap().unwrap();
    assert_eq!(fp_cs_rtl.get_property_value("border-right-width").unwrap(), "4px");
    assert_eq!(fp_cs_rtl.get_property_value("border-left-width").unwrap(), "0px");
    let fp_img_rtl = fp_cs_rtl.get_property_value("background-image").unwrap();
    assert!(fp_img_rtl.contains("linear-gradient(270deg, rgb(37, 99, 235) 4px"), "RTL flat-clip: {fp_img_rtl}");

    let st_img_rtl = win.get_computed_style(&st_el).unwrap().unwrap().get_property_value("background-image").unwrap();
    assert!(st_img_rtl.contains("linear-gradient(270deg, rgb(16, 185, 129) 4px"), "RTL stripe: {st_img_rtl}");

    drop(backend);
    container.remove();
}

/// Native hosts lay a gradient over the whole box and paint the border on top. CSS starts it inside
/// the border and repeats it there, so the far end of the gradient showed under a translucent border.
#[wasm_bindgen_test]
async fn a_gradient_starts_at_the_border_whichever_way_it_gets_on_the_box() {
    use nativeview_abi::ColorRgba;
    use nativeview_store::RowPatch;
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient};
    use nativeview_tables::rules::{StyleRule, StyleRules};
    use nativeview_tables::tables::{BackgroundFillRes, Responsive};

    let container = make_mount_container("nv-wasm-gradient-origin");
    nativeview_tables::usage::BOX_BORDERS.mark();
    nativeview_tables::usage::BACKGROUND_FILL.mark();
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut backend = WebBackend::mount_into(container.clone());
    let grad = BackgroundFillRes(BackgroundFill::Linear(LinearGradient::new(
        180.0,
        vec![GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)), GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255))],
    )));
    let cards = {
        let mut tx = store.tx();
        let cards = [(); 4].map(|()| tx.create());
        let [plain, striped, flat, by_rule] = cards;
        for card in cards {
            tx.edit::<Layout>(card).width(Length::points(200.0)).height(Length::points(80.0));
            tx.edit::<Visual>(card).border_radius(12.0);
        }
        for card in [plain, striped, by_rule] {
            tx.edit::<Visual>(card).border_width(8.0).border_color(Rgba::new(0, 0, 0, 64));
        }
        for card in [plain, striped, flat] {
            tx.edit::<Visual>(card).background_fill(Some(&grad));
        }
        let mut stripe = BoxBorders::EMPTY;
        stripe.set_stripe(EdgeStripe::new(EdgeStripeSide::Start, 4.0, Rgba::rgb(16, 185, 129)));
        tx.edit::<Visual>(striped).box_borders(Some(&stripe));
        let mut side = BoxBorders::EMPTY;
        side.set_side_width(0, 8.0);
        side.set_side_color(0, Rgba::new(0, 0, 0, 64));
        tx.edit::<Visual>(flat).box_borders(Some(&side));
        tx.edit::<Visual>(by_rule).background(Rgba::WHITE);
        tx.with_temp_resources(|scope| {
            let mut patch = RowPatch::new();
            patch.set_res_id(Visual::BACKGROUND_FILL, scope.intern(&grad));
            scope
                .tx()
                .edit::<Responsive>(by_rule)
                .style_rules(Some(&StyleRules::new(vec![StyleRule::media(MediaQuery::min_width(1), patch)])));
        });
        tx.set_children(NodeId::ROOT, &cards);
        tx.commit_into(&mut changes);
        cards
    };
    backend.commit(&store, &changes).expect("mount");
    wait_frames(2).await;
    let window = web_sys::window().expect("window");
    for (name, card) in ["plain", "striped", "flat", "by a style rule"].into_iter().zip(cards) {
        let style = window.get_computed_style(&query_node(&container, card).expect("card")).unwrap().unwrap();
        let of = |name: &str| style.get_property_value(name).expect("property");
        assert!(of("background-image").contains("rgb(255, 0, 0)"), "{name}: {}", of("background-image"));
        // The gradient is the last layer.
        for property in ["background-origin", "background-clip"] {
            assert!(of(property).ends_with("border-box"), "{name}: {property} is {}", of(property));
        }
    }
    drop(backend);
    container.remove();
}
