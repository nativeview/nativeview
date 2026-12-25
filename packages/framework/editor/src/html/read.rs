//! From HTML to a fragment.

use nativeview_crdt::CrdtValue;

use super::tokens::{Token, Tokens, copied, unescape};
use super::{HtmlBlock, HtmlMark, HtmlRules, Pasted, is_safe, yes};
use crate::fragment::FragmentBlock;
use crate::rich::RichText;

/// What an element hands on to what is inside of it.
#[derive(Debug, Clone, Default)]
struct Look {
    bold: bool,
    italic: bool,
    underline: bool,
    strikethrough: bool,
    code: bool,
    link: Option<String>,
    /// Not on the page.
    hidden: bool,
    /// Colors of the letters and behind them, where the page names them.
    ink: Option<[u8; 3]>,
    ground: Option<[u8; 3]>,
    /// The marker of a list item, which Word writes as text.
    marker: bool,
    /// Spaces and line breaks count.
    keeps_space: bool,
}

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

struct Reader<'r> {
    rules: &'r HtmlRules,
    stack: Vec<Element>,
    look: Look,
    /// Numbered or not, for every list around.
    lists: Vec<bool>,
    kind: Kind,
    text: String,
    runs: Vec<(std::ops::Range<usize>, HtmlMark, CrdtValue)>,
    /// A space is due if a word follows, looking like the place it stands at.
    space: Option<Look>,
    /// The marker Word wrote for the item at hand.
    marker: String,
    /// The block is there even without text: an empty paragraph.
    started: bool,
    cells: usize,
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

/// The declarations of a `style` attribute. A ";" in quotes or brackets ends none.
fn declarations(style: &str) -> impl Iterator<Item = (String, String)> + '_ {
    let (mut quote, mut depth) = (None, 0u32);
    let parts = style.split(move |c: char| {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, ';') if depth == 0 => return true,
            _ => {}
        }
        false
    });
    parts.filter_map(|part| {
        let (name, value) = part.split_once(':')?;
        let value = value.trim().trim_end_matches("!important").trim();
        Some((name.trim().to_ascii_lowercase(), value.to_ascii_lowercase()))
    })
}

/// Whether letters of this size cannot be seen.
fn is_tiny(size: &str) -> bool {
    let unit =
        size.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'));
    let Ok(number) = size[..size.len() - unit.len()].parse::<f32>() else {
        return false;
    };
    number
        < match unit {
            "em" | "rem" => 0.1,
            "%" => 10.0,
            _ => 2.0,
        }
}

/// The color a value names, as far as it is a plain one.
fn color(value: &str) -> Option<[u8; 3]> {
    if let Some(hex) = value.strip_prefix('#') {
        let digits: Vec<u8> = hex
            .chars()
            .map_while(|c| Some(c.to_digit(16)? as u8))
            .collect();
        return match digits[..] {
            [r, g, b] => Some([r * 17, g * 17, b * 17]),
            [a, b, c, d, e, f] => Some([a * 16 + b, c * 16 + d, e * 16 + f]),
            _ => None,
        };
    }
    if let Some(parts) = value.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')')) {
        let is_gap = |c: char| c == ',' || c.is_whitespace();
        let mut parts = parts.split(is_gap).filter(|part| !part.is_empty());
        let mut next = || parts.next()?.parse().ok();
        return Some([next()?, next()?, next()?]);
    }
    match value {
        "white" => Some([255; 3]),
        "black" => Some([0; 3]),
        _ => None,
    }
}

impl Look {
    fn apply(&mut self, name: &str, value: &str) {
        match name {
            "font-weight" => {
                self.bold = match value {
                    "bold" | "bolder" => true,
                    "normal" | "lighter" => false,
                    number => number.parse::<u32>().map_or(self.bold, |n| n >= 600),
                }
            }
            "font-style" => {
                self.italic = value.starts_with("italic") || value.starts_with("oblique")
            }
            "text-decoration" | "text-decoration-line" => {
                self.underline |= value.contains("underline");
                self.strikethrough |= value.contains("line-through");
            }
            "white-space" | "white-space-collapse" => {
                self.keeps_space = value.starts_with("pre") || value == "break-spaces";
            }
            "mso-spacerun" => self.keeps_space |= value == "yes",
            "mso-list" => self.marker |= value == "ignore",
            "display" => self.hidden |= value == "none",
            "visibility" => self.hidden |= value == "hidden" || value == "collapse",
            "mso-hide" => self.hidden |= value == "all",
            "font-size" => self.hidden |= is_tiny(value),
            "opacity" => self.hidden |= value.parse::<f32>().is_ok_and(|n| n < 0.05),
            "color" if value == "transparent" => self.hidden = true,
            "color" => self.ink = color(value).or(self.ink),
            "background" | "background-color" => self.ground = color(value).or(self.ground),
            // Word's name for the color of the paper.
            "mso-themecolor" => self.hidden |= value == "background1" && self.ground.is_none(),
            _ => {}
        }
    }

    fn enter(&mut self, name: &str, attributes: &[(String, String)]) {
        match name {
            "b" | "strong" | "th" => self.bold = true,
            "i" | "em" | "cite" | "dfn" | "var" => self.italic = true,
            "u" | "ins" => self.underline = true,
            "s" | "strike" | "del" => self.strikethrough = true,
            "code" | "kbd" | "samp" | "tt" => self.code = true,
            "pre" => self.keeps_space = true,
            "a" => {
                let address = attributes.iter().find(|(name, _)| name == "href");
                self.link = address
                    .map(|(_, address)| address.trim())
                    .filter(|address| is_safe(address))
                    .map(str::to_owned);
            }
            _ => {}
        }
        for (name, value) in attributes {
            match name.as_str() {
                "style" => declarations(value).for_each(|(name, value)| self.apply(&name, &value)),
                "hidden" => self.hidden |= value != "until-found",
                "bgcolor" => self.ground = color(&value.to_ascii_lowercase()).or(self.ground),
                _ => {}
            }
        }
    }

