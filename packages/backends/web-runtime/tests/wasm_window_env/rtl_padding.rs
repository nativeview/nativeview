//! Live headless-Chrome tests for:
//! - Finding #1: sub-millipixel insets/deltas and negative non-point `Length` in directional `calc()`
//! - Finding #2: CSS-only ancestor `direction` patches propagating `--nv-rtl` to `Direction::Inherit`
//!   descendants (both LTR -> RTL and `dir="rtl"` -> CSS-only LTR override)
//! - Finding #3: composed horizontal padding (`--nv-pl`/`--nv-pr`/`--nv-pil`/`--nv-pxl`/`--nv-pxr`)
//!   across base + `@container` patches for all 4 combinations and multi-rule stacking

use nativeview_backend_web::css::patch::write_row_patch_view_decls;
use nativeview_backend_web::{write_store_node_css, WebBackend, NV_BASE_RESET_CSS};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, RowPatch, RowPatchView};
use nativeview_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nativeview_tables::tables::{
    register_core_tables, ContainerType, DebugId, Direction, Layout, Responsive,
};
use wasm_bindgen_test::wasm_bindgen_test;

fn computed_pad(win: &web_sys::Window, el: &web_sys::Element) -> (String, String) {
    let cs = win.get_computed_style(el).expect("cs").expect("decl");
    (
        cs.get_property_value("padding-left").expect("pl"),
        cs.get_property_value("padding-right").expect("pr"),
    )
}

