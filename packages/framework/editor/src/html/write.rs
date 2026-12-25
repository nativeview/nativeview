//! From a fragment to HTML.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use nativeview_crdt::CrdtValue;

use super::{HtmlBlock, HtmlMark, HtmlRules, is_safe};
use crate::fragment::Fragment;
use crate::rich::RichText;

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

/// The order in which formatting is nested, from the outside.
const ORDER: [(HtmlMark, &str); 6] = [
    (HtmlMark::Link, "a"),
    (HtmlMark::Bold, "b"),
    (HtmlMark::Italic, "i"),
    (HtmlMark::Underline, "u"),
    (HtmlMark::Strikethrough, "s"),
    (HtmlMark::Code, "code"),
];

fn write_text(rules: &HtmlRules, text: &RichText, block: HtmlBlock, out: &mut String) {
    let all = text.as_str();
    let known: Vec<_> = text
        .marks
        .iter()
        .filter_map(|(range, kind, value)| {
            let place = ORDER
                .iter()
                .position(|(mark, _)| rules.mark(*mark) == Some(*kind))?;
            let is_on = match value {
                CrdtValue::Bool(on) => *on,
                CrdtValue::Utf8(address) => ORDER[place].0 == HtmlMark::Link && is_safe(address),
                _ => false,
            };
            is_on.then_some((place, range, value))
        })
        .collect();
    let mut cuts: BTreeSet<usize> = [0, all.len()].into();
    cuts.extend(
        known
            .iter()
            .flat_map(|(_, range, _)| [range.start, range.end]),
    );
    let cuts: Vec<usize> = cuts.into_iter().collect();
    let mut open: Vec<(usize, &CrdtValue)> = Vec::new();
    for pair in cuts.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let covers = known
            .iter()
            .filter(|(_, range, _)| range.start <= start && end <= range.end);
        let mut wanted: Vec<_> = covers.map(|&(place, _, value)| (place, value)).collect();
        wanted.sort_by_key(|(place, _)| *place);
        wanted.dedup_by_key(|(place, _)| *place);
        let same = open.iter().zip(&wanted).take_while(|(a, b)| a == b).count();
        for (place, _) in open.drain(same..).rev() {
            let _ = write!(out, "</{}>", ORDER[place].1);
        }
        for &(place, value) in &wanted[same..] {
            match value {
                CrdtValue::Utf8(address) => {
                    out.push_str("<a href=\"");
                    escape(address, out);
                    out.push_str("\">");
                }
                _ => {
                    let _ = write!(out, "<{}>", ORDER[place].1);
                }
            }
        }
        open = wanted;
        let part = &all[start..end];
        if block == HtmlBlock::Code {
            escape(part, out);
            continue;
        }
        for (ix, line) in part.split('\n').enumerate() {
            if ix > 0 {
                out.push_str("<br>");
            }
            // Of several spaces, HTML shows one.
            escape(&line.replace("  ", " \u{a0}"), out);
        }
    }
    for (place, _) in open.into_iter().rev() {
        let _ = write!(out, "</{}>", ORDER[place].1);
    }
}

fn close_lists(lists: &mut Vec<bool>, to: usize, out: &mut String) {
    while lists.len() > to {
        out.push_str("</li>");
        out.push_str(if lists.pop() == Some(true) {
            "</ol>"
        } else {
            "</ul>"
        });
    }
}

pub(super) fn write(rules: &HtmlRules, fragment: &Fragment) -> String {
    let mut out = String::new();
    // Numbered or not, for every list that is open. Each has an open item.
    let mut lists: Vec<bool> = Vec::new();
    for block in &fragment.blocks {
        let of = rules.block(&block.kind);
        if let HtmlBlock::ListItem { numbered } = of {
            let level = rules
                .level
                .and_then(|name| block.attributes.get(&name)?.parse().ok());
            // An item cannot be deeper than one level below the one before.
            let depth = level.unwrap_or(0usize).min(lists.len()) + 1;
            close_lists(&mut lists, depth, &mut out);
            if lists.len() == depth && lists.last() != Some(&numbered) {
                close_lists(&mut lists, depth - 1, &mut out);
            }
            if lists.len() == depth {
                out.push_str("</li>");
            } else {
                out.push_str(if numbered { "<ol>" } else { "<ul>" });
                lists.push(numbered);
            }
            out.push_str("<li>");
            write_text(rules, &block.text, of, &mut out);
            continue;
        }
        close_lists(&mut lists, 0, &mut out);
        let tag = match of {
            HtmlBlock::Heading(level) => format!("h{}", level.clamp(1, 6)),
            HtmlBlock::Quote => "blockquote".to_owned(),
            HtmlBlock::Code => "pre".to_owned(),
            HtmlBlock::Divider => {
                out.push_str("<hr>");
                continue;
            }
            _ => "p".to_owned(),
        };
        let _ = write!(out, "<{tag}>");
        write_text(rules, &block.text, of, &mut out);
        let _ = write!(out, "</{tag}>");
    }
    close_lists(&mut lists, 0, &mut out);
    out
}
