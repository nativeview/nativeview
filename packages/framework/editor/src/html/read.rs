//! From HTML to a fragment.

use nativeview_crdt::CrdtValue;

use super::look::{Look, declarations};
use super::signs::{Numbers, is_number, small};
use super::table::Table;
use super::tokens::{Token, Tokens, copied, notes, unescape};
use super::{BlockPlace, Count, HtmlBlock, HtmlMark, HtmlRules, MAX_LEVEL, Pasted};
use crate::fragment::FragmentBlock;
use crate::rich::RichText;

struct Element {
    name: String,
    look: Look,
    /// The block to go on with behind it.
    outer: Option<Kind>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Kind {
    block: HtmlBlock,
    level: usize,
}

const PLAIN: Kind = Kind {
    block: HtmlBlock::Paragraph,
    level: 0,
};

struct List {
    /// `None` for one with bullets.
    numbers: Option<Numbers>,
    /// The number of its next item.
    next: u32,
}

struct Reader<'r> {
    rules: &'r HtmlRules,
    stack: Vec<Element>,
    look: Look,
    lists: Vec<List>,
    tables: Vec<Table>,
    kind: Kind,
    text: String,
    runs: Vec<(std::ops::Range<usize>, HtmlMark, CrdtValue)>,
    /// A space is due if a word follows, looking like the place it stands at.
    space: Option<Look>,
    /// What stands in front of the item at hand.
    marker: String,
    /// The item has no block yet. What follows its first one is no item of its own.
    is_new_item: bool,
    count: Count,
    /// The block is there even without text: an empty paragraph.
    started: bool,
    out: Pasted,
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "li"
            | "ul"
            | "ol"
            | "blockquote"
            | "pre"
            | "table"
            | "tbody"
            | "thead"
            | "tfoot"
            | "tr"
            | "caption"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "aside"
            | "nav"
            | "figure"
            | "figcaption"
            | "address"
            | "dl"
            | "dt"
            | "dd"
            | "form"
            | "fieldset"
            | "details"
            | "summary"
            | "center"
            | "body"
            | "html"
    ) || heading(name).is_some()
}

fn heading(name: &str) -> Option<u8> {
    let level = name.strip_prefix('h')?.parse().ok()?;
    (1..=6).contains(&level).then_some(level)
}