    fn marks(&self) -> impl Iterator<Item = (HtmlMark, CrdtValue)> + '_ {
        let plain = [
            (self.bold, HtmlMark::Bold),
            (self.italic, HtmlMark::Italic),
            // The line below a link is the page's.
            (self.underline && self.link.is_none(), HtmlMark::Underline),
            (self.strikethrough, HtmlMark::Strikethrough),
            (self.code, HtmlMark::Code),
        ];
        let plain = plain
            .into_iter()
            .filter(|(on, _)| *on)
            .map(|(_, mark)| (mark, yes()));
        let link = self
            .link
            .iter()
            .map(|to| (HtmlMark::Link, CrdtValue::Utf8(to.clone())));
        plain.chain(link)
    }
}

impl Reader<'_> {
    /// Ends the block at hand, if there is one.
    fn finish(&mut self) {
        let text = std::mem::take(&mut self.text);
        let runs = std::mem::take(&mut self.runs);
        let marker = std::mem::take(&mut self.marker);
        self.space = None;
        if !std::mem::take(&mut self.started) && text.is_empty() {
            return;
        }
        let mut kind = self.kind;
        if let HtmlBlock::ListItem { numbered } = &mut kind.block
            && !marker.is_empty()
        {
            // "1.", "a)", "iv." number an item; a bullet is one sign, in some fonts a letter.
            let marker = marker.trim();
            *numbered = marker.ends_with(['.', ')']) && marker.len() > 1;
        }
        // Word puts a space that does not break into a paragraph to keep it open.
        let is_empty = text.trim_matches(['\u{a0}', ' ']).is_empty();
        let end = if is_empty {
            0
        } else {
            text.trim_end_matches([' ', '\n']).len()
        };
        let mut rich = RichText::new(&text[..end]);
        for (range, mark, value) in runs {
            if let Some(kind) = self.rules.mark(mark).filter(|_| range.start < end) {
                rich = rich.with_mark(range.start..range.end.min(end), kind, value);
            }
        }
        let block = self.rules.fragment_block(kind.block, kind.level, rich);
        self.out.fragment.blocks.push(block);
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
            self.marker
                .push_str(text.trim_matches(['\u{a0}', ' ', '\n']));
            return;
        }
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
        let outer = is_block(&name).then_some(self.kind);
        match name.as_str() {
            "br" => {
                if !look.hidden {
                    self.space = None;
                    self.put("\n");
                }
                return;
            }
            "hr" => {
                if !look.hidden {
                    self.begin(self.kind);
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
                if self.cells > 0 {
                    self.space = None;
                    self.put("\t");
                }
                self.cells += 1;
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
                } else {
                    let kind = self.kind_of(&name, attributes);
                    // `<li><p>`: what has no text of its own yet is the block inside.
                    self.started &= !self.text.is_empty();
                    self.begin(kind);
                    self.started = matches!(name.as_str(), "p" | "li") || heading(&name).is_some();
                }
            }
            _ => {}
        }
        match name.as_str() {
            "ul" => self.lists.push(false),
            "ol" => self.lists.push(true),
            "tr" => self.cells = 0,
            _ => {}
        }
        self.stack.push(Element {
            name,
            look: std::mem::replace(&mut self.look, look),
            outer,
        });
    }

    fn kind_of(&self, name: &str, attributes: &[(String, String)]) -> Kind {
        let depth = self.lists.len().saturating_sub(1);
        let of = |block, level| Kind { block, level };
        if let Some(level) = heading(name) {
            return of(HtmlBlock::Heading(level), 0);
        }
        match name {
            "li" => {
                let numbered = self.lists.last().copied().unwrap_or(false);
                of(HtmlBlock::ListItem { numbered }, depth)
            }
            "blockquote" => of(HtmlBlock::Quote, 0),
            "pre" => of(HtmlBlock::Code, 0),
            // "l0 level2 lfo1": Word's lists are paragraphs.
            "p" => {
                let style = attributes.iter().find(|(name, _)| name == "style");
                let list =
                    style.and_then(|(_, style)| declarations(style).find(|d| d.0 == "mso-list"));
                let level = list.and_then(|(_, value)| {
                    let level = value
                        .split(' ')
                        .find_map(|part| part.strip_prefix("level"))?;
                    level.parse::<usize>().ok()
                });
                level.map_or(self.kind, |level| {
                    of(
                        HtmlBlock::ListItem { numbered: false },
                        level.clamp(1, 9) - 1,
                    )
                })
            }
            "table" | "tr" => PLAIN,
            _ => self.kind,
        }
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
            self.look = element.look;
            if matches!(element.name.as_str(), "ul" | "ol") {
                self.lists.pop();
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
        kind: PLAIN,
        text: String::new(),
        runs: Vec::new(),
        space: None,
        marker: String::new(),
        started: false,
        cells: 0,
        out: Pasted::default(),
    };
    for token in Tokens::new(copied(html)) {
        match token {
            Token::Text(text) => reader.write(text),
            Token::Open {
                name,
                attributes,
                empty,
            } => reader.open(name, &attributes, empty),
            Token::Close(name) => reader.close(&name),
        }
    }
    reader.finish();
    reader.out
}
