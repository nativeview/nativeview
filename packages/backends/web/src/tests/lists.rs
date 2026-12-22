//! Lists on the web: `<ul>` / `<ol start reversed>` / `<li>` tags and attributes, the marker
//! element and its inherited custom properties, CSS counter resets, patch CSS, and CSS string
//! escaping of marker templates.

use super::*;
use crate::css::list::write_marker_content;
use crate::css::text::write_css_string;
use nativeview_tables::tables::list_marker::InheritedListStyle;
use nativeview_tables::tables::{GeneratedText, ListStylePosition, ListStyleType};

fn content(kind: ListStyleType, template: &str) -> String {
    let mut out = String::new();
    write_marker_content(&InheritedListStyle { kind, ..Default::default() }, template, &mut out);
    out
}

#[test]
fn marker_content_uses_css_counters_with_the_native_suffixes() {
    assert_eq!(content(ListStyleType::Decimal, ""), "--nv-mkd:block;--nv-mkc:counter(nv-li,decimal) \". \";");
    assert_eq!(content(ListStyleType::Disc, ""), "--nv-mkd:block;--nv-mkc:counter(nv-li,disc) \" \";");
    assert_eq!(content(ListStyleType::UpperRoman, ""), "--nv-mkd:block;--nv-mkc:counter(nv-li,upper-roman) \". \";");
    assert_eq!(content(ListStyleType::None, ""), "--nv-mkd:none;--nv-mkc:none;");
    // Templates: literal parts are CSS strings, `{n}` uses the type (`decimal` for `none`).
    assert_eq!(
        content(ListStyleType::LowerAlpha, "Step {n}: "),
        "--nv-mkd:block;--nv-mkc:\"Step \" counter(nv-li,lower-alpha) \": \";"
    );
    assert_eq!(content(ListStyleType::None, "({n})"), "--nv-mkd:block;--nv-mkc:\"(\" counter(nv-li,decimal) \")\";");
    assert_eq!(content(ListStyleType::None, "→ "), "--nv-mkd:block;--nv-mkc:\"→ \";");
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
    assert!(doc.contains("--nv-mkc:counter(nv-li,disc) \" \";"), "{doc}");
    assert!(doc.contains(":where(ul.nv,ol.nv){list-style:none;margin:0;padding:0;counter-reset:nv-li}"));
    assert!(doc.contains(":where(.nv-mk)::before{content:var(--nv-mkc,none)}"));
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
fn ssr_marker_style_inherits_position_color_and_template_through_custom_properties() {
    let (doc, _, _) = list_doc(|tx, list, markers| {
        tx.edit::<Typography>(list)
            .list_style_type(ListStyleType::UpperRoman)
            .list_style_position(ListStylePosition::Inside)
            .list_marker(Some(&nativeview_store::TextRes::from("Part {n} — ")))
            .marker_color(Some(nativeview_store::Rgba(0xff00_00ff)));
        // A nested override on one marker: only the type changes, the template stays.
        tx.edit::<Typography>(markers[1]).list_style_type(ListStyleType::LowerAlpha);
    });
    assert!(doc.contains("--nv-mkc:\"Part \" counter(nv-li,upper-roman) \" — \";"), "{doc}");
    assert!(doc.contains("--nv-mkc:\"Part \" counter(nv-li,lower-alpha) \" — \";"), "{doc}");
    assert!(doc.contains("--nv-mkp:static;"), "{doc}");
    assert!(doc.contains("--nv-mkk:"), "{doc}");
}

#[cfg(feature = "ssr")]
#[test]
fn ssr_patch_css_switches_marker_type_and_position_responsively() {
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::Responsive;
    let (doc, _, _) = list_doc(|tx, list, _| {
        tx.edit::<Typography>(list).list_style_type(ListStyleType::Disc);
        let rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(768)),
            RowPatch::new()
                .list_style_type(ListStyleType::Decimal)
                .list_style_position(ListStylePosition::Inside),
        )]);
        tx.edit::<Responsive>(list).style_rules(Some(&rules));
    });
    assert!(doc.contains("--nv-mkc:counter(nv-li,decimal) \". \";"), "{doc}");
    assert!(doc.contains("--nv-mkp:static;"), "{doc}");
}
