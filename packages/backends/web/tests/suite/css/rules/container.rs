//! CSS `@container` emission: condition parity with the native `ContainerQuery::matches`,
//! `container-type` emission, and the `nv-m < nv-cq < nv-st*` cascade-layer contract.

use nativeview_backend_web::media_css::{
    write_container_css_condition, write_named_container_css_condition,
};
use nativeview_backend_web::patch_css::write_row_patch_view_decls;
use nativeview_backend_web::{NV_BASE_RESET_CSS, WebBackend};
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, RowPatch};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::{ContainerEnv, ContainerQuery};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{ContainerType, Display, Layout, Responsive};

/// Evaluates one emitted range clause (`(Apx <= f)`, `(f < Bpx)`, `(Apx <= f < Bpx)`) against
/// `value` the way a browser does.
fn eval_clause(clause: &str, value: f32) -> bool {
    let inner = clause.trim_start_matches('(').trim_end_matches(')');
    let px = |t: &str| t.trim().trim_end_matches("px").parse::<f32>().expect("px");
    let (lower, rest) = match inner.split_once(" <= ") {
        Some((l, r)) => (Some(px(l)), r),
        None => (None, inner),
    };
    let upper = rest.split_once(" < ").map(|(_, u)| px(u));
    lower.is_none_or(|l| value >= l) && upper.is_none_or(|u| value < u)
}

/// CSS Conditional 5 §5.4: a query touching height resolves against the nearest `size`
/// container; width-only queries against the nearest container.
fn eval_condition(condition: &str, env: &ContainerEnv) -> bool {
    let clauses: Vec<&str> = condition.split(" and ").collect();
    let (w, h) = if clauses.iter().any(|c| c.contains("height")) {
        match env.size_pt {
            Some((w, h)) => (Some(w), Some(h)),
            None => return false,
        }
    } else {
        (env.inline_pt, None)
    };
    clauses.iter().all(|c| {
        let v = if c.contains("height") { h } else { w };
        v.is_some_and(|v| eval_clause(c, v))
    })
}

