//! Block recognition is iterative. List depth is capped by the clipboard's level limit,
//! and nested quote markers stay literal inside the outer quote.

use super::super::{BlockPlace, Count, HtmlBlock, HtmlRules, MAX_COLUMNS, MAX_LEVEL};
use super::inline;
use crate::{Fragment, RichText};

pub(in crate::html) fn read(rules: &HtmlRules, source: &str) -> Fragment {
    let source = source
        .replace("\r\n", "\n")
        .replace(['\r', crate::SEPARATOR], "\n")
        .replace('\0', "�");
    let lines: Vec<_> = source.split_terminator('\n').collect();
    let mut out = Fragment::default();
    let mut count = Count::default();
    let mut indents = Vec::new();
    let mut at = 0;
    while let Some(&raw) = lines.get(at) {
        let line = raw.trim_start_matches([' ', '\t']);
        at += 1;
        if line.is_empty() {
            continue;
        }
        let mut place = BlockPlace::plain(HtmlBlock::Paragraph);
        let mut attrs = Vec::new();
        let mut prefix = None;
        let mut text = if line == "<p></p>" {
            RichText::default()
        } else if let Some((delimiter, width, info)) = fence(line) {
            let start = at;
            while let Some(next) = lines.get(at) {
                let t = next.trim_end_matches([' ', '\t']);
                let t = t.trim_start_matches(' ');
                if next.len() - next.trim_start_matches(' ').len() <= 3
                    && t.len() >= width
                    && t.chars().all(|c| c == delimiter)
                {
                    break;
                }
                at += 1;
            }
            let indent = (raw.len() - line.len()).min(3);
            let code: Vec<_> = lines[start..at]
                .iter()
                .map(|line| {
                    let spaces = line.len() - line.trim_start_matches(' ').len();
                    &line[indent.min(spaces)..]
                })
                .collect();
            at += usize::from(at < lines.len());
            place.block = HtmlBlock::Code;
            if let Some(key) = rules.language
                && rules.names(place.block)
                && !info.is_empty()
            {
                attrs.push((key, info.to_owned()));
            }
            RichText::new(&code.join("\n"))
        } else if let Some((level, title)) = heading(line) {
            place.block = HtmlBlock::Heading(level);
            inline::read(rules, title)
        } else if divider(line) {
            if rules.names(HtmlBlock::Divider) {
                place.block = HtmlBlock::Divider;
                RichText::default()
            } else {
                RichText::new(line)
            }
        } else if let Some(first) = quote(line) {
            place.block = HtmlBlock::Quote;
            let mut quoted = vec![first];
            while let Some(next) = lines.get(at).and_then(|s| quote(s.trim_start_matches(' '))) {
                quoted.push(next);
                at += 1;
            }
            inline::read(rules, &quoted.join("\n"))
        } else if let Some((number, body)) = item(line) {
            let indent = indentation(raw);
            while indents.last().is_some_and(|&last| last >= indent) {
                indents.pop();
            }
            let level = indents.len().min(MAX_LEVEL);
            if level < MAX_LEVEL {
                indents.push(indent);
            }
            (place, prefix) = rules.list_place(&mut count, level, number.is_some(), number);
            let mut body = body;
            if let Some((checked, rest)) = task(body)
                && let Some(key) = rules.checked
                && matches!(place.block, HtmlBlock::ListItem { .. })
            {
                attrs.push((key, checked.to_string()));
                body = rest;
            }
            let mut content = vec![if body == "&nbsp;" { "" } else { body }];
            while let Some(&next) = lines.get(at) {
                let t = next.trim_start_matches([' ', '\t']);
                if t.is_empty() || item(t).is_some() || divider(t) || indentation(next) <= indent {
                    break;
                }
                content.push(t);
                at += 1;
            }
            inline::read(rules, &content.join("\n"))
        } else if let Some(columns) = lines.get(at).and_then(|next| table_columns(line, next)) {
            count.end();
            indents.clear();
            let mut row = line;
            at += 1;
            loop {
                let mut text = RichText::default();
                let cells = cells(row);
                for (i, cell) in cells.iter().enumerate() {
                    if i > 0 {
                        text.text.push('\t');
                    }
                    let offset = text.text.len();
                    let cell = inline::read(rules, &cell.replace("\\|", "|"));
                    text.text.push_str(cell.as_str());
                    for (range, kind, value) in cell.marks {
                        text.marks
                            .push((offset + range.start..offset + range.end, kind, value));
                    }
                }
                // A short row has empty cells. Keep even surplus cells to avoid data loss.
                text.text.extend(std::iter::repeat_n(
                    '\t',
                    columns.saturating_sub(cells.len().max(1)),
                ));
                inline::canonicalize(&mut text);
                out.blocks
                    .push(rules.fragment_block(BlockPlace::plain(HtmlBlock::Paragraph), text));
                let Some(next) = lines.get(at).map(|s| s.trim()) else {
                    break;
                };
                if !next.contains('|') || starts_block(next) {
                    break;
                }
                row = next;
                at += 1;
            }
            continue;
        } else {
            let mut content = vec![line];
            while let Some(&next) = lines.get(at) {
                let t = next.trim_start_matches([' ', '\t']);
                if let Some(level) = setext(t) {
                    place.block = HtmlBlock::Heading(level);
                    at += 1;
                    break;
                }
                if t.is_empty() || starts_block(t) {
                    break;
                }
                content.push(t);
                at += 1;
            }
            inline::read(rules, &content.join("\n"))
        };
        if !matches!(place.block, HtmlBlock::ListItem { .. }) {
            count.end();
            indents.clear();
        }
        if let Some(prefix) = prefix {
            text.text.insert_str(0, &prefix);
            for (r, _, _) in &mut text.marks {
                *r = r.start + prefix.len()..r.end + prefix.len();
            }
        }
        let mut block = rules.fragment_block(place, text);
        block.attributes.extend(attrs);
        out.blocks.push(block);
    }
    out
}