#[wasm_bindgen_test]
fn directional_padding_calc_sub_millipixel_negative_and_ancestor_nv_rtl_in_live_chrome() {
    register_core_tables();
    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");

    let mut store = NodeStore::new();
    let (phys_pct, inh_pct, sub_px, neg_pct) = {
        let mut tx = store.tx();
        let a = tx.create();
        tx.edit::<Layout>(a)
            .padding_left(Length::percent(10.0))
            .padding_phys_left(59.0);
        let b = tx.create();
        tx.edit::<Layout>(b)
            .padding_left(Length::percent(10.0))
            .padding_right(Length::points(4.0))
            .padding_inline_logical(true)
            .padding_phys_left(59.0);
        let c = tx.create();
        tx.edit::<Layout>(c)
            .padding_left(Length::percent(10.0))
            .padding_phys_left(0.0004);
        let d = tx.create();
        tx.edit::<Layout>(d)
            .padding_left(Length::percent(-10.0))
            .padding_phys_left(59.0);
        tx.set_children(NodeId::ROOT, &[a, b, c, d]);
        tx.commit_into(&mut ChangeSet::default());
        (a, b, c, d)
    };

    let (mut css_a, mut css_b, mut css_c, mut css_d) =
        (String::new(), String::new(), String::new(), String::new());
    write_store_node_css(&store, phys_pct, false, &mut css_a);
    write_store_node_css(&store, inh_pct, false, &mut css_b);
    write_store_node_css(&store, sub_px, false, &mut css_c);
    write_store_node_css(&store, neg_pct, false, &mut css_d);

    let emit_dir_patch = |dir: Direction| -> String {
        let mut words = Vec::new();
        RowPatch::new().set(Layout::DIRECTION, dir).write_words(&mut words);
        let mut out = String::new();
        write_row_patch_view_decls(RowPatchView::from_words(&words).expect("patch"), None, &mut out);
        out
    };
    let patch_rtl = emit_dir_patch(Direction::Rtl);
    let patch_ltr = emit_dir_patch(Direction::Ltr);

    let style = doc.create_element("style").expect("style");
    style.set_text_content(Some(&format!(
        "{NV_BASE_RESET_CSS}\
         @layer nv-s {{ .t-a{{{css_a}}} .t-b{{{css_b}}} .t-c{{{css_c}}} .t-d{{{css_d}}} }}\
         @layer nv-m {{ .t-rtl{{{patch_rtl}}} .t-ltr{{{patch_ltr}}} }}"
    )));
    body.append_child(&style).expect("append style");

    let host = doc.create_element("div").expect("host");
    host.set_attribute("style", "width:200px;").expect("width");
    let el_a = doc.create_element("div").expect("a");
    el_a.set_class_name("nv t-a");
    let el_c = doc.create_element("div").expect("c");
    el_c.set_class_name("nv t-c");
    let el_d = doc.create_element("div").expect("d");
    el_d.set_class_name("nv t-d");

    // Ancestor flips direction via CSS-only class while `el_b` stays `Direction::Inherit`.
    let anc = doc.create_element("div").expect("ancestor");
    anc.set_class_name("nv");
    let el_b = doc.create_element("div").expect("b");
    el_b.set_class_name("nv t-b");
    anc.append_child(&el_b).expect("append b");

    host.append_child(&el_a).expect("append a");
    host.append_child(&el_c).expect("append c");
    host.append_child(&el_d).expect("append d");
    host.append_child(&anc).expect("append anc");
    body.append_child(&host).expect("append host");

    // 10% of 200px = 20px; 20px + 59px = 79px.
    assert_eq!(computed_pad(&window, &el_a).0, "79px");
    // Finding #1A: sub-millipixel 0.0004 inset snaps cleanly instead of emitting invalid `calc(10% + 0)`.
    assert_eq!(computed_pad(&window, &el_c).0, "20px");
    // Finding #1B: negative percent (-10%) + 59px inset clamps negative padding to 0 -> 59px (not 39px).
    assert_eq!(computed_pad(&window, &el_d).0, "59px");

    // Finding #2 (LTR -> CSS-only ancestor RTL -> back to LTR):
    // Default LTR: left = 10%(20) + 59 = 79px, right = 4px.
    assert_eq!(computed_pad(&window, &el_b), ("79px".into(), "4px".into()));

    // Ancestor gets CSS-only `.t-rtl` (`direction:rtl;--nv-rtl:1;`), NO HTML `dir` attribute:
    // Direction::Inherit child `.t-b` MUST inherit `--nv-rtl:1` -> left = 4 + 59 = 63px, right = 20px.
    anc.set_class_name("nv t-rtl");
    assert_eq!(computed_pad(&window, &el_b), ("63px".into(), "20px".into()));

    // Removing `.t-rtl` from ancestor flips child back to LTR.
    anc.set_class_name("nv");
    assert_eq!(computed_pad(&window, &el_b), ("79px".into(), "4px".into()));

    // Finding #2 (HTML `dir="rtl"` -> CSS-only ancestor LTR override):
    host.set_attribute("dir", "rtl").expect("set dir=rtl");
    assert_eq!(computed_pad(&window, &el_b), ("63px".into(), "20px".into()));

    // Ancestor sets CSS-only `.t-ltr` (`direction:ltr;--nv-rtl:0;`) WITHOUT HTML `dir="ltr"`:
    // Direction::Inherit child `.t-b` MUST inherit `--nv-rtl:0` (not be overridden by `:dir(rtl)`!).
    anc.set_class_name("nv t-ltr");
    assert_eq!(computed_pad(&window, &el_b), ("79px".into(), "4px".into()));

    // Removing `.t-ltr` restores inherited HTML `dir="rtl"`.
    anc.set_class_name("nv");
    assert_eq!(computed_pad(&window, &el_b), ("63px".into(), "20px".into()));

    // Explicit HTML `dir="ltr"` boundary on ancestor also resets `--nv-rtl` for descendants.
    anc.set_attribute("dir", "ltr").expect("set dir=ltr");
    assert_eq!(computed_pad(&window, &el_b), ("79px".into(), "4px".into()));

    // HTML `dir="auto"` boundaries propagate resolved directionality via `--nv-rtl`.
    anc.set_attribute("dir", "auto").expect("set dir=auto");
    anc.set_text_content(Some("\u{05e9}\u{05dc}\u{05d5}\u{05dd}"));
    anc.append_child(&el_b).expect("re-append b");
    assert_eq!(computed_pad(&window, &el_b), ("63px".into(), "20px".into()));

    anc.set_text_content(Some("Hello"));
    anc.append_child(&el_b).expect("re-append b");
    assert_eq!(computed_pad(&window, &el_b), ("79px".into(), "4px".into()));

    // Rich-span backdrop (`[data-nv-spans-backdrop="1"]`) inside `dir="rtl"` + CSS-only `.t-ltr`
    // ancestor inherits `--nv-rtl:0` (not overridden by `:dir(rtl)`).
    anc.remove_attribute("dir").expect("rm dir");
    anc.set_text_content(None);
    anc.set_class_name("nv t-ltr");
    let backdrop = doc.create_element("div").expect("backdrop");
    backdrop.set_attribute("data-nv-spans-backdrop", "1").expect("backdrop attr");
    backdrop.set_attribute("style", &css_b).expect("backdrop style");
    anc.append_child(&backdrop).expect("append backdrop");
    assert_eq!(computed_pad(&window, &backdrop), ("79px".into(), "4px".into()));

    host.remove();
    style.remove();
}

