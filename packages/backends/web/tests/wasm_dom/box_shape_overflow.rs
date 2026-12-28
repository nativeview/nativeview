use super::*;
use nativeview_engine::shape::{BoxShapeExt, Callout, Cutout, EdgeNotch};
use nativeview_tables::tables::{Direction, FlexDirection, FlexWrap, Overflow, Position};
use nativeview_tables::{BoxShape, BoxShapeRes, Corner, Side};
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

async fn maybe_pause_for_visual_capture(container: &web_sys::Element) {
    let win = web_sys::window().expect("window");
    let hold = js_sys::Reflect::get(&win, &wasm_bindgen::JsValue::from_str("__nvHoldForShot"))
        .ok()
        .is_some_and(|v| v.as_bool() == Some(true));
    if !hold {
        return;
    }
    let _ = container.set_attribute("data-nv-shot-ready", "1");
    for _ in 0..200 {
        let done = js_sys::Reflect::get(&win, &wasm_bindgen::JsValue::from_str("__nvShotDone"))
            .ok()
            .is_some_and(|v| v.as_bool() == Some(true));
        if done {
            break;
        }
        wait_frames(1).await;
    }
    let _ = container.remove_attribute("data-nv-shot-ready");
}

fn add_shaped_card(
    tx: &mut nativeview_store::Transaction<'_>,
    shape: BoxShape,
    overflow: Overflow,
    badge_left: f32,
    badge_top: f32,
) -> (NodeId, NodeId) {
    let card = tx.create();
    let badge = tx.create();
    tx.edit::<Layout>(card)
        .width(Length::points(220.0))
        .height(Length::points(120.0));
    tx.edit::<Visual>(card)
        .background(Rgba::rgb(30, 41, 59))
        .border_width(2.0)
        .border_color(Rgba::rgb(56, 189, 248))
        .overflow_x(overflow)
        .overflow_y(overflow)
        .border_shape(Some(&BoxShapeRes(shape)));

    tx.edit::<Layout>(badge)
        .position(Position::Absolute)
        .inset_left(Length::points(badge_left))
        .inset_top(Length::points(badge_top))
        .width(Length::points(28.0))
        .height(Length::points(28.0));
    tx.edit::<Visual>(badge)
        .background(Rgba::rgb(34, 197, 94))
        .border_radius(14.0);

    tx.set_children(card, &[badge]);
    (card, badge)
}

