//! CSS `@container` emission: condition parity with the native `ContainerQuery::matches`,
//! `container-type` emission, and the `nve-m < nve-cq < nve-st*` cascade-layer contract.

use nve_backend_web::media_css::write_container_css_condition;
use nve_backend_web::patch_css::write_row_patch_view_decls;
use nve_backend_web::{NVE_BASE_RESET_CSS, WebBackend};
use nve_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, RowPatch};
use nve_tables::StylePatchExt;
use nve_tables::container::{ContainerEnv, ContainerQuery, ContainerRule, ContainerRules};
use nve_tables::media::{MediaQuery, ResponsiveRule};
use nve_tables::tables::{ContainerType, Layout, Responsive, ResponsiveRules};

/// Evaluates one emitted `(min|max-width|height:<v>px)` clause the way a browser does.
fn eval_clause(clause: &str, env: &ContainerEnv) -> bool {
    let inner = clause.trim_start_matches('(').trim_end_matches(')');
    let (feature, value) = inner.split_once(':').expect("feature:value");
    let v: f32 = value.trim_end_matches("px").parse().expect("px value");
    let axis = if feature.ends_with("width") { env.width_pt } else { env.height_pt };
    let Some(size) = axis else { return false };
    if feature.starts_with("min-") { size >= v } else { size <= v }
}

fn eval_condition(condition: &str, env: &ContainerEnv) -> bool {
    condition.split(" and ").all(|c| eval_clause(c, env))
}

#[test]
fn container_conditions_are_half_open_and_match_native_evaluation() {
    let mut out = String::new();
    assert!(write_container_css_condition(&ContainerQuery::max_width(479), &mut out));
    assert_eq!(out, "(max-width:479.98px)");
    out.clear();
    assert!(write_container_css_condition(
        &ContainerQuery::width_range(320, 639).and_min_height(200),
        &mut out
    ));
    assert_eq!(out, "(min-width:320px) and (max-width:639.98px) and (min-height:200px)");
    out.clear();
    assert!(!write_container_css_condition(&ContainerQuery::EMPTY, &mut out));
    assert!(!write_container_css_condition(&ContainerQuery::width_range(9, 3), &mut out));
    assert!(out.is_empty());

    // Deterministic LCG fuzz over quarter-pixel sizes: CSS and native agree for every query.
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = |m: u32| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        ((seed >> 33) as u32) % m
    };
    for _ in 0..4_000 {
        let mut q = ContainerQuery::EMPTY;
        if next(2) == 0 {
            q = q.and_min_width(next(800) as u16);
        }
        if next(2) == 0 {
            q = q.and_max_width(next(800) as u16 + 400);
        }
        if next(3) == 0 {
            q = q.and_min_height(next(400) as u16);
        }
        if !q.is_valid() {
            continue;
        }
        let mut cond = String::new();
        assert!(write_container_css_condition(&q, &mut cond));
        let w = next(4_800) as f32 * 0.25;
        let h = next(2_400) as f32 * 0.25;
        for env in [ContainerEnv::inline_size(w), ContainerEnv::size(w, h)] {
            assert_eq!(eval_condition(&cond, &env), q.matches(&env), "{cond} at {env:?}");
        }
    }
}

#[test]
fn container_type_and_container_rules_emit_layered_css() {
    // `nve-cq` is declared after `nve-m` and before every state tier: `@container` beats
    // `@media` and loses to `:hover` regardless of sheet or insertion order.
    let decl_end = NVE_BASE_RESET_CSS.find(';').expect("layer declaration");
    assert_eq!(
        &NVE_BASE_RESET_CSS[..decl_end],
        "@layer nve-base,nve-s,nve-m,nve-cq,nve-st0,nve-st1,nve-st2,nve-st3,nve-st4"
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
    tx.edit::<Responsive>(title)
        .rules(Some(ResponsiveRules::new(vec![ResponsiveRule::new(
            MediaQuery::min_width(900),
            RowPatch::new().opacity(0.5),
        )])))
        .container_rules(Some(ContainerRules::new(vec![ContainerRule::new(
            ContainerQuery::min_width(480),
            RowPatch::new().opacity(0.75),
        )])));
    tx.commit_into(&mut ChangeSet::default());

    let ssr = WebBackend::new().render_ssr(&store);
    let css = &ssr.style_css;
    assert!(css.contains("container-type:inline-size;"), "{css}");
    let media = css.find("@layer nve-m{@media (min-width:900px)").expect("media layer");
    let container = css
        .find("@layer nve-cq{@container (min-width:480px){.nve-cq-")
        .expect("container layer");
    assert!(media < container, "{css}");
    assert!(ssr.html.contains("nve-cq-"), "querying node carries its rule class: {}", ssr.html);
}

#[test]
fn row_patch_container_type_emits_declaration() {
    let mut words = Vec::new();
    assert!(RowPatch::new().container_size().write_words(&mut words));
    let mut decls = String::new();
    write_row_patch_view_decls(nve_store::RowPatchView::from_validated_words(&words), None, &mut decls);
    assert_eq!(decls, "container-type:size;");
}