impl Reader<'_> {
    /// Ends the block at hand, if there is one.
    fn finish(&mut self) {
        self.space = None;
        if !std::mem::take(&mut self.started) && self.text.is_empty() {
            return;
        }
        // Word puts a space that does not break into a paragraph to keep it open.
        if self.text.trim_matches(['\u{a0}', ' ']).is_empty() {
            self.cut(0);
        }
        self.cut(self.text.trim_end_matches([' ', '\n']).len());
        let place = self.place();
        let mut rich = RichText::new(&std::mem::take(&mut self.text));
        for (range, mark, value) in std::mem::take(&mut self.runs) {
            if let Some(kind) = self.rules.mark(mark) {
                rich = rich.with_mark(range, kind, value);
            }
        }
        let block = self.rules.fragment_block(place, rich);
        self.out.fragment.blocks.push(block);
    }

    /// Forgets the text at hand from byte `end` on.
    fn cut(&mut self, end: usize) {
        self.text.truncate(end);
        self.runs.retain_mut(|(range, ..)| {
            range.end = range.end.min(end);
            range.start < range.end
        });
    }

    /// Puts something in front of the text at hand.
    fn prefix(&mut self, text: &str) {
        self.text.insert_str(0, text);
        for (range, ..) in &mut self.runs {
            *range = range.start + text.len()..range.end + text.len();
        }
    }

    /// What the block at hand is, and the marker it needs. One that the application cannot show goes
    /// into the text.
    fn place(&mut self) -> BlockPlace {
        let Kind { mut block, level } = self.kind;
        let marker = std::mem::take(&mut self.marker);
        let plain = |block| BlockPlace {
            block,
            level: 0,
            marker: None,
        };
        let HtmlBlock::ListItem { numbered } = &mut block else {
            self.count.end();
            return plain(block);
        };
        if !std::mem::take(&mut self.is_new_item) {
            self.count.end();
            return plain(HtmlBlock::Paragraph);
        }
        if !marker.is_empty() {
            *numbered = is_number(&marker);
        }
        let is_numbered = *numbered;
        let known = self.rules.names(block);
        if !is_numbered {
            if known {
                self.count.bullet(level);
                return BlockPlace {
                    block,
                    level,
                    marker: None,
                };
            }
            self.count.end();
            self.prefix("• ");
            return plain(HtmlBlock::Paragraph);
        }
        let expected = format!("{}.", self.count.expected(level));
        let own = Some(marker).filter(|own| !own.is_empty() && *own != expected);
        if known && (own.is_none() || self.rules.marker.is_some()) {
            self.count.next(level, own.as_deref());
            return BlockPlace {
                block,
                level,
                marker: own,
            };
        }
        self.prefix(&format!("{} ", own.unwrap_or(expected)));
        self.count.end();
        plain(HtmlBlock::Paragraph)
    }

    fn begin(&mut self, kind: Kind) {
        self.finish();
        self.kind = kind;
    }

    fn put(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        self.started = true;
        let end = self.text.len();
        for (mark, value) in self.look.marks() {
            // Goes on with a run that ends here.
            let last = self.runs.iter_mut().rev().find(|(_, m, _)| *m == mark);
            match last {
                Some((range, _, v)) if range.end == start && *v == value => range.end = end,
                _ => self.runs.push((start..end, mark, value)),
            }
        }
    }

    fn write(&mut self, raw: &str) {
        let text: String = unescape(raw).replace("\r\n", "\n").replace('\r', "\n");
        // Signs that show nothing: tags for programs, and the mark of the byte order.
        let is_ghost = |c: char| matches!(c, '\u{e0000}'..='\u{e007f}' | '\u{feff}' | '\u{200b}');
        let text: String = text
            .chars()
            .filter(|&c| !is_ghost(c) && (!c.is_control() || matches!(c, '\n' | '\t')))
            .collect();
        let look = &self.look;
        if look.hidden || (look.ink.is_some() && look.ink == look.ground) {
            let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !words.is_empty() && !self.look.marker {
                self.out.hidden.push(words);
            }
            return;
        }
        if self.look.marker {
            let marker = text.trim_matches(['\u{a0}', ' ', '\n']);
            if matches!(self.kind.block, HtmlBlock::ListItem { .. }) {
                self.marker.push_str(marker);
            } else if is_number(marker) {
                // A heading has its number in its text.
                self.put(marker);
                self.owe_space();
            }
            return;
        }
        if self.look.filler && text.trim_matches(['\u{a0}', ' ', '\n']).is_empty() {
            return;
        }
        let text = self.as_seen(text);
        if self.look.keeps_space {
            self.flush_space();
            return self.put(&text);
        }
        let is_space = |c: char| c.is_ascii_whitespace();
        for (ix, word) in text.split(is_space).enumerate() {
            // Between two words was at least one space.
            if ix > 0 {
                self.owe_space();
            }
            if !word.is_empty() {
                self.flush_space();
                self.put(word);
            }
        }
    }

    /// The letters that a font of signs shows, and small numbers for an application without them.
    fn as_seen(&self, text: String) -> String {
        let look = &self.look;
        let text = match look.signs {
            Some(signs) => text.chars().map(|c| signs.show(c, look.is_sign)).collect(),
            None => text,
        };
        match look
            .script
            .filter(|&script| self.rules.mark(script).is_none())
        {
            Some(script) => small(&text, script == HtmlMark::Superscript).unwrap_or(text),
            None => text,
        }
    }

    /// Signs around struck text, for an application that cannot strike it: read as text that counts
    /// it would say the opposite.
    fn strike(&mut self, name: &str, look: &Look) {
        let is_struck = matches!(name, "s" | "strike" | "del");
        if is_struck && self.rules.mark(HtmlMark::Strikethrough).is_none() && !look.hidden {
            self.flush_space();
            self.put("~~");
        }
    }

    fn picture(&mut self, attributes: &[(String, String)]) {
        let value = |name: &str| {
            attributes
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.trim())
        };
        // Pages count their visitors with pictures of one dot.
        if ["width", "height"]
            .iter()
            .any(|side| matches!(value(side), Some("0" | "1")))
        {
            return;
        }
        let words = value("alt").unwrap_or_default().split_whitespace();
        let words = words.collect::<Vec<_>>().join(" ");
        if !words.is_empty() && !words.contains(char::is_alphanumeric) {
            // A smiley is a letter that some pages draw.
            self.flush_space();
            return self.put(&words);
        }
        self.out.pictures += 1;
        if !words.is_empty() {
            self.flush_space();
            self.put(&format!("[{words}]"));
        }
    }

    fn owe_space(&mut self) {
        if self.space.is_none() {
            self.space = Some(self.look.clone());
        }
    }

    fn flush_space(&mut self) {
        let Some(look) = self.space.take() else {
            return;
        };
        if !self.text.is_empty() && !self.text.ends_with([' ', '\n', '\t']) {
            let now = std::mem::replace(&mut self.look, look);
            self.put(" ");
            self.look = now;
        }
    }

    fn open(&mut self, name: String, attributes: &[(String, String)], empty: bool) {
        // A page may leave out the end of these.
        match name.as_str() {
            "li" => self.close_open("li", &["ul", "ol"]),
            "p" => self.close_open("p", &["td", "th", "li", "blockquote", "div"]),
            "td" | "th" => {
                self.close_open("td", &["tr", "table"]);
                self.close_open("th", &["tr", "table"]);
            }
            "tr" => self.close_open("tr", &["table"]),
            _ => {}
        }
        let mut look = self.look.clone();
        look.enter(&name, attributes);
        let value = |name: &str| {
            attributes
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.as_str())
        };
        let outer = is_block(&name).then_some(self.kind);
        match name.as_str() {
            "br" => {
                // "clear" ends a page or a line of notes, and only within a text also its line.
                if !look.hidden && (value("clear").is_none() || !self.text.is_empty()) {
                    self.space = None;
                    self.put("\n");
                }
                return;
            }
            "img" => {
                if !look.hidden {
                    self.picture(attributes);
                }
                return;
            }
            "input" => {
                if value("type") == Some("checkbox") && !look.hidden {
                    self.flush_space();
                    self.put(if value("checked").is_some() {
                        "☑"
                    } else {
                        "☐"
                    });
                    self.owe_space();
                }
                return;
            }
            "hr" => {
                if !look.hidden {
                    self.begin(self.kind);
                    self.count.end();
                    let line = self.rules.kind(HtmlBlock::Divider).to_owned();
                    if line != self.rules.kind(HtmlBlock::Paragraph) {
                        self.out.fragment.blocks.push(FragmentBlock {
                            kind: line,
                            ..FragmentBlock::default()
                        });
                    }
                }
                return;
            }
            "td" | "th" => {
                let span = |name| value(name).and_then(|n| n.trim().parse().ok()).unwrap_or(1);
                let table = self.tables.last_mut();
                let tabs = table.map_or(0, |t| t.cell(span("colspan"), span("rowspan")));
                if tabs > 0 {
                    self.space = None;
                    self.put(&"\t".repeat(tabs));
                }
                let start = self.text.len();
                if let Some(table) = self.tables.last_mut() {
                    table.start = start;
                }
            }
            _ if empty => return,
            _ if outer.is_some() => {
                // A cell is a part of its row, whatever is in it.
                let in_cell = self
                    .stack
                    .iter()
                    .rev()
                    .any(|e| matches!(e.name.as_str(), "td" | "th"));
                if in_cell && name != "tr" {
                    self.owe_space();
                    let marker = (name == "li").then(|| self.count_item(attributes, &look));
                    if let Some(marker) = marker.filter(|marker| !marker.is_empty()) {
                        self.flush_space();
                        self.put(&marker);
                        self.owe_space();
                    }
                } else {
                    let item = (name == "li").then(|| self.item(attributes, &look));
                    let kind = item.unwrap_or_else(|| self.kind_of(&name, attributes));
                    // `<li><p>`: what has no text of its own yet is the block inside.
                    self.started &= !self.text.is_empty();
                    self.begin(kind);
                    self.started = matches!(name.as_str(), "p" | "li") || heading(&name).is_some();
                    let is_item = matches!(kind.block, HtmlBlock::ListItem { .. });
                    self.is_new_item |= is_item && (name == "li" || kind != outer.unwrap_or(kind));
                }
            }
            _ => {}
        }
        match name.as_str() {
            "ul" | "ol" => {
                let numbers = look.numbers.or(value("type").and_then(Numbers::of));
                self.lists.push(List {
                    numbers: (name == "ol").then(|| numbers.unwrap_or(Numbers::Decimal)),
                    next: value("start").and_then(|n| n.parse().ok()).unwrap_or(1),
                });
            }
            "table" => self.tables.push(Table::default()),
            "tr" => {
                if let Some(table) = self.tables.last_mut() {
                    table.row();
                }
            }
            _ => {}
        }
        if look.filler && !self.look.filler && !look.hidden && !look.marker {
            self.space = None;
            self.put(&"\t".repeat(look.tabs));
        }
        self.strike(&name, &look);
        self.stack.push(Element {
            name,
            look: std::mem::replace(&mut self.look, look),
            outer,
        });
    }

    /// Counts an `<li>` and returns the number in front of it. Empty: it has none.
    fn count_item(&mut self, attributes: &[(String, String)], look: &Look) -> String {
        let Some(list) = self.lists.last_mut() else {
            return String::new();
        };
        let Some(numbers) = list.numbers else {
            return String::new();
        };
        let value = attributes.iter().find(|(name, _)| name == "value");
        let value = value.and_then(|(_, value)| value.trim().parse().ok());
        let number: u32 = value.unwrap_or(list.next);
        list.next = number.saturating_add(1);
        if look.is_bare_list {
            return String::new();
        }
        look.numbers.unwrap_or(numbers).marker(number)
    }

    /// The item that an `<li>` begins.
    fn item(&mut self, attributes: &[(String, String)], look: &Look) -> Kind {
        // The block before still needs its own marker.
        self.started &= !self.text.is_empty();
        self.finish();
        self.marker = self.count_item(attributes, look);
        if look.is_bare_list {
            return PLAIN;
        }
        Kind {
            block: HtmlBlock::ListItem {
                numbered: !self.marker.is_empty(),
            },
            level: self.lists.len().saturating_sub(1).min(MAX_LEVEL),
        }
    }

    fn kind_of(&self, name: &str, attributes: &[(String, String)]) -> Kind {
        let of = |block, level| Kind { block, level };
        if let Some(level) = heading(name) {
            return of(HtmlBlock::Heading(level), 0);
        }
        let value = |name: &str| {
            attributes
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.as_str())
        };
        match name {
            "blockquote" => of(HtmlBlock::Quote, 0),
            "pre" => of(HtmlBlock::Code, 0),
            "p" => {
                if let Some(level) = value("data-nv-level").and_then(|level| level.parse().ok()) {
                    let level = MAX_LEVEL.min(level);
                    return of(HtmlBlock::ListItem { numbered: false }, level);
                }
                // "l0 level2 lfo1": Word's lists are paragraphs.
                let mut style = value("style").into_iter().flat_map(declarations);
                let list = style.find(|(name, _)| name == "mso-list");
                let level = list.and_then(|(_, value)| {
                    let mut parts = value.split(' ');
                    parts.find_map(|part| part.strip_prefix("level")?.parse::<usize>().ok())
                });
                if let Some(level) = level {
                    let level = level.clamp(1, 9) - 1;
                    return of(HtmlBlock::ListItem { numbered: false }, level);
                }
                // Word's names for what HTML has elements for.
                match value("class").and_then(|class| class.split(' ').next()) {
                    Some("MsoTitle") => of(HtmlBlock::Heading(1), 0),
                    Some("MsoHeading7" | "MsoHeading8" | "MsoHeading9") => {
                        of(HtmlBlock::Heading(6), 0)
                    }
                    Some("MsoQuote" | "MsoIntenseQuote") => of(HtmlBlock::Quote, 0),
                    _ => self.kind,
                }
            }
            "table" | "tr" => PLAIN,
            _ => self.kind,
        }
    }

    /// Word keeps empty cells open with a space.
    fn end_cell(&mut self) {
        let start = self.tables.last().map_or(usize::MAX, |table| table.start);
        let is_blank = |text: &str| text.trim_matches(['\u{a0}', ' ']).is_empty();
        if self.text.get(start..).is_some_and(is_blank) {
            self.space = None;
            self.cut(start);
        }
    }

    fn read(&mut self, html: &str) {
        for token in Tokens::new(html) {
            match token {
                Token::Text(text) => self.write(text),
                Token::Open {
                    name,
                    attributes,
                    empty,
                } => self.open(name, &attributes, empty),
                Token::Close(name) => self.close(&name),
            }
        }
        self.finish();
        self.stack.clear();
        self.lists.clear();
        self.tables.clear();
        self.look = Look::default();
        self.kind = PLAIN;
    }

    /// Closes an element that its page left open, unless one of `walls` is around the place.
    fn close_open(&mut self, name: &str, walls: &[&str]) {
        let around = self.stack.iter().rev();
        let mut around = around.take_while(|e| !walls.contains(&e.name.as_str()));
        if around.any(|e| e.name == name) {
            self.close(name);
        }
    }

    fn close(&mut self, name: &str) {
        let Some(at) = self.stack.iter().rposition(|e| e.name == name) else {
            return;
        };
        while self.stack.len() > at {
            let Some(element) = self.stack.pop() else {
                return;
            };
            let look = std::mem::replace(&mut self.look, element.look);
            self.strike(&element.name, &look);
            match element.name.as_str() {
                "ul" | "ol" => {
                    self.lists.pop();
                }
                "table" => {
                    self.tables.pop();
                }
                "td" | "th" => self.end_cell(),
                _ => {}
            }
            if let Some(outer) = element.outer {
                let in_cell = self
                    .stack
                    .iter()
                    .any(|e| matches!(e.name.as_str(), "td" | "th"));
                if in_cell && element.name != "tr" {
                    self.owe_space();
                } else {
                    self.begin(outer);
                }
            }
        }
    }
}

pub(super) fn read(rules: &HtmlRules, html: &str) -> Pasted {
    let mut reader = Reader {
        rules,
        stack: Vec::new(),
        look: Look::default(),
        lists: Vec::new(),
        tables: Vec::new(),
        kind: PLAIN,
        text: String::new(),
        runs: Vec::new(),
        space: None,
        marker: String::new(),
        is_new_item: false,
        count: Count::default(),
        started: false,
        out: Pasted::default(),
    };
    reader.read(copied(html));
    // Word puts the notes of what was copied behind it.
    reader.read(notes(html));
    reader.out
}
