//! Markdown import and export for the registered clipboard schema.

mod blocks;
mod inline;

pub(super) use blocks::read;

use std::fmt::Write as _;

use super::nest::{Step, nest, tag};
use super::{Count, HtmlBlock, HtmlMark, HtmlRules, number};
use crate::fragment::Fragment;
use crate::rich::RichText;

/// The signs around formatting. `None`: Markdown has only the element.
fn signs(mark: HtmlMark) -> Option<&'static str> {
    match mark {
        HtmlMark::Bold => Some("**"),
        HtmlMark::Italic => Some("*"),
        HtmlMark::Strikethrough => Some("~~"),
        _ => None,
    }
}

/// Writes text so that no letter of it is a sign of Markdown. `before` is what the line has already.
fn escape(text: &str, out: &mut String) {
    let mut at_start = out.is_empty() || out.ends_with('\n');
    let mut digits = at_start;
    let mut letters = text.chars().peekable();
    while let Some(c) = letters.next() {
        let next = letters.peek().copied();
        let is_sign = match c {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '~' | '|' => true,
            '&' => next.is_some_and(|n| n.is_ascii_alphanumeric() || n == '#'),
            '>' | '+' | '-' | '=' => at_start,
            // Also at the end of a heading, where it would be a sign.
            '#' => at_start || out.ends_with([' ', '\t']),
            // In front of a link it would make a picture of it.
            '!' => next.is_none(),
            // "1." and "1)" at the start of a line begin a list.
            '.' | ')' => digits && !at_start,
            _ => false,
        };
        match c {
            '\n' if next.is_none() => out.push_str("<br>"),
            '\n' => out.push_str("\\\n"),
            // Spaces at the start of a line would be lost, or make it code.
            ' ' if at_start => out.push_str("&#32;"),
            '\t' if at_start => out.push_str("&#9;"),
            _ => {
                if is_sign {
                    out.push('\\');
                }
                out.push(c);
            }
        }
        if c == '\n' {
            at_start = true;
            digits = true;
        } else {
            at_start = false;
            digits &= c.is_ascii_digit();
        }
    }
}

/// Whether signs count here: they stand between `outer` and `inner`, the letters next to them.
fn holds(outer: Option<char>, inner: Option<char>) -> bool {
    let is_edge = |c: char| c.is_whitespace() || c.is_ascii_punctuation();
    match inner {
        Some(c) if c.is_alphanumeric() => true,
        Some(c) if !c.is_whitespace() => outer.is_none_or(is_edge),
        _ => false,
    }
}

/// For each step, whether its formatting can be written with signs: where the text around leaves no
/// doubt whether they open or close.
fn with_signs(steps: &[Step]) -> Vec<bool> {
    let step = |ix: Option<usize>| ix.and_then(|ix| steps.get(ix));
    // Every other formatting begins and ends with a sign.
    let first = |ix| match step(ix)? {
        Step::Text(text) => text.chars().next(),
        _ => Some('<'),
    };
    let last = |ix| match step(ix)? {
        Step::Text(text) => text.chars().next_back(),
        _ => Some('>'),
    };
    let mut out = vec![false; steps.len()];
    let mut open = Vec::new();
    for (end, this) in steps.iter().enumerate() {
        match *this {
            Step::Open(..) => open.push(end),
            Step::Text(_) => {}
            Step::Close(mark) => {
                let Some(start) = open.pop() else { continue };
                let (before, inside) = (start.checked_sub(1), Some(start + 1));
                let (rest, after) = (end.checked_sub(1), Some(end + 1));
                // The same signs next to each other could be read in more than one way. Of bold and
                // italic, bold has them.
                let is_free = |ix| match step(ix) {
                    Some(Step::Open(near, _) | Step::Close(near)) => {
                        *near != mark && (mark, *near) != (HtmlMark::Italic, HtmlMark::Bold)
                    }
                    _ => true,
                };
                let ok = signs(mark).is_some()
                    && [before, inside, rest, after].into_iter().all(is_free)
                    && holds(last(before), first(inside))
                    && holds(first(after), last(rest));
                (out[start], out[end]) = (ok, ok);
            }
        }
    }
    out
}

