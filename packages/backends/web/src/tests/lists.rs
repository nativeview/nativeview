//! Lists on the web: `<ul>` / `<ol start reversed>` / `<li>` tags and attributes, the marker
//! element and its independent inherited custom properties, nested list template overrides,
//! CSS counter resets, patch CSS, and CSS string escaping of marker templates.

use super::*;
use crate::css::list::{write_marker_template, write_marker_type};
use crate::css::text::write_css_string;
use nativeview_tables::tables::{GeneratedText, ListStylePosition, ListStyleType};

fn type_css(kind: ListStyleType) -> String {
    let mut out = String::new();
    write_marker_type(kind, &mut out);
    out
}

fn tpl_css(template: &str) -> String {
    let mut out = String::new();
    write_marker_template(template, &mut out);
    out
}

#[test]
fn marker_type_and_template_emit_independent_inherited_custom_properties() {
    assert_eq!(type_css(ListStyleType::Decimal), "--nv-mkd-t:block;--nv-mkt:decimal;--nv-mk-dsuf:\". \";");
    assert_eq!(type_css(ListStyleType::Disc), "--nv-mkd-t:block;--nv-mkt:disc;--nv-mk-dsuf:\" \";");
    assert_eq!(type_css(ListStyleType::UpperRoman), "--nv-mkd-t:block;--nv-mkt:upper-roman;--nv-mk-dsuf:\". \";");
    assert_eq!(type_css(ListStyleType::None), "--nv-mkd-t:none;--nv-mkt:decimal;--nv-mk-dsuf:\"\";");

    // Templates emit only template properties, leaving `--nv-mkt` to inherit or override cleanly.
    assert_eq!(
        tpl_css("Step {n}: "),
        "--nv-mkd-m:block;--nv-mk-lit:initial;--nv-mk-pre:\"Step \";--nv-mk-suf:\": \";--nv-mk-d2:none;"
    );
    assert_eq!(
        tpl_css("({n})"),
        "--nv-mkd-m:block;--nv-mk-lit:initial;--nv-mk-pre:\"(\";--nv-mk-suf:\")\";--nv-mk-d2:none;"
    );
    assert_eq!(tpl_css("→ "), "--nv-mkd-m:block;--nv-mk-lit:\"→ \";--nv-mk-d2:none;");
    assert_eq!(
        tpl_css(""),
        "--nv-mkd-m:initial;--nv-mk-lit:initial;--nv-mk-pre:initial;--nv-mk-suf:initial;--nv-mk-d2:initial;--nv-mk-mid:initial;--nv-mk-suf2:initial;--nv-mk-c3:initial;--nv-mk-suf3:initial;"
    );
    // Multi-placeholder templates (2 or 3 `{n}`) never bake `var(--nv-mkt)` into an inherited
    // custom property, so nested `list_style_type` overrides evaluate live at `.nv-mk::before/::after`.
    let two = tpl_css("{n}.{n}: ");
    assert!(!two.contains("var(--nv-mkt"), "must not bake --nv-mkt on ancestor: {two}");
    assert_eq!(
        two,
        "--nv-mkd-m:block;--nv-mk-lit:initial;--nv-mk-pre:\"\";--nv-mk-suf:\"\";--nv-mk-d2:inline;--nv-mk-mid:\".\";--nv-mk-suf2:\": \";--nv-mk-c3:none;--nv-mk-suf3:\"\";"
    );
    let three = tpl_css("({n}-{n}-{n}) ");
    assert!(!three.contains("var(--nv-mkt"), "must not bake --nv-mkt on ancestor: {three}");
    assert_eq!(
        three,
        "--nv-mkd-m:block;--nv-mk-lit:initial;--nv-mk-pre:\"(\";--nv-mk-suf:\"\";--nv-mk-d2:inline;--nv-mk-mid:\"-\";--nv-mk-suf2:\"-\";--nv-mk-c3:initial;--nv-mk-suf3:\") \";"
    );
}

#[test]
fn css_strings_escape_quotes_backslashes_and_control_characters() {
    let mut out = String::new();
    write_css_string("a\"b\\c\nd\u{1}\u{7f}</style>", &mut out);
    assert_eq!(out, "\"a\\\"b\\\\c\\a d\\1 \\7f </style>\"");
}

