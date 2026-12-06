//! Web backend multi-run inline attributed `text {}` SSR, CSS reset, and hydration parity tests.

use nativeview_backend_web::{WebBackend, NV_BASE_RESET_CSS};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Accessibility, AriaRole, TextContent, Typography};

#[test]
fn base_reset_css_defines_paragraph_block_and_inline_flow_classes() {
    assert!(
        NV_BASE_RESET_CSS.contains(":where(.nv-p){display:block}"),
        "base reset must define `:where(.nv-p){{display:block}}`"
    );
    assert!(
        NV_BASE_RESET_CSS.contains(":where(.nv-i){display:inline}"),
        "base reset must define `:where(.nv-i){{display:inline}}`"
    );
}

#[test]
fn multi_run_paragraph_ssr_emits_span_nv_p_and_inline_children_never_p_or_flex_div() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();

    {
        let mut tx = store.tx();
        let para = tx.create();
        let plain = tx.create();
        let bold = tx.create();
        let link = tx.create();
        let link_text = tx.create();
        let single = tx.create();

        tx.set_children(NodeId::ROOT, &[para, single]);
        tx.set_children(para, &[plain, bold, link]);
        tx.set_children(link, &[link_text]);

        tx.edit::<TextContent>(para).text("");
        tx.edit::<TextContent>(plain).text("Hello ");
        tx.edit::<Typography>(bold).font_weight(700);
        tx.edit::<TextContent>(bold).text("bold ");
        tx.edit::<Accessibility>(link).role(Some(AriaRole::Link));
        tx.edit::<Typography>(link).color(Rgba::rgb(37, 99, 235));
        tx.edit::<TextContent>(link_text).text("docs");

        tx.edit::<TextContent>(single).text("Solo");
        tx.commit_into(&mut changes);
    }

    web.commit(&store, &changes).expect("commit web backend");
    let html = web.render_html(&store);

    assert!(
        html.contains("<span data-nv-id=\"2\" class=\"nv nv-p"),
        "multi-run paragraph root must render as `<span class=\"nv nv-p ...\">`, got:\n{html}"
    );
    assert!(
        html.contains("<span data-nv-id=\"3\" class=\"nv nv-i"),
        "inline text leaf must receive `.nv-i`, got:\n{html}"
    );
    assert!(
        html.contains("<span data-nv-id=\"5\" class=\"nv nv-i")
            && html.contains("role=\"link\""),
        "inline semantic link node must render inline with role=\"link\", got:\n{html}"
    );
    assert!(
        !html.contains("<p ") && !html.contains("<p>"),
        "must never emit `<p>` tags (avoids HTML5 auto-closing hydration traps), got:\n{html}"
    );
    assert!(
        html.contains("Hello ") && html.contains("bold ") && html.contains("docs") && html.contains("Solo"),
        "all inline text runs must appear in SSR markup, got:\n{html}"
    );

    // Single-run childless `text { "Solo" }` must NOT get `.nv-p` or `.nv-i`.
    assert!(
        html.contains("<span data-nv-id=\"7\" class=\"nv\">Solo</span>"),
        "single-run childless text stays plain `<span class=\"nv\">`, got:\n{html}"
    );
}

#[test]
fn inline_formatting_wrappers_and_br_emit_valid_html5_inline_tags_with_own_text() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();

    {
        let mut tx = store.tx();
        let para = tx.create();
        let bold_wrap = tx.create();
        let bold_leaf = tx.create();
        let br_node = tx.create();
        let tail = tx.create();

        tx.set_children(NodeId::ROOT, &[para]);
        tx.set_children(para, &[bold_wrap, br_node, tail]);
        tx.set_children(bold_wrap, &[bold_leaf]);

        tx.edit::<TextContent>(para).text("Lead ");
        tx.edit::<Typography>(bold_wrap).font_weight(700);
        tx.edit::<TextContent>(bold_leaf).text("bold");
        tx.edit::<TextContent>(br_node).text("\n");
        tx.edit::<TextContent>(tail).text("next line");
        tx.commit_into(&mut changes);
    }

    web.commit(&store, &changes).expect("commit");
    let html = web.render_html(&store);
    assert!(
        html.contains("Lead <span data-nv-id=\"3\" class=\"nv nv-i"),
        "inline formatting wrapper must emit `<span>` (never `<div>`) after leading own text, got:\n{html}"
    );
    assert!(
        html.contains("<br data-nv-id=\"5\" class=\"nv nv-i\">"),
        "inline `br` must emit real void `<br>` tag, got:\n{html}"
    );
    assert!(
        !html.contains("</br>") && !html.contains("<div data-nv-id=\"3\""),
        "must never emit invalid `<div>` inside `<span>` or `</br>`, got:\n{html}"
    );
}
