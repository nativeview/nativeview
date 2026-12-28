//! How an element of a page looks, as far as it matters for its text.

use nativeview_crdt::CrdtValue;

use super::signs::{Numbers, Signs};
use super::{HtmlMark, is_safe, yes};

/// What an element hands on to what is inside of it.
#[derive(Debug, Clone, Default)]
pub(super) struct Look {
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) underline: bool,
    pub(super) strikethrough: bool,
    pub(super) code: bool,
    pub(super) is_code_block: bool,
    pub(super) link: Option<String>,
    /// [`HtmlMark::Superscript`] or [`HtmlMark::Subscript`].
    pub(super) script: Option<HtmlMark>,
    /// The font whose letters are signs, and whether Word says that these are.
    pub(super) signs: Option<Signs>,
    pub(super) is_sign: bool,
    /// The spaces Word writes for a tab, which are no text.
    pub(super) filler: bool,
    pub(super) tabs: usize,
    /// How the style of the page numbers a list, and whether it shows nothing in front of the items.
    pub(super) numbers: Option<Numbers>,
    pub(super) is_bare_list: bool,
    /// Not on the page.
    pub(super) hidden: bool,
    /// Colors of the letters and behind them, where the page names them.
    pub(super) ink: Option<[u8; 3]>,
    pub(super) ground: Option<[u8; 3]>,
    /// The marker of a list item, which Word writes as text.
    pub(super) marker: bool,
    /// Spaces and line breaks count.
    pub(super) keeps_space: bool,
}

/// The declarations of a `style` attribute. A ";" in quotes or brackets ends none.
pub(super) fn declarations(style: &str) -> impl Iterator<Item = (String, String)> + '_ {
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
        #[expect(clippy::disallowed_methods, reason = "cold clipboard HTML paste boundary normalizes CSS declarations")]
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
            "vertical-align" => {
                self.script = match value {
                    "super" => Some(HtmlMark::Superscript),
                    "sub" => Some(HtmlMark::Subscript),
                    _ => None,
                }
            }
            "font" => self.signs = None,
            "font-family" | "mso-symbol-font-family" => self.signs = Signs::of(value),
            "mso-char-type" => self.is_sign = value == "symbol",
            "mso-tab-count" => {
                let count = value.split(' ').next().and_then(|n| n.parse().ok());
                self.tabs = count.unwrap_or(1).min(32);
                self.filler = true;
            }
            "list-style" | "list-style-type" => {
                self.numbers = value.split(' ').find_map(Numbers::of);
                self.is_bare_list = value.split(' ').any(|part| part == "none");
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

    pub(super) fn enter(&mut self, name: &str, attributes: &[(String, String)]) {
        match name {
            "b" | "strong" | "th" => self.bold = true,
            "i" | "em" | "cite" | "dfn" | "var" => self.italic = true,
            "u" | "ins" => self.underline = true,
            "s" | "strike" | "del" => self.strikethrough = true,
            "sup" => self.script = Some(HtmlMark::Superscript),
            "sub" => self.script = Some(HtmlMark::Subscript),
            // Pages write a block of code as `<pre><code>`: that is its kind, no formatting.
            "code" | "kbd" | "samp" | "tt" => self.code = !self.is_code_block,
            "pre" => (self.keeps_space, self.is_code_block) = (true, true),
            "ul" | "ol" => (self.numbers, self.is_bare_list) = (None, false),
            "a" => {
                let address = attributes.iter().find(|(name, _)| name == "href");
                self.link = address
                    .map(|(_, address)| address.trim())
                    // "#x" is a place in the page it comes from.
                    .filter(|address| is_safe(address) && !address.starts_with('#'))
                    .map(str::to_owned);
            }
            _ => {}
        }
        for (name, value) in attributes {
            match name.as_str() {
                "style" => declarations(value).for_each(|(name, value)| self.apply(&name, &value)),
                "hidden" => self.hidden |= value != "until-found",
                "face" => self.signs = Signs::of(value),
                "data-nv-marker" => self.marker = true,
                #[expect(clippy::disallowed_methods, reason = "cold clipboard HTML paste boundary normalizes bgcolor value")]
                "bgcolor" => self.ground = color(&value.to_ascii_lowercase()).or(self.ground),
                _ => {}
            }
        }
    }

    pub(super) fn marks(&self) -> impl Iterator<Item = (HtmlMark, CrdtValue)> + '_ {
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
        let script = self.script.map(|script| (script, yes()));
        let link = self
            .link
            .iter()
            .map(|to| (HtmlMark::Link, CrdtValue::Utf8(to.clone())));
        plain.chain(script).chain(link)
    }
}