/// Formatting without the spaces at its edges, where signs do not count.
fn trimmed(rules: &HtmlRules, text: &RichText) -> RichText {
    let mut out = text.clone();
    let all = text.as_str();
    let looks = [HtmlMark::Bold, HtmlMark::Italic, HtmlMark::Strikethrough];
    let looks = looks.map(|mark| rules.mark(mark));
    out.marks.retain_mut(|(range, kind, _)| {
        if looks.contains(&Some(*kind)) {
            let part = &all[range.clone()];
            range.end -= part.len() - part.trim_end().len();
            range.start += part.len() - part.trim_start().len();
        }
        range.start < range.end
    });
    out
}

/// Whether two signs around code are enough.
fn is_simple_code(step: Option<&Step>) -> bool {
    let is_edge = |c: char| c.is_whitespace();
    matches!(step, Some(Step::Text(text)) if !text.contains(['`', '\n']) && !text.starts_with(is_edge) && !text.ends_with(is_edge))
}

/// Normalize a destination the same way when importing or exporting.
fn address(to: &str) -> String {
    let to = to.trim();
    let mut out = String::with_capacity(to.len());
    for c in to.chars() {
        match c {
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '\\' => out.push_str("%5C"),
            c if c.is_whitespace() || c.is_control() => out.push_str("%20"),
            c => out.push(c),
        }
    }
    out
}

fn write_text(rules: &HtmlRules, text: &RichText, out: &mut String, clipboard: bool) {
    let trimmed = clipboard.then(|| trimmed(rules, text));
    let steps = nest(rules, trimmed.as_ref().unwrap_or(text));
    let with_signs = with_signs(&steps);
    let mut link = "";
    let mut is_raw = false;
    for (ix, (step, with_signs)) in steps.iter().zip(with_signs).enumerate() {
        match *step {
            Step::Open(HtmlMark::Code, _)
                if is_simple_code(steps.get(ix + 1))
                    && matches!(steps.get(ix + 2), Some(Step::Close(HtmlMark::Code))) =>
            {
                is_raw = true;
                out.push('`');
            }
            Step::Close(HtmlMark::Code) if is_raw => {
                is_raw = false;
                out.push('`');
            }
            Step::Text(part) if is_raw => out.push_str(part),
            Step::Open(HtmlMark::Link, to) => {
                link = to;
                out.push('[');
            }
            Step::Close(HtmlMark::Link) => {
                out.push_str("](<");
                out.push_str(&address(link).replace('&', "&amp;"));
                out.push_str(">)");
            }
            Step::Open(mark, _) | Step::Close(mark) if with_signs => {
                out.push_str(signs(mark).unwrap_or_default());
            }
            Step::Open(mark, _) => {
                let _ = write!(out, "<{}>", tag(mark));
            }
            Step::Close(mark) => {
                let _ = write!(out, "</{}>", tag(mark));
            }
            Step::Text(part) => escape(part, out),
        }
    }
}

/// A block of code, with a fence that is in no line of it.
fn write_code(text: &str, info: &str, out: &mut String) {
    let info = info.lines().next().unwrap_or_default().trim();
    let delimiter = if info.contains('`') { '~' } else { '`' };
    let longest = text
        .split(|c| c != delimiter)
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = delimiter.to_string().repeat(longest.max(2) + 1);
    let _ = write!(out, "{fence}{info}\n{text}\n{fence}");
}

