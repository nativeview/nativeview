//! Normalize inherited paint for the offline usvg path. Work on XML-decoded CSS,
//! using the same declaration parser as usvg. CSS selectors, resource identifiers
//! and quoted strings must never be treated as paint keywords.

use simplecss::{Declaration, DeclarationTokenizer, StyleSheet};
use std::borrow::Cow;
use std::ops::Range;
use usvg::roxmltree::Document;

const PAINT_PROPERTIES: [&str; 5] = ["color", "fill", "stroke", "stop-color", "flood-color"];

fn keyword(property: &str, value: &str) -> Option<&'static str> {
    let v = value.trim();
    if property == "color" && v.eq_ignore_ascii_case("inherit") {
        return Some("inherit");
    }
    if !v.eq_ignore_ascii_case("currentColor") || !PAINT_PROPERTIES.contains(&property) {
        return None;
    }
    Some(if property == "color" {
        "inherit"
    } else {
        "currentColor"
    })
}

/// Keep the authored token boundaries (including !important and comments). Rule
/// selectors can share a declaration and the parser orders rules by specificity.
fn css(text: &str, sheet: bool, uses_current_color: &mut bool) -> Option<String> {
    let mut edits = Vec::new();
    let mut visit = |d: Declaration<'_>| {
        let Some(&key) = PAINT_PROPERTIES
            .iter()
            .find(|k| k.eq_ignore_ascii_case(d.name))
        else {
            return;
        };
        let Some(value) = keyword(key, d.value) else {
            return;
        };
        *uses_current_color |= value == "currentColor";
        for (original, canonical) in [(d.name, key), (d.value, value)] {
            if original != canonical
                && let Some(range) = text.substr_range(original)
            {
                edits.push((range, canonical));
            }
        }
    };
    if sheet {
        for rule in StyleSheet::parse(text).rules {
            for decl in rule.declarations {
                visit(decl);
            }
        }
    } else {
        for decl in DeclarationTokenizer::from(text) {
            visit(decl);
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_unstable_by_key(|(span, _)| span.start);
    edits.dedup_by_key(|(span, _)| span.start);
    let mut output = String::with_capacity(text.len());
    let mut pos = 0;
    for (span, value) in edits {
        output.push_str(&text[pos..span.start]);
        output.push_str(value);
        pos = span.end;
    }
    output.push_str(&text[pos..]);
    Some(output)
}

fn escape_xml(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
}

pub(crate) struct NormalizedPaint {
    pub(crate) rewritten: Option<String>,
    pub(crate) uses_current_color: bool,
}

pub(crate) fn normalize(doc: &Document<'_>) -> NormalizedPaint {
    // Detect tint in decoded declarations. A canonical keyword can contain an
    // XML character reference that would be missed by searching the raw bytes.
    let mut uses_current_color = false;
    let xml = doc.input_text();
    let mut out = String::new();
    let mut cursor = 0;
    let mut replace = |span: Range<usize>, value: &str| {
        if &xml[span.clone()] != value {
            out.push_str(&xml[cursor..span.start]);
            escape_xml(&mut out, value);
            cursor = span.end;
        }
    };
    let root = doc.root_element();
    for node in root.descendants().filter(|n| n.is_element()) {
        if !matches!(
            node.tag_name().namespace(),
            None | Some(crate::lower::SVG_NS)
        ) {
            continue;
        }
        for attr in node.attributes().filter(|a| a.namespace().is_none()) {
            let name = attr.name();
            if let Some(paint) = keyword(name, attr.value()) {
                uses_current_color |= paint == "currentColor";
                // Inherited root color comes from the two probe values.
                if node == root && name == "color" {
                    replace(attr.range(), "");
                } else if attr.value() != paint {
                    replace(attr.range_value(), paint);
                }
            } else if name == "style"
                && let Some(s) = css(attr.value(), false, &mut uses_current_color)
            {
                replace(attr.range_value(), &s);
            }
        }
        // A text node can join ordinary text, entity references and CDATA into
        // one value even when its byte range covers only the first XML token.
        if node.tag_name().name() == "style"
            && !node.children().any(|n| n.is_element())
            && let Some(first) = node.first_child()
            && let Some(end) = xml[node.range()].rfind("</")
        {
            let text = if let Some(value) = first
                .text()
                .filter(|_| first.is_text() && first.next_sibling().is_none())
            {
                Cow::Borrowed(value)
            } else {
                Cow::Owned(
                    node.children()
                        .filter(|n| n.is_text())
                        .filter_map(|n| n.text())
                        .collect::<String>(),
                )
            };
            if let Some(value) = css(&text, true, &mut uses_current_color) {
                replace(first.range().start..node.range().start + end, &value);
            }
        }
    }
    let rewritten = (cursor != 0).then(|| {
        out.push_str(&xml[cursor..]);
        out
    });
    NormalizedPaint {
        rewritten,
        uses_current_color,
    }
}