fn starts_block(line: &str) -> bool {
    line.starts_with('>')
        || heading(line).is_some()
        || divider(line)
        || item(line).is_some()
        || fence(line).is_some()
}

fn fence(line: &str) -> Option<(char, usize, &str)> {
    let c = line.chars().next()?;
    if !matches!(c, '`' | '~') {
        return None;
    }
    let rest = line.trim_start_matches(c);
    let len = line.len() - rest.len();
    (len >= 3 && (c != '`' || !rest.contains('`'))).then_some((c, len, rest.trim()))
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let tail = line.trim_start_matches('#');
    let level = line.len() - tail.len();
    if !(1..=6).contains(&level) || !separated(tail) {
        return None;
    }
    let title = tail.trim_end_matches([' ', '\t']);
    let stripped = title.trim_end_matches('#');
    let title = if stripped.ends_with([' ', '\t']) {
        stripped
    } else {
        title
    };
    Some((level as u8, title.trim_matches([' ', '\t'])))
}

fn setext(line: &str) -> Option<u8> {
    let line = line.trim_end_matches([' ', '\t']);
    let c = line.chars().next()?;
    if !matches!(c, '=' | '-') || !line.chars().all(|other| other == c) {
        return None;
    }
    Some(if c == '=' { 1 } else { 2 })
}

fn divider(line: &str) -> bool {
    let Some(c @ ('-' | '*' | '_')) = line.chars().next() else {
        return false;
    };
    let mut n = 0;
    for ch in line.chars() {
        if ch == c {
            n += 1;
        } else if !matches!(ch, ' ' | '\t') {
            return false;
        }
    }
    n >= 3
}

fn quote(s: &str) -> Option<&str> {
    let body = s.strip_prefix('>')?;
    Some(body.strip_prefix([' ', '\t']).unwrap_or(body))
}

fn indentation(line: &str) -> usize {
    line.bytes()
        .take_while(|c| matches!(c, b' ' | b'\t'))
        .fold(0, |n, c| n + if c == b'\t' { 4 - n % 4 } else { 1 })
}

fn separated(s: &str) -> bool {
    s.is_empty() || s.starts_with([' ', '\t'])
}

fn item(line: &str) -> Option<(Option<String>, &str)> {
    let (marker, tail) = if let Some(rest) = line.strip_prefix(['-', '+', '*']) {
        (None, rest)
    } else {
        let n = line.bytes().take(10).take_while(u8::is_ascii_digit).count();
        if !(1..=9).contains(&n) {
            return None;
        }
        (
            Some(format!("{}.", &line[..n])),
            line[n..].strip_prefix(['.', ')'])?,
        )
    };
    separated(tail).then(|| (marker, tail.trim_start_matches([' ', '\t'])))
}

fn task(body: &str) -> Option<(bool, &str)> {
    let check = match body.get(..3)? {
        "[x]" | "[X]" => true,
        "[ ]" => false,
        _ => return None,
    };
    let tail = &body[3..];
    separated(tail).then(|| (check, tail.trim_start_matches([' ', '\t'])))
}

fn cells(line: &str) -> Vec<&str> {
    let line = line.trim();
    let mut escaped = false;
    let mut start = 0;
    let mut out = Vec::new();
    for (i, c) in line.char_indices() {
        if c == '|' && !escaped {
            if i != 0 {
                out.push(line[start..i].trim());
            }
            start = i + 1;
        }
        escaped = c == '\\' && !escaped;
    }
    if start < line.len() {
        out.push(line[start..].trim());
    }
    out
}

fn table_columns(header: &str, separator: &str) -> Option<usize> {
    if !header.contains('|') || !separator.contains('|') {
        return None;
    }
    let columns = cells(separator);
    if columns.is_empty()
        || columns.len() > MAX_COLUMNS
        || !columns.iter().all(|cell| {
            let left = cell.strip_prefix(':').unwrap_or(cell);
            let dashes = left.strip_suffix(':').unwrap_or(left);
            !dashes.is_empty() && dashes.bytes().all(|c| c == b'-')
        })
    {
        return None;
    }
    (cells(header).len() == columns.len()).then_some(columns.len())
}