#[cfg(feature = "ssr")]
fn list_doc(configure: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId, &[NodeId])) -> (String, NodeId, Vec<NodeId>) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let list = tx.create();
    tx.set_children(NodeId::ROOT, &[list]);
    tx.edit::<Accessibility>(list).role(Some(AriaRole::List));
    let mut items = Vec::new();
    let mut markers = Vec::new();
    for label in ["one", "two", "three"] {
        let [li, marker, text] = [(); 3].map(|_| tx.create());
        tx.set_children(li, &[marker, text]);
        tx.edit::<Accessibility>(li).role(Some(AriaRole::ListItem));
        tx.edit::<TextContent>(marker).generated(GeneratedText::ListMarker);
        tx.edit::<Accessibility>(marker).hidden(true);
        tx.edit::<TextContent>(text).text(label);
        items.push(li);
        markers.push(marker);
    }
    tx.set_children(list, &items);
    configure(&mut tx, list, &markers);
    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    (web.render_ssr_document(&store, &SsrDocumentOptions::default()), list, markers)
}

#[cfg(feature = "ssr")]
fn open_tag<'a>(doc: &'a str, id: NodeId) -> &'a str {
    let needle = format!("data-nv-id=\"{}\"", id.raw());
    let at = doc.find(&needle).unwrap_or_else(|| panic!("missing {needle}: {doc}"));
    let start = doc[..at].rfind('<').unwrap();
    &doc[start..start + doc[start..].find('>').unwrap()]
}

#[cfg(feature = "ssr")]
#[test]
fn ssr_lists_are_ul_ol_li_with_hidden_marker_elements() {
    let (doc, list, markers) = list_doc(|tx, list, _| {
        tx.edit::<Typography>(list).list_style_type(ListStyleType::Disc);
    });
    assert!(open_tag(&doc, list).starts_with("<ul"), "{doc}");
    assert!(open_tag(&doc, list).contains("role=\"list\""), "explicit role keeps list semantics in WebKit");
    assert_eq!(doc.matches("<li ").count(), 3, "{doc}");
    let marker = open_tag(&doc, markers[0]);
    assert!(marker.contains("nv-mk") && marker.contains("aria-hidden=\"true\""), "{marker}");
    assert!(doc.contains("--nv-mkd-t:block;--nv-mkt:disc;--nv-mk-dsuf:\" \";"), "{doc}");
    assert!(doc.contains(":where(ul.nv,ol.nv){list-style:none;margin:0;padding:0;counter-reset:nv-li}"));
    assert!(doc.contains("top:var(--nv-mky,auto)"), "outside markers align via --nv-mky / static auto, not top:0");
    assert!(doc.contains(":where(.nv-mk)::before{content:var(--nv-mk-lit,var(--nv-mk-pre,\"\") counter(nv-li,var(--nv-mkt,decimal)) var(--nv-mk-suf,var(--nv-mk-dsuf,\"\")))}"));
}

#[cfg(feature = "ssr")]
#[test]
fn ssr_ordered_lists_carry_start_reversed_and_their_counter_reset() {
    let (doc, list, _) = list_doc(|tx, list, _| {
        tx.edit::<Accessibility>(list).ordered(true).list_start(Some(10));
        tx.edit::<Typography>(list).list_style_type(ListStyleType::Decimal);
    });
    let tag = open_tag(&doc, list);
    assert!(tag.starts_with("<ol") && tag.contains("start=\"10\"") && !tag.contains("reversed"), "{tag}");
    assert!(tag.contains("counter-reset:nv-li 9;"), "{tag}");

    // Reversed without start counts down from the item count; with start from start.
    let (doc, list, _) = list_doc(|tx, list, _| {
        tx.edit::<Accessibility>(list).ordered(true).reversed(true);
    });
    let tag = open_tag(&doc, list);
    assert!(tag.contains("reversed=\"\"") && tag.contains("counter-reset:nv-li 4;"), "{tag}");
    assert!(doc.contains(":where(ol.nv[reversed]>li.nv){counter-increment:nv-li -1}"));
    let (doc, list, _) = list_doc(|tx, list, _| {
        tx.edit::<Accessibility>(list).ordered(true).reversed(true).list_start(Some(-2));
    });
    assert!(open_tag(&doc, list).contains("counter-reset:nv-li -1;"), "{doc}");

    // `start` / `reversed` are `<ol>` attributes: an unordered list does not emit them.
    let (doc, list, _) = list_doc(|tx, list, _| {
        tx.edit::<Accessibility>(list).list_start(Some(3));
    });
    let tag = open_tag(&doc, list);
    assert!(tag.starts_with("<ul") && !tag.contains("start="), "{tag}");
}

