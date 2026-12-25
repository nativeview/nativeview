//! From a fragment to HTML.

use std::fmt::Write as _;

use super::nest::{Step, nest, tag};
use super::{Count, HtmlBlock, HtmlMark, HtmlRules, number};
use crate::fragment::Fragment;
use crate::rich::RichText;

pub(super) fn escape(text: &str, out: &mut String) {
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

fn write_text(rules: &HtmlRules, text: &RichText, block: HtmlBlock, out: &mut String) {
    for step in nest(rules, text) {
        match step {
            Step::Open(HtmlMark::Link, address) => {
                out.push_str("<a href=\"");
                escape(address, out);
                out.push_str("\">");
            }
            Step::Open(mark, _) => {
                let _ = write!(out, "<{}>", tag(mark));
            }
            Step::Close(mark) => {
                let _ = write!(out, "</{}>", tag(mark));
            }
            Step::Text(part) if block == HtmlBlock::Code => escape(part, out),
            Step::Text(part) => {
                for (ix, line) in part.split('\n').enumerate() {
                    if ix > 0 {
                        out.push_str("<br>");
                    }
                    for (ix, part) in line.split('\t').enumerate() {
                        if ix > 0 {
                            out.push_str("<span style=\"white-space:pre\">\t</span>");
                        }
                        // Of several spaces, HTML shows one.
                        escape(&part.replace("  ", " \u{a0}"), out);
                    }
                }
            }
        }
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
    let mut count = Count::default();
    for block in &fragment.blocks {
        let of = rules.block(&block.kind);
        if let HtmlBlock::ListItem { numbered } = of {
            let (level, marker) = rules.item(block);
            let marker = marker.filter(|_| numbered);
            let own = marker.as_deref().and_then(number);
            if let (Some(marker), None) = (&marker, own) {
                // No list of HTML counts like this. Programs show the marker as text, and we find it.
                close_lists(&mut lists, 0, &mut out);
                let _ = write!(
                    out,
                    "<p data-nv-level=\"{level}\"><span data-nv-marker=\"\">"
                );
                escape(marker, &mut out);
                out.push_str("</span> ");
                write_text(rules, &block.text, of, &mut out);
                out.push_str("</p>");
                count.next(level, Some(marker));
                continue;
            }
            // An item cannot be deeper than one level below the one before.
            let depth = level.min(lists.len()) + 1;
            close_lists(&mut lists, depth, &mut out);
            if lists.len() == depth && lists.last() != Some(&numbered) {
                close_lists(&mut lists, depth - 1, &mut out);
            }
            let goes_on = lists.len() == depth;
            if goes_on {
                out.push_str("</li>");
            } else {
                out.push_str(if numbered { "<ol>" } else { "<ul>" });
                lists.push(numbered);
            }
            let shown = if numbered {
                Some(count.next(level, marker.as_deref()))
            } else {
                count.bullet(level);
                None
            };
            match shown.filter(|&number| if goes_on { own.is_some() } else { number != 1 }) {
                Some(number) => {
                    let _ = write!(out, "<li value=\"{number}\">");
                }
                None => out.push_str("<li>"),
            }
            write_text(rules, &block.text, of, &mut out);
            continue;
        }
        close_lists(&mut lists, 0, &mut out);
        count.end();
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