#[test]
fn container_conditions_use_range_syntax_and_match_native_evaluation() {
    let mut out = String::new();
    assert!(write_container_css_condition(&ContainerQuery::max_width(479), &mut out));
    assert_eq!(out, "(width < 480px)");
    out.clear();
    assert!(write_container_css_condition(
        &ContainerQuery::width_range(320, 639).and_min_height(200),
        &mut out
    ));
    assert_eq!(out, "(320px <= width < 640px) and (200px <= height)");
    out.clear();
    assert!(!write_container_css_condition(&ContainerQuery::EMPTY, &mut out));
    assert!(!write_container_css_condition(&ContainerQuery::width_range(9, 3), &mut out));
    assert!(out.is_empty());

    // Deterministic LCG fuzz over continuous sizes and every bound's `edge ± ε`, all four bounds,
    // and nested `inline-size`-in-`size` envs: CSS and native agree everywhere.
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = |m: u32| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        ((seed >> 33) as u32) % m
    };
    let mut checked = 0usize;
    for _ in 0..4_000 {
        let mut q = ContainerQuery::EMPTY;
        let mut edges = Vec::new();
        for (bit, set) in [
            (0, ContainerQuery::and_min_width as fn(ContainerQuery, u16) -> ContainerQuery),
            (1, ContainerQuery::and_max_width),
            (2, ContainerQuery::and_min_height),
            (3, ContainerQuery::and_max_height),
        ] {
            if next(2) == 0 {
                let px = next(800) as u16 + if bit % 2 == 1 { 300 } else { 0 };
                q = set(q, px);
                edges.push(f32::from(px) + if bit % 2 == 1 { 1.0 } else { 0.0 });
            }
        }
        if !q.is_valid() {
            continue;
        }
        let mut cond = String::new();
        assert!(write_container_css_condition(&q, &mut cond));
        let mut sizes = vec![next(1_200_000) as f32 / 1000.0];
        for e in &edges {
            sizes.extend([*e, e - 0.001, e - 0.5, e + 0.001, e.next_down(), e.next_up()]);
        }
        for &w in &sizes {
            for &hgt in &sizes {
                for env in [
                    ContainerEnv::inline_size(w),
                    ContainerEnv::size(w, hgt),
                    ContainerEnv::size(w, hgt).nested(ContainerType::InlineSize, hgt, 0.0),
                ] {
                    assert_eq!(eval_condition(&cond, &env), q.matches(&env), "{cond} at {env:?}");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 50_000, "fuzz must exercise many edges: {checked}");
}

#[test]
fn container_type_and_container_rules_emit_layered_css() {
    // `nv-cq` is declared after `nv-m` and before every state tier: `@container` beats
    // `@media` and loses to `:hover` regardless of sheet or insertion order.
    let decl_end = NV_BASE_RESET_CSS.find(';').expect("layer declaration");
    assert_eq!(
        &NV_BASE_RESET_CSS[..decl_end],
        "@layer nv-base,nv-s,nv-m,nv-cq,nv-mcq,nv-st0,nv-st0-m,nv-st0-cq,nv-st0-mcq,nv-st1,nv-st1-m,nv-st1-cq,nv-st1-mcq,nv-st2,nv-st2-m,nv-st2-cq,nv-st2-mcq,nv-st3,nv-st3-m,nv-st3-cq,nv-st3-mcq,nv-st4,nv-st4-m,nv-st4-cq,nv-st4-mcq,nv-st5,nv-st5-m,nv-st5-cq,nv-st5-mcq,nv-st6,nv-st6-m,nv-st6-cq,nv-st6-mcq,nv-st7,nv-st7-m,nv-st7-cq,nv-st7-mcq,nv-st8,nv-st8-m,nv-st8-cq,nv-st8-mcq"
    );

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let card = tx.create();
    let title = tx.create();
    tx.set_children(NodeId::ROOT, &[card]);
    tx.set_children(card, &[title]);
    tx.edit::<Layout>(card)
        .container_type(ContainerType::InlineSize)
        .width(Length::percent(100.0));
    tx.edit::<Responsive>(title).style_rules(Some(&StyleRules::new(vec![
        StyleRule::media(MediaQuery::min_width(900), RowPatch::new().opacity(0.5)),
        StyleRule::container(ContainerQuery::min_width(480), RowPatch::new().opacity(0.75)),
    ])));
    tx.commit_into(&mut ChangeSet::default());

    let ssr = WebBackend::new().render_ssr(&store);
    let css = &ssr.style_css;
    assert!(css.contains("container-type:inline-size;"), "{css}");
    let media = css.find("@layer nv-m{@media (900px <= width)").expect("media layer");
    let cq_prefix = match nativeview_backend_web::CssClassNaming::default() {
        nativeview_backend_web::CssClassNaming::Readable => "nv-cq-",
        nativeview_backend_web::CssClassNaming::Compact => "_q",
    };
    let container_needle = format!("@layer nv-cq{{@container (480px <= width){{.{cq_prefix}");
    let container = css.find(&container_needle).expect("container layer");
    assert!(media < container, "{css}");
    assert!(ssr.html.contains(cq_prefix), "querying node carries its rule class: {}", ssr.html);
}

#[test]
fn row_patch_container_type_emits_declaration() {
    let mut words = Vec::new();
    assert!(RowPatch::new().container_size().write_words(&mut words));
    let mut decls = String::new();
    write_row_patch_view_decls(nativeview_store::RowPatchView::from_validated_words(&words), None, &mut decls);
    assert_eq!(decls, "container-type:size;");
}

#[test]
fn container_rules_never_set_display_on_contents_nodes() {
    // Same static rule as native layout: `display` declarations of `@container` rules are dropped
    // on nodes that are (or via `@media` may become) `display: contents`; other declarations stay.
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let (contents, boxed) = (tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[contents, boxed]);
    tx.edit::<Layout>(contents).display(Display::Contents);
    for id in [contents, boxed] {
        tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(vec![
            StyleRule::container(
                ContainerQuery::min_width(10),
                RowPatch::new().display(Display::Grid).opacity(0.5),
            ),
        ])));
    }
    tx.commit_into(&mut ChangeSet::default());
    let css = WebBackend::new().render_ssr(&store).style_css;
    assert!(css.contains("{display:grid;opacity:0.5;}"), "{css}");
    assert!(css.contains("{opacity:0.5;}"), "contents node keeps non-display decls: {css}");
}