#[wasm_bindgen_test]
async fn mixed_polygon_border_shape_paints_svg_fill_without_clipping_overflow_visible_children() {
    let container = make_mount_container("nv-wasm-box-shape-overflow");
    let _ = container.set_attribute(
        "style",
        "position:fixed;inset:0;padding:32px;background:#0b1120;z-index:99999;",
    );
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    let cutout = BoxShape::rect(12.0)
        .cutout(Corner::TopLeft, Cutout::circle(28.0).gap(4.0).hug_deg(180.0));
    let notch = BoxShape::rect(12.0).edge_notch(Side::Left, EdgeNotch::circle(26.0));
    let callout = BoxShape::rect(12.0)
        .callout(Side::Bottom, Callout::triangle(22.0, 14.0).round(3.0));

    let (vis_cards, hid_cards) = {
        let mut tx = store.tx();
        let row_vis = tx.create();
        tx.edit::<Layout>(row_vis)
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(32.0));
        let row_hid = tx.create();
        tx.edit::<Layout>(row_hid)
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(32.0));
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(40.0));

        let v1 = add_shaped_card(&mut tx, cutout.clone(), Overflow::Visible, -4.0, -4.0);
        let v2 = add_shaped_card(&mut tx, notch.clone(), Overflow::Visible, -10.0, 46.0);
        let v3 = add_shaped_card(&mut tx, callout.clone(), Overflow::Visible, 96.0, 108.0);
        tx.set_children(row_vis, &[v1.0, v2.0, v3.0]);

        let h1 = add_shaped_card(&mut tx, cutout, Overflow::Hidden, -4.0, -4.0);
        let h2 = add_shaped_card(&mut tx, notch, Overflow::Hidden, -10.0, 46.0);
        let h3 = add_shaped_card(&mut tx, callout, Overflow::Hidden, 96.0, 108.0);
        tx.set_children(row_hid, &[h1.0, h2.0, h3.0]);

        tx.set_children(NodeId::ROOT, &[row_vis, row_hid]);
        tx.commit_into(&mut changes);
        ([v1, v2, v3], [h1, h2, h3])
    };

    backend.commit(&store, &changes).expect("mount shaped cards");
    wait_frames(3).await;
    maybe_pause_for_visual_capture(&container).await;

    let win = web_sys::window().expect("window");
    let doc = win.document().expect("document");

    // 1. All 3 mixed-vertex-radius shapes with overflow: visible keep host clip-path:none,
    //    transparent host bg/border, isolated stacking, <svg> fill+stroke chrome at z-index:-1,
    //    and unclipped hittable overhanging badges.
    for (idx, (card, badge)) in vis_cards.iter().enumerate() {
        let card_el = query_node(&container, *card).expect("vis card");
        let badge_el = query_node(&container, *badge).expect("vis badge");
        let card_cs = win.get_computed_style(&card_el).expect("cs").expect("cs");
        assert_eq!(card_cs.get_property_value("clip-path").unwrap(), "none", "card {idx} host clip-path");
        assert_eq!(card_cs.get_property_value("background-color").unwrap(), "rgba(0, 0, 0, 0)", "card {idx} host bg");
        assert_eq!(card_cs.get_property_value("border-top-color").unwrap(), "rgba(0, 0, 0, 0)", "card {idx} host border");
        assert_eq!(card_cs.get_property_value("isolation").unwrap(), "isolate", "card {idx} isolation");

        let chrome = card_el
            .query_selector("[data-nv-shape-chrome=\"1\"]")
            .expect("query chrome")
            .expect("svg shape chrome must be mounted");
        let chrome_cs = win.get_computed_style(&chrome).expect("chrome cs").expect("chrome cs");
        assert_eq!(chrome_cs.get_property_value("z-index").unwrap(), "-1");
        assert!(
            chrome_cs.get_property_value("clip-path").unwrap().starts_with("path("),
            "card {idx} chrome svg must clip its own fill and 2x inner stroke"
        );
        let fo_div = chrome.query_selector("foreignObject > div").expect("q fo").expect("chrome bg div");
        let fo_cs = win.get_computed_style(&fo_div).expect("fo cs").expect("fo cs");
        assert_eq!(fo_cs.get_property_value("background-color").unwrap(), "rgb(30, 41, 59)");
        let path_el = chrome.query_selector("path").expect("q path").expect("svg path");
        let path_cs = win.get_computed_style(&path_el).expect("path cs").expect("path cs");
        assert_eq!(path_cs.get_property_value("stroke").unwrap(), "rgb(56, 189, 248)");

        let br = badge_el.get_bounding_client_rect();
        let hit = doc.element_from_point((br.left() + br.width() * 0.5) as f32, (br.top() + br.height() * 0.5) as f32);
        assert!(
            hit.as_ref().is_some_and(|el| el.is_same_node(Some(&badge_el))),
            "card {idx}: overhanging badge must NOT be clipped when overflow:visible; hit={hit:?}"
        );
    }

    // 2. All 3 shapes with overflow: hidden keep native overflow:hidden (preserving padding-box
    //    child clip), acquire host clip-path:path(...), paint host bg + straight-edge border, and
    //    clip overhanging badges.
    for (idx, (card, badge)) in hid_cards.iter().enumerate() {
        let card_el = query_node(&container, *card).expect("hid card");
        let badge_el = query_node(&container, *badge).expect("hid badge");
        let card_cs = win.get_computed_style(&card_el).expect("cs").expect("cs");
        assert_eq!(card_cs.get_property_value("overflow-x").unwrap(), "hidden", "hidden card {idx} keeps native overflow:hidden");
        assert!(
            card_cs.get_property_value("clip-path").unwrap().starts_with("path("),
            "hidden card {idx} must clip host to shape path"
        );
        assert_eq!(card_cs.get_property_value("background-color").unwrap(), "rgb(30, 41, 59)");
        assert_eq!(card_cs.get_property_value("border-top-color").unwrap(), "rgb(56, 189, 248)");
        let br = badge_el.get_bounding_client_rect();
        let hit = doc.element_from_point((br.left() + br.width() * 0.5) as f32, (br.top() + br.height() * 0.5) as f32);
        assert!(
            !hit.as_ref().is_some_and(|el| el.is_same_node(Some(&badge_el))),
            "hidden card {idx}: overhanging badge MUST be clipped when overflow:hidden; hit={hit:?}"
        );
    }

    // 3. Dynamic toggle on cutout card: visible -> hidden -> visible cleanly updates clip + hit-testing.
    let (cutout_card, cutout_badge) = vis_cards[0];
    let cutout_el = query_node(&container, cutout_card).expect("cutout card");
    let badge_el = query_node(&container, cutout_badge).expect("cutout badge");
    let br = badge_el.get_bounding_client_rect();

    {
        let mut tx = store.tx();
        tx.edit::<Visual>(cutout_card)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("flip overflow hidden");
    wait_frames(3).await;
    assert!(
        win.get_computed_style(&cutout_el).unwrap().unwrap().get_property_value("clip-path").unwrap().starts_with("path(")
    );
    let hit_hidden = doc.element_from_point((br.left() + br.width() * 0.5) as f32, (br.top() + br.height() * 0.5) as f32);
    assert!(!hit_hidden.as_ref().is_some_and(|el| el.is_same_node(Some(&badge_el))));

    {
        let mut tx = store.tx();
        tx.edit::<Visual>(cutout_card)
            .overflow_x(Overflow::Visible)
            .overflow_y(Overflow::Visible);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("restore overflow visible");
    wait_frames(3).await;
    assert_eq!(
        win.get_computed_style(&cutout_el).unwrap().unwrap().get_property_value("clip-path").unwrap(),
        "none"
    );
    let hit_back = doc.element_from_point((br.left() + br.width() * 0.5) as f32, (br.top() + br.height() * 0.5) as f32);
    assert!(hit_back.as_ref().is_some_and(|el| el.is_same_node(Some(&badge_el))));

    drop(backend);
    container.remove();
}

fn parse_path_xy_bounds(d: &str) -> (f32, f32, f32, f32, Vec<(f32, f32)>) {
    let nums: Vec<f32> = d
        .split_whitespace()
        .filter(|tok| *tok != "Z")
        .map(|tok| tok.trim_start_matches(|c: char| matches!(c, 'M' | 'L' | 'C')))
        .map(|num| num.parse::<f32>().expect("numeric path coordinate"))
        .collect();
    assert!(nums.len() >= 6 && nums.len() % 2 == 0, "valid xy pairs in d={d}");
    let pts: Vec<(f32, f32)> = nums.chunks_exact(2).map(|c| (c[0], c[1])).collect();
    let min_x = pts.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
    let max_x = pts.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max);
    let min_y = pts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
    let max_y = pts.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
    (min_x, max_x, min_y, max_y, pts)
}