pub(super) fn write(rules: &HtmlRules, fragment: &Fragment, clipboard: bool) -> String {
    let mut out = String::new();
    let mut count = Count::default();
    // Where the text of the items around begins, for each level.
    let mut indents: Vec<usize> = Vec::new();
    let mut last = None;
    let mut is_gap = false;
    // "1." and "1)" are lists of their own. The other one begins a list right behind a list.
    let mut delimiter = '.';
    for block in &fragment.blocks {
        let of = rules.block(&block.kind);
        let mut text = String::new();
        if let HtmlBlock::ListItem { numbered } = of {
            let (level, marker) = rules.item(block);
            let own = marker.as_deref().filter(|_| numbered);
            write_text(rules, &block.text, &mut text, clipboard);
            if let Some(own) = own.filter(|own| number(own).is_none()) {
                // Markdown does not count like this.
                count.next(level, Some(own));
                indents.clear();
                let mut line = String::new();
                escape(own, &mut line);
                push(&mut out, last.is_some(), &format!("{line} {text}"));
                last = Some(HtmlBlock::Paragraph);
                continue;
            }
            if let Some(checked) = rules
                .checked
                .and_then(|k| block.attributes.get(&k))
                .and_then(|v| v.parse::<bool>().ok())
            {
                text.insert_str(0, if checked { "[x] " } else { "[ ] " });
            }
            if text.is_empty() {
                // Behind a line of text, a marker alone would be read as part of it.
                text.push_str("&nbsp;");
            }
            indents.truncate(level.min(indents.len()));
            let indent = indents.last().copied().unwrap_or(0);
            let marker = if numbered {
                let begins = own.is_some() || is_gap;
                if begins && matches!(last, Some(HtmlBlock::ListItem { .. })) {
                    delimiter = if delimiter == '.' { ')' } else { '.' };
                }
                format!("{}{delimiter} ", count.next(level, own))
            } else {
                count.bullet(level);
                "- ".to_owned()
            };
            indents.push(indent + marker.len());
            let is_apart = last.is_some_and(|last| !matches!(last, HtmlBlock::ListItem { .. }));
            if last.is_some() {
                out.push_str(if is_apart { "\n\n" } else { "\n" });
            }
            let inner = " ".repeat(indent + marker.len());
            let _ = write!(
                out,
                "{:indent$}{marker}{}",
                "",
                text.replace('\n', &format!("\n{inner}"))
            );
            (last, is_gap) = (Some(of), false);
            continue;
        }
        count.end();
        indents.clear();
        match of {
            HtmlBlock::Divider => text.push_str("---"),
            HtmlBlock::Code => {
                let info = rules
                    .language
                    .and_then(|k| block.attributes.get(&k))
                    .map_or("", String::as_str);
                write_code(block.text.as_str(), info, &mut text);
            }
            _ => write_text(rules, &block.text, &mut text, clipboard),
        }
        let front = match of {
            HtmlBlock::Heading(level) => {
                // A heading is one line.
                text = text.replace("\\\n", if clipboard { " " } else { "<br>" });
                if !clipboard
                    && let Some(last) = text.chars().next_back()
                    && matches!(last, ' ' | '\t')
                {
                    text.pop();
                    text.push_str(if last == '\t' { "&#9;" } else { "&#32;" });
                }
                format!("{} ", "#".repeat(level.clamp(1, 6).into()))
            }
            HtmlBlock::Quote => {
                text = text.replace('\n', "\n> ");
                "> ".to_owned()
            }
            _ => String::new(),
        };
        // Markdown has no empty blocks. A list behind one is a new list all the same.
        if text.is_empty() && of == HtmlBlock::Paragraph {
            if clipboard {
                is_gap = true;
                continue;
            }
            text.push_str("<p></p>");
        }
        push(&mut out, last.is_some(), &format!("{front}{text}"));
        last = Some(of);
    }
    out
}

/// Appends a block, with an empty line in front of it.
fn push(out: &mut String, is_next: bool, text: &str) {
    if is_next {
        out.push_str("\n\n");
    }
    out.push_str(text);
}