#[wasm_bindgen_test]
fn composed_conditional_padding_matches_cascade_for_all_patch_combinations_in_live_chrome() {
    register_core_tables();
    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let container = tx.create();
        tx.edit::<Layout>(container).container_type(ContainerType::InlineSize);
        tx.edit::<DebugId>(container).test_id("cq-host");

        // (a) Base logical padding + @container patch setting PADDING_PHYS_LEFT only.
        let case_a = tx.create();
        tx.edit::<DebugId>(case_a).test_id("case-a");
        tx.edit::<Layout>(case_a)
            .padding_left(Length::points(16.0))
            .padding_right(Length::points(4.0))
            .padding_inline_logical(true);
        let mut patch_a = RowPatch::new();
        patch_a.set(Layout::PADDING_PHYS_LEFT, 59.0);
        tx.edit::<Responsive>(case_a).container_rules(Some(&ContainerRules::new(vec![
            ContainerRule::new(ContainerQuery::min_width(600), patch_a),
        ])));

        // (b) Base padding + base padding_phys_left + @container patch clearing PADDING_PHYS_LEFT = 0.
        let case_b = tx.create();
        tx.edit::<DebugId>(case_b).test_id("case-b");
        tx.edit::<Layout>(case_b)
            .padding_left(Length::points(16.0))
            .padding_phys_left(59.0);
        let mut patch_b = RowPatch::new();
        patch_b.set(Layout::PADDING_PHYS_LEFT, 0.0);
        tx.edit::<Responsive>(case_b).container_rules(Some(&ContainerRules::new(vec![
            ContainerRule::new(ContainerQuery::min_width(600), patch_b),
        ])));

        // (c) Base padding + base padding_phys_left + @container patch overriding PADDING_LEFT only.
        let case_c = tx.create();
        tx.edit::<DebugId>(case_c).test_id("case-c");
        tx.edit::<Layout>(case_c)
            .padding_left(Length::points(16.0))
            .padding_phys_left(59.0);
        let mut patch_c = RowPatch::new();
        patch_c.set(Layout::PADDING_LEFT, Length::points(24.0));
        tx.edit::<Responsive>(case_c).container_rules(Some(&ContainerRules::new(vec![
            ContainerRule::new(ContainerQuery::min_width(600), patch_c),
        ])));

        // (d) Base physical padding + @container patch toggling PADDING_INLINE_LOGICAL + PADDING_LEFT.
        let case_d = tx.create();
        tx.edit::<DebugId>(case_d).test_id("case-d");
        tx.edit::<Layout>(case_d)
            .padding_left(Length::points(16.0))
            .padding_right(Length::points(4.0));
        let mut patch_d = RowPatch::new();
        patch_d
            .set(Layout::PADDING_INLINE_LOGICAL, true)
            .set(Layout::PADDING_LEFT, Length::points(20.0));
        tx.edit::<Responsive>(case_d).container_rules(Some(&ContainerRules::new(vec![
            ContainerRule::new(ContainerQuery::min_width(600), patch_d),
        ])));

        // (e) Stacked rules: >=500px sets PADDING_LEFT=10%, >=700px clears PADDING_PHYS_LEFT=0.
        let case_e = tx.create();
        tx.edit::<DebugId>(case_e).test_id("case-e");
        tx.edit::<Layout>(case_e)
            .padding_left(Length::points(16.0))
            .padding_phys_left(59.0);
        let mut patch_e1 = RowPatch::new();
        patch_e1.set(Layout::PADDING_LEFT, Length::percent(10.0));
        let mut patch_e2 = RowPatch::new();
        patch_e2.set(Layout::PADDING_PHYS_LEFT, 0.0);
        tx.edit::<Responsive>(case_e).container_rules(Some(&ContainerRules::new(vec![
            ContainerRule::new(ContainerQuery::min_width(500), patch_e1),
            ContainerRule::new(ContainerQuery::min_width(700), patch_e2),
        ])));

        tx.set_children(container, &[case_a, case_b, case_c, case_d, case_e]);
        tx.set_children(NodeId::ROOT, &[container]);
        tx.commit_into(&mut changes);
    }

    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);

    let style = doc.create_element("style").expect("style");
    style.set_text_content(Some(&format!("{}{}", ssr.base_css, ssr.style_css)));
    body.append_child(&style).expect("append style");

    let wrap = doc.create_element("div").expect("wrap");
    wrap.set_inner_html(&ssr.html);
    body.append_child(&wrap).expect("append wrap");

    let cq_host = wrap
        .query_selector("[data-testid=\"cq-host\"]")
        .expect("q")
        .expect("cq-host");
    let el_a = wrap.query_selector("[data-testid=\"case-a\"]").expect("q").expect("a");
    let el_b = wrap.query_selector("[data-testid=\"case-b\"]").expect("q").expect("b");
    let el_c = wrap.query_selector("[data-testid=\"case-c\"]").expect("q").expect("c");
    let el_d = wrap.query_selector("[data-testid=\"case-d\"]").expect("q").expect("d");
    let el_e = wrap.query_selector("[data-testid=\"case-e\"]").expect("q").expect("e");

    // 1. Narrow container (300px) in LTR: base styles only.
    cq_host.set_attribute("style", "width:300px;").expect("w300");
    assert_eq!(computed_pad(&window, &el_a), ("16px".into(), "4px".into()));
    assert_eq!(computed_pad(&window, &el_b), ("75px".into(), "0px".into()));
    assert_eq!(computed_pad(&window, &el_c), ("75px".into(), "0px".into()));
    assert_eq!(computed_pad(&window, &el_d), ("16px".into(), "4px".into()));
    assert_eq!(computed_pad(&window, &el_e), ("75px".into(), "0px".into()));

    // 2. Wide container (640px) in LTR: >=600px patches active (>=500px active on case-e).
    cq_host.set_attribute("style", "width:640px;").expect("w640");
    assert_eq!(computed_pad(&window, &el_a), ("75px".into(), "4px".into()));
    assert_eq!(computed_pad(&window, &el_b), ("16px".into(), "0px".into()));
    assert_eq!(computed_pad(&window, &el_c), ("83px".into(), "0px".into()));
    assert_eq!(computed_pad(&window, &el_d), ("20px".into(), "4px".into()));
    // 10% of 640px = 64px; 64px + 59px = 123px.
    assert_eq!(computed_pad(&window, &el_e), ("123px".into(), "0px".into()));

    // 3. Extra-wide container (800px) in LTR: both >=500px (10%) and >=700px (phys=0) compose -> 80px.
    cq_host.set_attribute("style", "width:800px;").expect("w800");
    assert_eq!(computed_pad(&window, &el_e), ("80px".into(), "0px".into()));

    // 4. RTL container at 300px vs 640px verifies logical swap on (a) and (d).
    cq_host.set_attribute("dir", "rtl").expect("dir=rtl");
    cq_host.set_attribute("style", "width:300px;").expect("w300 rtl");
    assert_eq!(computed_pad(&window, &el_a), ("4px".into(), "16px".into()));
    assert_eq!(computed_pad(&window, &el_d), ("16px".into(), "4px".into()));

    cq_host.set_attribute("style", "width:640px;").expect("w640 rtl");
    // (a) RTL + phys_left=59 -> left = 4 + 59 = 63px, right = 16px.
    assert_eq!(computed_pad(&window, &el_a), ("63px".into(), "16px".into()));
    // (d) RTL + logical=true + start=20px (end stays 4px) -> left = 4px, right = 20px.
    assert_eq!(computed_pad(&window, &el_d), ("4px".into(), "20px".into()));

    wrap.remove();
    style.remove();
}