fn split_ring_subpaths(d: &str) -> (&str, &str) {
    let second_m = d[1..].find(" M").map(|i| i + 2).expect("ring path must contain outer + inner M subpaths");
    (d[..second_m].trim(), d[second_m..].trim())
}

#[wasm_bindgen_test]
async fn mixed_polygon_border_shape_isolates_nested_bg_clips_border_band_and_tracks_css_states() {
    use nativeview_abi::ColorRgba;
    use nativeview_store::RowPatch;
    use nativeview_tables::tables::{
        BackgroundFillRes, Interaction, Responsive, StyleRule, StyleRules,
    };
    use nativeview_tables::{
        BackgroundFill, BorderStyle, BoxBorders, DimCoord, GradientStop, InteractionState,
        LinearGradient, ShapeCmd,
    };

    let container = make_mount_container("nv-wasm-box-shape-edge-cases");
    let _ = container.set_attribute("style", "position:fixed;inset:0;padding:32px;background:#0b1120;z-index:99999;");
    nativeview_tables::usage::BACKGROUND_FILL.mark();
    nativeview_tables::usage::BOX_BORDERS.mark();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    let cutout = BoxShape::rect(12.0)
        .cutout(Corner::TopLeft, Cutout::circle(24.0).gap(4.0).hug_deg(180.0));
    // Absolute pixel-coordinate BoxShape::Path (220x120) testing affine padding-box mapping!
    let abs_px_path = BoxShape::path([
        ShapeCmd::MoveTo(DimCoord::px(16.0), DimCoord::px(0.0)),
        ShapeCmd::LineTo(DimCoord::px(220.0), DimCoord::px(0.0)),
        ShapeCmd::LineTo(DimCoord::px(220.0), DimCoord::px(104.0)),
        ShapeCmd::LineTo(DimCoord::px(204.0), DimCoord::px(120.0)),
        ShapeCmd::LineTo(DimCoord::px(0.0), DimCoord::px(120.0)),
        ShapeCmd::LineTo(DimCoord::px(0.0), DimCoord::px(16.0)),
        ShapeCmd::Close,
    ]);
    let grad = BackgroundFillRes(BackgroundFill::Linear(LinearGradient::new(
        90.0,
        vec![
            GradientStop::new(0.0, ColorRgba::rgb(14, 165, 233)),
            GradientStop::new(1.0, ColorRgba::rgb(99, 102, 241)),
        ],
    )));

    let (outer_painted, inner_transparent, clipped_card, border_band_child, overlap_card, explicit_asym_card, explicit_none_card, explicit_path_card, rtl_host, rtl_dest, rtl_logical_card) = {
        let mut tx = store.tx();
        // 1. Painted custom-shaped parent + transparent custom-shaped child + real `:focus` rule.
        let outer = tx.create();
        let inner = tx.create();
        tx.edit::<Layout>(outer).width(Length::points(220.0)).height(Length::points(120.0)).flex_shrink(0.0);
        tx.edit::<Visual>(outer)
            .background(Rgba::rgb(30, 41, 59))
            .border_width(2.0)
            .border_color(Rgba::rgb(56, 189, 248))
            .overflow_x(Overflow::Visible)
            .overflow_y(Overflow::Visible)
            .border_shape(Some(&BoxShapeRes(cutout.clone())));
        tx.edit::<Interaction>(outer).focusable(true).tab_index(Some(0));
        tx.with_temp_resources(|scope| {
            let grad_id = scope.intern(&grad);
            let mut focus_patch = RowPatch::new();
            focus_patch.set_res_id(Visual::BACKGROUND_FILL, grad_id);
            focus_patch.set(Visual::OVERFLOW_X, Overflow::Hidden);
            focus_patch.set(Visual::OVERFLOW_Y, Overflow::Hidden);
            scope.tx().edit::<Responsive>(outer).style_rules(Some(&StyleRules::new(vec![
                StyleRule::state(InteractionState::FOCUS, focus_patch),
            ])));
        });
        tx.edit::<Layout>(inner)
            .position(Position::Absolute)
            .inset_left(Length::points(40.0))
            .inset_top(Length::points(30.0))
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(inner)
            .border_width(1.0)
            .border_color(Rgba::rgb(148, 163, 184))
            .overflow_x(Overflow::Visible)
            .overflow_y(Overflow::Visible)
            .border_shape(Some(&BoxShapeRes(cutout.clone())));
        tx.set_children(outer, &[inner]);

        // 2. Clipped card with 6px border + negatively positioned child in border band.
        let clipped = tx.create();
        let child = tx.create();
        tx.edit::<Layout>(clipped).width(Length::points(220.0)).height(Length::points(120.0)).flex_shrink(0.0);
        tx.edit::<Visual>(clipped)
            .background(Rgba::rgb(30, 41, 59))
            .border_width(6.0)
            .border_color(Rgba::rgb(56, 189, 248))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .border_shape(Some(&BoxShapeRes(cutout.clone())));
        tx.edit::<Layout>(child)
            .position(Position::Absolute)
            .inset_left(Length::points(-6.0))
            .inset_top(Length::points(-6.0))
            .width(Length::points(220.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(child).background(Rgba::rgb(239, 68, 68));
        tx.set_children(clipped, &[child]);

        // 3. Overlapping single-axis overflow rules on overflow:hidden base:
        //    SELECTED -> overflow-x:visible; FOCUS -> overflow-y:visible.
        let overlap = tx.create();
        tx.edit::<Layout>(overlap).width(Length::points(220.0)).height(Length::points(120.0)).flex_shrink(0.0);
        tx.edit::<Visual>(overlap)
            .background(Rgba::rgb(30, 41, 59))
            .border_width(2.0)
            .border_color(Rgba::rgb(56, 189, 248))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .border_shape(Some(&BoxShapeRes(cutout.clone())));
        tx.edit::<Interaction>(overlap).focusable(true).tab_index(Some(0));
        let mut sx = RowPatch::new();
        sx.set(Visual::OVERFLOW_X, Overflow::Visible);
        let mut fy = RowPatch::new();
        fy.set(Visual::OVERFLOW_Y, Overflow::Visible);
        tx.edit::<Responsive>(overlap).style_rules(Some(&StyleRules::new(vec![
            StyleRule::state(InteractionState::SELECTED, sx),
            StyleRule::state(InteractionState::FOCUS, fy),
        ])));

        // 4. Cutout border_shape + asymmetric per-side borders (top=6, right=4, bottom=2, left=8)
        //    + explicit clip_path + overflow:hidden.
        let explicit_asym = tx.create();
        let mut asym_bb = BoxBorders::EMPTY;
        asym_bb.set_side_width(0, 6.0);
        asym_bb.set_side_width(1, 4.0);
        asym_bb.set_side_width(2, 2.0);
        asym_bb.set_side_width(3, 8.0);
        tx.edit::<Layout>(explicit_asym).width(Length::points(220.0)).height(Length::points(120.0)).flex_shrink(0.0);
        tx.edit::<Visual>(explicit_asym)
            .background(Rgba::rgb(30, 41, 59))
            .border_color(Rgba::rgb(56, 189, 248))
            .box_borders(Some(&asym_bb))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .border_shape(Some(&BoxShapeRes(cutout.clone())))
            .clip_path(Some(&BoxShapeRes(BoxShape::rect(0.0))));

        // 4b. Partial border with BorderStyle::None right edge and 0px bottom edge (top=6, left=8).
        let explicit_none = tx.create();
        let mut none_bb = BoxBorders::EMPTY;
        none_bb.set_side_width(0, 6.0);
        none_bb.set_side_width(1, 5.0);
        none_bb.set_side_style(1, BorderStyle::None);
        none_bb.set_side_width(2, 0.0);
        none_bb.set_side_width(3, 8.0);
        tx.edit::<Layout>(explicit_none).width(Length::points(220.0)).height(Length::points(120.0)).flex_shrink(0.0);
        tx.edit::<Visual>(explicit_none)
            .background(Rgba::rgb(30, 41, 59))
            .border_color(Rgba::rgb(56, 189, 248))
            .box_borders(Some(&none_bb))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .border_shape(Some(&BoxShapeRes(cutout.clone())))
            .clip_path(Some(&BoxShapeRes(BoxShape::rect(0.0))));

        // 5. Absolute-px BoxShape::Path (220x120) + explicit clip_path + CSS-only `:focus { overflow: hidden }`.
        let explicit_path = tx.create();
        tx.edit::<Layout>(explicit_path).width(Length::points(220.0)).height(Length::points(120.0)).flex_shrink(0.0);
        tx.edit::<Visual>(explicit_path)
            .background(Rgba::rgb(30, 41, 59))
            .border_width(2.0)
            .border_color(Rgba::rgb(56, 189, 248))
            .overflow_x(Overflow::Visible)
            .overflow_y(Overflow::Visible)
            .border_shape(Some(&BoxShapeRes(abs_px_path)))
            .clip_path(Some(&BoxShapeRes(BoxShape::rect(0.0))));
        tx.edit::<Interaction>(explicit_path).focusable(true).tab_index(Some(0));
        let mut hide_patch = RowPatch::new();
        hide_patch.set(Visual::OVERFLOW_X, Overflow::Hidden);
        hide_patch.set(Visual::OVERFLOW_Y, Overflow::Hidden);
        tx.edit::<Responsive>(explicit_path).style_rules(Some(&StyleRules::new(vec![
            StyleRule::state(InteractionState::FOCUS, hide_patch),
        ])));

        // 6. Inherited RTL ancestor + second RTL destination for structural reparenting test.
        let rtl_parent = tx.create();
        let rtl_second = tx.create();
        let rtl_child = tx.create();
        tx.edit::<Layout>(rtl_parent).direction(Direction::Rtl).flex_shrink(0.0);
        tx.edit::<Layout>(rtl_second).direction(Direction::Rtl).flex_shrink(0.0);
        tx.edit::<Layout>(rtl_child).width(Length::points(220.0)).height(Length::points(120.0)).flex_shrink(0.0);
        let mut rtl_bb = BoxBorders::EMPTY;
        rtl_bb.logical_inline = true;
        rtl_bb.set_side_width(0, 4.0);
        rtl_bb.set_side_width(1, 2.0); // inline-end
        rtl_bb.set_side_width(2, 4.0);
        rtl_bb.set_side_width(3, 8.0); // inline-start
        tx.edit::<Visual>(rtl_child)
            .background(Rgba::rgb(30, 41, 59))
            .border_color(Rgba::rgb(56, 189, 248))
            .box_borders(Some(&rtl_bb))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .border_shape(Some(&BoxShapeRes(cutout)))
            .clip_path(Some(&BoxShapeRes(BoxShape::rect(0.0))));
        tx.set_children(rtl_parent, &[rtl_child]);

        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .flex_wrap(FlexWrap::Wrap)
            .column_gap(Length::points(24.0))
            .row_gap(Length::points(24.0));
        tx.set_children(NodeId::ROOT, &[outer, clipped, overlap, explicit_asym, explicit_none, explicit_path, rtl_parent, rtl_second]);
        tx.commit_into(&mut changes);
        (outer, inner, clipped, child, overlap, explicit_asym, explicit_none, explicit_path, rtl_parent, rtl_second, rtl_child)
    };

    backend.commit(&store, &changes).expect("mount edge-case shapes");
    wait_frames(3).await;

    let win = web_sys::window().expect("window");
    let doc = win.document().expect("document");

    // 1. Transparent nested shape does NOT inherit parent's --nv-bs-bg.
    let inner_el = query_node(&container, inner_transparent).expect("inner el");
    let inner_fo_div = inner_el
        .query_selector(":scope > [data-nv-shape-chrome=\"1\"] > foreignObject > div")
        .expect("q")
        .expect("inner fo div");
    assert_eq!(
        win.get_computed_style(&inner_fo_div).unwrap().unwrap().get_property_value("background-color").unwrap(),
        "rgba(0, 0, 0, 0)",
        "transparent nested custom shape must NOT inherit painted ancestor's --nv-bs-bg"
    );

    // 2. Real live `:focus` CSS state rule toggles linear-gradient + overflow:hidden on outer card.
    let outer_el = query_node(&container, outer_painted).expect("outer el");
    let outer_html = outer_el.dyn_ref::<web_sys::HtmlElement>().expect("html");
    let outer_fo_div = outer_el
        .query_selector(":scope > [data-nv-shape-chrome=\"1\"] > foreignObject > div")
        .expect("q")
        .expect("outer fo div");
    assert_eq!(
        win.get_computed_style(&outer_fo_div).unwrap().unwrap().get_property_value("background-color").unwrap(),
        "rgb(30, 41, 59)"
    );
    let _ = outer_html.focus();
    wait_frames(1).await;
    let outer_focus_cs = win.get_computed_style(&outer_el).unwrap().unwrap();
    assert_eq!(outer_focus_cs.get_property_value("overflow-x").unwrap(), "hidden");
    assert!(outer_focus_cs.get_property_value("clip-path").unwrap().starts_with("path("));
    assert!(outer_focus_cs.get_property_value("background-image").unwrap().contains("linear-gradient"));
    assert_eq!(outer_focus_cs.get_property_value("border-top-color").unwrap(), "rgb(56, 189, 248)");
    assert!(
        win.get_computed_style(&outer_fo_div).unwrap().unwrap().get_property_value("background-image").unwrap().contains("linear-gradient")
    );
    assert_eq!(
        win.get_computed_style(&inner_el).unwrap().unwrap().get_property_value("clip-path").unwrap(),
        "none",
        "nested transparent child must NOT inherit focused parent's overflow toggles"
    );
    let _ = outer_html.blur();
    wait_frames(1).await;
    assert_eq!(win.get_computed_style(&outer_el).unwrap().unwrap().get_property_value("clip-path").unwrap(), "none");

    // 3. Border-band child clip under overflow:hidden.
    let clipped_el = query_node(&container, clipped_card).expect("clipped el");
    let child_el = query_node(&container, border_band_child).expect("child el");
    let cr = clipped_el.get_bounding_client_rect();
    let band_hit = doc.element_from_point((cr.left() + 2.0) as f32, (cr.top() + 60.0) as f32);
    assert!(band_hit.as_ref().is_some_and(|el| el.is_same_node(Some(&clipped_el))));
    let inner_hit = doc.element_from_point((cr.left() + 20.0) as f32, (cr.top() + 60.0) as f32);
    assert!(inner_hit.as_ref().is_some_and(|el| el.is_same_node(Some(&child_el))));

    // 4. Overlapping single-axis overflow rules: clipped when 0 or 1 active, visible when BOTH active.
    let overlap_el = query_node(&container, overlap_card).expect("overlap el");
    let overlap_html = overlap_el.dyn_ref::<web_sys::HtmlElement>().expect("html");
    let overlap_fo = overlap_el.query_selector(":scope > [data-nv-shape-chrome=\"1\"] > foreignObject").unwrap().unwrap();
    let overlap_svg = overlap_el.query_selector(":scope > [data-nv-shape-chrome=\"1\"]").unwrap().unwrap();
    // Neither active -> clipped.
    assert!(win.get_computed_style(&overlap_el).unwrap().unwrap().get_property_value("clip-path").unwrap().starts_with("path("));
    // Only SELECTED (overflow-x:visible, overflow-y:hidden) -> still clipped!
    let _ = overlap_el.set_attribute("aria-selected", "true");
    wait_frames(1).await;
    assert!(
        win.get_computed_style(&overlap_el).unwrap().unwrap().get_property_value("clip-path").unwrap().starts_with("path("),
        "only X visible while Y stays hidden must remain clipped"
    );
    assert_eq!(win.get_computed_style(&overlap_fo).unwrap().unwrap().get_property_value("display").unwrap(), "none");
    // BOTH SELECTED + FOCUS -> both axes visible -> chrome flips to unclipped SVG fill mode!
    let _ = overlap_html.focus();
    wait_frames(1).await;
    let both_cs = win.get_computed_style(&overlap_el).unwrap().unwrap();
    assert_eq!(both_cs.get_property_value("clip-path").unwrap(), "none", "both axes visible must clear host clip-path");
    assert_eq!(both_cs.get_property_value("border-top-color").unwrap(), "rgba(0, 0, 0, 0)");
    assert_eq!(win.get_computed_style(&overlap_fo).unwrap().unwrap().get_property_value("display").unwrap(), "block");
    assert_eq!(win.get_computed_style(&overlap_svg).unwrap().unwrap().get_property_value("z-index").unwrap(), "-1");
    // Remove SELECTED (only FOCUS active: overflow-x:hidden, overflow-y:visible) -> back to clipped!
    let _ = overlap_el.remove_attribute("aria-selected");
    wait_frames(1).await;
    assert!(
        win.get_computed_style(&overlap_el).unwrap().unwrap().get_property_value("clip-path").unwrap().starts_with("path("),
        "only Y visible while X stays hidden must clip again"
    );
    let _ = overlap_html.blur();

    // 5. Asymmetric per-side borders (top=6, right=4, bottom=2, left=8) + cutout + explicit clip_path:
    //    even-odd ring paints exact per-side thickness (6/4/2/8px) inside [8..216] x [6..118].
    let asym_el = query_node(&container, explicit_asym_card).expect("asym el");
    assert_eq!(win.get_computed_style(&asym_el).unwrap().unwrap().get_property_value("border-top-color").unwrap(), "rgba(0, 0, 0, 0)");
    let asym_svg = asym_el.query_selector(":scope > [data-nv-shape-chrome=\"1\"]").unwrap().unwrap();
    let asym_svg_cs = win.get_computed_style(&asym_svg).unwrap().unwrap();
    assert_eq!(asym_svg_cs.get_property_value("left").unwrap(), "-8px");
    assert_eq!(asym_svg_cs.get_property_value("top").unwrap(), "-6px");
    assert!(asym_svg_cs.get_property_value("clip-path").unwrap().starts_with("path("));
    let asym_outer = asym_svg.query_selector("[data-nv-shape-outer=\"1\"]").unwrap().unwrap();
    let asym_pad = asym_svg.query_selector("[data-nv-shape-pad=\"1\"]").unwrap().unwrap();
    assert_eq!(win.get_computed_style(&asym_outer).unwrap().unwrap().get_property_value("display").unwrap(), "none");
    let asym_pad_cs = win.get_computed_style(&asym_pad).unwrap().unwrap();
    assert_ne!(asym_pad_cs.get_property_value("display").unwrap(), "none");
    assert_eq!(asym_pad_cs.get_property_value("fill").unwrap(), "rgb(56, 189, 248)");
    assert_eq!(asym_pad_cs.get_property_value("stroke").unwrap(), "none");
    let asym_d = asym_pad.get_attribute("d").unwrap_or_default();
    let (ring_outer_d, ring_inner_d) = split_ring_subpaths(&asym_d);
    let (ox0, ox1, oy0, oy1, pts) = parse_path_xy_bounds(ring_outer_d);
    let (ix0, ix1, iy0, iy1, _) = parse_path_xy_bounds(ring_inner_d);
    assert!((ox0 - 8.0).abs() < 0.5 && (ox1 - 216.0).abs() < 0.5 && (oy0 - 6.0).abs() < 0.5 && (oy1 - 118.0).abs() < 0.5);
    assert!(((iy0 - oy0) - 6.0).abs() < 0.5 && ((ox1 - ix1) - 4.0).abs() < 0.5 && ((oy1 - iy1) - 2.0).abs() < 0.5 && ((ix0 - ox0) - 8.0).abs() < 0.5, "exact 6/4/2/8px ring thickness");
    assert!(!pts.iter().any(|&(x, y)| (x - 8.0).abs() < 1.0 && (y - 6.0).abs() < 1.0), "top-left corner must be cut out");
    assert!(pts.iter().any(|&(x, y)| x > 12.0 && x < 42.0 && y > 10.0 && y < 40.0), "cutout arc geometry must be present");

    // 5b. BorderStyle::None right edge & 0px bottom edge must paint 0px on right and bottom!
    let none_el = query_node(&container, explicit_none_card).expect("none el");
    let none_pad = none_el.query_selector(":scope > [data-nv-shape-chrome=\"1\"] > [data-nv-shape-pad=\"1\"]").unwrap().unwrap();
    let none_d = none_pad.get_attribute("d").unwrap_or_default();
    let (no_d, ni_d) = split_ring_subpaths(&none_d);
    let (nx0, nx1, ny0, ny1, _) = parse_path_xy_bounds(no_d);
    let (nix0, nix1, niy0, niy1, _) = parse_path_xy_bounds(ni_d);
    assert!(((niy0 - ny0) - 6.0).abs() < 0.5 && ((nix0 - nx0) - 8.0).abs() < 0.5, "top=6px and left=8px painted");
    assert!((nx1 - nix1).abs() < 0.5 && (ny1 - niy1).abs() < 0.5, "BorderStyle::None right and 0px bottom must paint 0px");

    // 6. Absolute-px BoxShape::Path (220x120) + explicit clip_path + CSS-only `:focus { overflow: hidden }`.
    let path_el = query_node(&container, explicit_path_card).expect("path el");
    let path_html = path_el.dyn_ref::<web_sys::HtmlElement>().expect("html");
    if nativeview_backend_web::web_caps().has(nativeview_backend_web::WebCap::BorderShapePath) {
        assert!(path_el.query_selector(":scope > [data-nv-shape-chrome=\"1\"]").unwrap().is_none());
        let pcs = win.get_computed_style(&path_el).unwrap().unwrap();
        assert_eq!(pcs.get_property_value("overflow-x").unwrap(), "visible");
        assert!(pcs.get_property_value("clip-path").unwrap().starts_with("inset("));
        assert_eq!(pcs.get_property_value("border-top-color").unwrap(), "rgb(56, 189, 248)");
        assert!(pcs.get_property_value("border-shape").unwrap().starts_with("path("));
        let _ = path_html.focus(); wait_frames(1).await;
        let fcs = win.get_computed_style(&path_el).unwrap().unwrap();
        assert_eq!(fcs.get_property_value("overflow-x").unwrap(), "hidden");
        assert!(fcs.get_property_value("clip-path").unwrap().starts_with("inset("));
        assert!(fcs.get_property_value("border-shape").unwrap().starts_with("path("));
        let _ = path_html.blur();
    } else {
        let path_svg = path_el.query_selector(":scope > [data-nv-shape-chrome=\"1\"]").unwrap().unwrap();
        let (p_outer, p_pad) = (path_svg.query_selector("[data-nv-shape-outer=\"1\"]").unwrap().unwrap(), path_svg.query_selector("[data-nv-shape-pad=\"1\"]").unwrap().unwrap());
        let unfocused_clip = win.get_computed_style(&path_svg).unwrap().unwrap().get_property_value("clip-path").unwrap();
        assert_ne!(win.get_computed_style(&p_outer).unwrap().unwrap().get_property_value("display").unwrap(), "none");
        assert_eq!(win.get_computed_style(&p_pad).unwrap().unwrap().get_property_value("display").unwrap(), "none");
        let (pox0, pox1, poy0, poy1, _) = parse_path_xy_bounds(&p_outer.get_attribute("d").unwrap_or_default());
        assert!((pox0 - 0.0).abs() < 0.5 && (pox1 - 220.0).abs() < 0.5 && (poy0 - 0.0).abs() < 0.5 && (poy1 - 120.0).abs() < 0.5);
        let _ = path_html.focus(); wait_frames(1).await;
        let focused_clip = win.get_computed_style(&path_svg).unwrap().unwrap().get_property_value("clip-path").unwrap();
        assert!(focused_clip.starts_with("path(") && focused_clip != unfocused_clip);
        assert_eq!(win.get_computed_style(&p_outer).unwrap().unwrap().get_property_value("display").unwrap(), "none");
        let p_pad_cs = win.get_computed_style(&p_pad).unwrap().unwrap();
        assert_ne!(p_pad_cs.get_property_value("display").unwrap(), "none");
        assert_eq!(p_pad_cs.get_property_value("stroke").unwrap(), "rgb(56, 189, 248)");
        let (px0, px1, py0, py1, _) = parse_path_xy_bounds(&p_pad.get_attribute("d").unwrap_or_default());
        assert!((px0 - 2.0).abs() < 0.5 && (px1 - 218.0).abs() < 0.5 && (py0 - 2.0).abs() < 0.5 && (py1 - 118.0).abs() < 0.5);
        let _ = path_html.blur();
    }

    // 7. Inherited RTL logical borders (start=8, end=2): initially right=8 / left=2; flipping
    //    ancestor to LTR flips to left=8 / right=2; reparenting into an RTL ancestor flips back!
    let rtl_el = query_node(&container, rtl_logical_card).expect("rtl el");
    let rtl_pad = rtl_el.query_selector(":scope > [data-nv-shape-chrome=\"1\"] > [data-nv-shape-pad=\"1\"]").unwrap().unwrap();
    let rtl_d = rtl_pad.get_attribute("d").unwrap_or_default();
    let (ro_d, ri_d) = split_ring_subpaths(&rtl_d);
    let (rx0, rx1, _, _, _) = parse_path_xy_bounds(ro_d);
    let (rix0, rix1, _, _, _) = parse_path_xy_bounds(ri_d);
    assert!(((rix0 - rx0) - 2.0).abs() < 0.5 && ((rx1 - rix1) - 8.0).abs() < 0.5);

    { let mut tx = store.tx(); tx.edit::<Layout>(rtl_host).direction(Direction::Ltr); tx.commit_into(&mut changes); }
    backend.commit(&store, &changes).expect("flip ancestor dir to LTR");
    wait_frames(2).await;
    let ltr_d = rtl_pad.get_attribute("d").unwrap_or_default();
    let (lo_d, li_d) = split_ring_subpaths(&ltr_d);
    let ((lx0, lx1, _, _, _), (lix0, lix1, _, _, _)) = (parse_path_xy_bounds(lo_d), parse_path_xy_bounds(li_d));
    assert!(((lix0 - lx0) - 8.0).abs() < 0.5 && ((lx1 - lix1) - 2.0).abs() < 0.5);
    // Reparent rtl_logical_card from LTR rtl_host into RTL rtl_dest without touching its rows.
    { let mut tx = store.tx(); tx.set_children(rtl_host, &[]); tx.set_children(rtl_dest, &[rtl_logical_card]); tx.commit_into(&mut changes); }
    backend.commit(&store, &changes).expect("reparent into RTL ancestor");
    wait_frames(2).await;
    let rep_d = rtl_pad.get_attribute("d").unwrap_or_default();
    let (po_d, pi_d) = split_ring_subpaths(&rep_d);
    let ((px0, px1, _, _, _), (pix0, pix1, _, _, _)) = (parse_path_xy_bounds(po_d), parse_path_xy_bounds(pi_d));
    assert!(((pix0 - px0) - 2.0).abs() < 0.5 && ((px1 - pix1) - 8.0).abs() < 0.5, "reparenting into RTL ancestor must resync logical borders");

    drop(backend);
    container.remove();
}