#[test]
fn named_containers_and_container_units_emit_valid_injection_free_css() {
    let mut cond = String::new();
    assert!(write_named_container_css_condition(
        Some("sidebar"),
        &ContainerQuery::min_width(480),
        &mut cond
    ));
    assert_eq!(cond, "sidebar (480px <= width)");
    cond.clear();
    assert!(!write_named_container_css_condition(
        Some("bad;color:red"),
        &ContainerQuery::min_width(480),
        &mut cond
    ));
    assert!(cond.is_empty());

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let shell = tx.create();
    let bad_named = tx.create();
    let card = tx.create();
    tx.set_children(NodeId::ROOT, &[shell, bad_named]);
    tx.set_children(shell, &[card]);
    tx.edit::<Layout>(shell)
        .container_type(ContainerType::InlineSize)
        .width(Length::points(600.0));
    tx.edit::<Responsive>(shell).container_name("sidebar");
    // Malicious container-name must never be emitted into CSS.
    tx.edit::<Layout>(bad_named).container_type(ContainerType::Size);
    tx.edit::<Responsive>(bad_named).container_name("evil{color:red}");
    tx.edit::<Layout>(card)
        .width(Length::cqw(50.0))
        .height(Length::cqh(25.0))
        .padding_left(Length::cqi(10.0))
        .padding_top(Length::cqb(5.0));
    tx.edit::<Responsive>(card).style_rules(Some(&StyleRules::new(vec![
        StyleRule::named_container(
            "sidebar",
            ContainerQuery::min_width(480),
            RowPatch::new().width(nativeview_abi::Dimension::Cqw(75.0)).opacity(0.8),
        ),
    ])));
    tx.commit_into(&mut ChangeSet::default());

    let ssr = WebBackend::new().render_ssr(&store);
    let css = &ssr.style_css;
    assert!(css.contains("container-name:sidebar;"), "{css}");
    assert!(!css.contains("evil"), "XSS container-name must be stripped: {css}");
    assert!(css.contains("width:50cqw;"), "{css}");
    assert!(css.contains("height:25cqh;"), "{css}");
    assert!(css.contains("padding-top:5cqb;"), "{css}");
    assert!(css.contains("padding-left:10cqi;"), "{css}");
    assert!(
        css.contains("@layer nv-cq{@container sidebar (480px <= width){."),
        "named @container must emit into nv-cq layer: {css}"
    );
    assert!(css.contains("{width:75cqw;opacity:0.8;}"), "{css}");
}

#[test]
fn container_patch_edges_and_base_auto_margins_emit_exact_units() {
    let mut patch = RowPatch::new();
    patch.set(Layout::PADDING_LEFT, Length::cqi(10.0));
    patch.set(Layout::PADDING_RIGHT, Length::percent(4.0));
    patch.set(Layout::MARGIN_TOP, Length::cqb(5.0));
    patch.set(Layout::MARGIN_LEFT, Length::AUTO);
    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    let mut decls = String::new();
    write_row_patch_view_decls(
        nativeview_store::RowPatchView::from_validated_words(&words),
        None,
        &mut decls,
    );
    assert_eq!(
        decls,
        "padding-right:4%;padding-left:10cqi;margin-top:5cqb;margin-left:auto;"
    );

    // Base row combining `cqb` margin with `margin: auto` must preserve `auto`.
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let box_node = tx.create();
    tx.set_children(NodeId::ROOT, &[box_node]);
    tx.edit::<Layout>(box_node)
        .margin_top(Length::cqb(5.0))
        .margin_left(Length::AUTO)
        .margin_right(Length::AUTO);
    tx.commit_into(&mut ChangeSet::default());
    let css = WebBackend::new().render_ssr(&store).style_css;
    assert!(css.contains("margin-top:5cqb;"), "{css}");
    assert!(css.contains("margin-left:auto;"), "{css}");
    assert!(css.contains("margin-right:auto;"), "{css}");
}