#[cfg(feature = "ssr")]
#[test]
fn ssr_nested_list_template_and_type_overrides_do_not_clobber_each_other() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let outer = tx.create();
    let outer_li = tx.create();
    let outer_mk = tx.create();
    let inner_type_only = tx.create();
    let inner_clear_tpl = tx.create();
    let inner_lit_tpl = tx.create();
    tx.set_children(NodeId::ROOT, &[outer]);
    tx.set_children(outer, &[outer_li]);
    tx.set_children(outer_li, &[outer_mk, inner_type_only, inner_clear_tpl, inner_lit_tpl]);
    tx.edit::<Accessibility>(outer).role(Some(AriaRole::List)).ordered(true);
    tx.edit::<Accessibility>(outer_li).role(Some(AriaRole::ListItem));
    tx.edit::<TextContent>(outer_mk).generated(GeneratedText::ListMarker);
    tx.edit::<Accessibility>(outer_mk).hidden(true);
    tx.edit::<Typography>(outer)
        .list_style_type(ListStyleType::UpperRoman)
        .list_style_position(ListStylePosition::Inside)
        .list_marker(Some(&nativeview_store::TextRes::from("Part {n} — ")))
        .marker_color(Some(nativeview_store::Rgba(0xff00_00ff)));

    // Nested list 1 overrides ONLY `list_style_type`: inherits outer's template without baking it.
    tx.edit::<Accessibility>(inner_type_only).role(Some(AriaRole::List)).ordered(true);
    tx.edit::<Typography>(inner_type_only).list_style_type(ListStyleType::LowerAlpha);

    // Nested list 2 clears the inherited template with `""` while inheriting/setting its own type.
    tx.edit::<Accessibility>(inner_clear_tpl).role(Some(AriaRole::List)).ordered(true);
    tx.edit::<Typography>(inner_clear_tpl)
        .list_style_type(ListStyleType::Decimal)
        .list_marker(Some(&nativeview_store::TextRes::from("")));

    // Nested list 3 overrides with a literal-only template without touching `--nv-mkt`.
    tx.edit::<Accessibility>(inner_lit_tpl).role(Some(AriaRole::List));
    tx.edit::<Typography>(inner_lit_tpl).list_marker(Some(&nativeview_store::TextRes::from("→ ")));

    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let doc = web.render_ssr_document(&store, &SsrDocumentOptions::default());

    assert!(doc.contains("--nv-mkd-t:block;--nv-mkt:upper-roman;--nv-mk-dsuf:\". \";"), "{doc}");
    assert!(doc.contains("--nv-mkd-m:block;--nv-mk-lit:initial;--nv-mk-pre:\"Part \";--nv-mk-suf:\" — \";--nv-mk-d2:none;"), "{doc}");
    assert!(doc.contains("--nv-mkd-t:block;--nv-mkt:lower-alpha;--nv-mk-dsuf:\". \";"), "{doc}");
    assert!(doc.contains("--nv-mkd-m:initial;--nv-mk-lit:initial;--nv-mk-pre:initial;--nv-mk-suf:initial;--nv-mk-d2:initial;"), "{doc}");
    assert!(doc.contains("--nv-mkd-m:block;--nv-mk-lit:\"→ \";--nv-mk-d2:none;"), "{doc}");
    assert!(doc.contains("--nv-mkp:static;"), "{doc}");
    assert!(doc.contains("--nv-mkk:"), "{doc}");
}

#[cfg(feature = "ssr")]
#[test]
fn ssr_patch_css_switches_marker_type_template_and_position_responsively() {
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::Responsive;
    let (doc, _, _) = list_doc(|tx, list, _| {
        tx.edit::<Typography>(list).list_style_type(ListStyleType::Disc);
        tx.with_temp_resources(|scope| {
            let tpl = scope.intern(&nativeview_store::TextRes::from("Step {n}: "));
            let rules = StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(768)),
                RowPatch::new()
                    .list_style_type(ListStyleType::Decimal)
                    .list_marker_id(tpl)
                    .list_style_position(ListStylePosition::Inside),
            )]);
            scope.tx().edit::<Responsive>(list).style_rules(Some(&rules));
        });
    });
    assert!(doc.contains("--nv-mkd-t:block;--nv-mkt:decimal;--nv-mk-dsuf:\". \";"), "{doc}");
    assert!(doc.contains("--nv-mkd-m:block;--nv-mk-lit:initial;--nv-mk-pre:\"Step \";--nv-mk-suf:\": \";--nv-mk-d2:none;"), "{doc}");
    assert!(doc.contains("--nv-mkp:static;"), "{doc}");
}
