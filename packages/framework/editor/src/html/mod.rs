//! Fragments as HTML and as text, for the clipboard.

mod look;
mod markdown;
mod nest;
mod plain;
mod read;
mod signs;
mod table;
mod tokens;
mod write;

use std::collections::BTreeMap;

use nativeview_crdt::CrdtValue;
use nativeview_crdt::text::MarkKind;

use crate::fragment::{Fragment, FragmentBlock};
use crate::rich::RichText;

/// A block as HTML knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HtmlBlock {
    /// `<p>`, and everything that is no other block.
    Paragraph,
    /// `<h1>` to `<h6>`.
    Heading(u8),
    /// An item of a list, and whether the list is numbered.
    ListItem {
        /// `<ol>` instead of `<ul>`.
        numbered: bool,
    },
    /// `<blockquote>`.
    Quote,
    /// `<pre>`.
    Code,
    /// `<hr>`.
    Divider,
}

/// Formatting as HTML knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HtmlMark {
    /// Bold letters.
    Bold,
    /// Italic letters.
    Italic,
    /// A line below.
    Underline,
    /// A line through.
    Strikethrough,
    /// `<code>`.
    Code,
    /// `<a href>`. Its value is the address.
    Link,
    /// Small and raised. Without a mark for it, numbers become letters of their own: "m²".
    Superscript,
    /// Small and lowered, as [`Self::Superscript`].
    Subscript,
}

/// Which HTML an application understands: every kind of block and formatting it names. The rest of a
/// pasted text keeps its words and loses its looks: the rows of a table become lines with tabs,
/// footnotes follow at the end, and a list whose numbers the application cannot show has them in its
/// text.
///
/// ```
/// use nativeview_crdt::text::{MarkExpand, MarkKind};
/// use nativeview_editor::{HtmlBlock, HtmlMark, HtmlRules};
///
/// const BOLD: MarkKind = MarkKind::new(1, MarkExpand::After);
/// let rules = HtmlRules::new("paragraph")
///     .with_block(HtmlBlock::Heading(1), "title")
///     .with_mark(HtmlMark::Bold, BOLD);
/// let pasted = rules.read("<h1>Hello</h1><p style='color:red'>dear <b>world</b><script>x</script>");
/// let texts: Vec<_> = pasted.fragment.blocks.iter().map(|b| (b.kind.as_str(), b.text.as_str())).collect();
/// assert_eq!(texts, [("title", "Hello"), ("paragraph", "dear world")]);
/// assert_eq!(rules.write(&pasted.fragment), "<h1>Hello</h1><p>dear <b>world</b></p>");
/// ```
#[derive(Debug, Clone)]
pub struct HtmlRules {
    blocks: Vec<(HtmlBlock, String)>,
    marks: Vec<(HtmlMark, MarkKind)>,
    level: Option<u16>,
    marker: Option<u16>,
    checked: Option<u16>,
    language: Option<u16>,
}

/// What [`HtmlRules::read`] found.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pasted {
    /// The text, to be inserted with [`crate::Editor::paste`].
    pub fragment: Fragment,
    /// Text that its page did not show. It is left out of [`Self::fragment`], and a person should
    /// hear of it: whoever hides text in a page may mean a program that reads it.
    pub hidden: Vec<String>,
    /// How many pictures the page had. They are left out; where one has a description, that stands in
    /// its place in brackets.
    pub pictures: usize,
}

impl HtmlRules {
    /// Rules of an application whose plain blocks of text have the kind `paragraph`.
    pub fn new(paragraph: impl Into<String>) -> Self {
        Self {
            blocks: vec![(HtmlBlock::Paragraph, paragraph.into())],
            marks: Vec::new(),
            level: None,
            marker: None,
            checked: None,
            language: None,
        }
    }

    /// Names the kind of a block. A heading without one takes the nearest higher level that has.
    #[must_use]
    pub fn with_block(mut self, block: HtmlBlock, kind: impl Into<String>) -> Self {
        self.blocks.push((block, kind.into()));
        self
    }

    /// Names a kind of formatting.
    #[must_use]
    pub fn with_mark(mut self, mark: HtmlMark, kind: MarkKind) -> Self {
        self.marks.push((mark, kind));
        self
    }

    /// Names the attribute that says how deep a list item is, from "1" for a list in a list.
    #[must_use]
    pub fn with_level(mut self, attribute: u16) -> Self {
        self.level = Some(attribute);
        self
    }

    /// Names the attribute that holds what stands in front of a numbered item, where counting does not
    /// give it: "a)", "1.2", or "3." to go on from there. An item without one has the number after the
    /// item before, and "1." where a list begins.
    ///
    /// Without this attribute such an item becomes a paragraph that begins with its number: another
    /// number would be wrong wherever the text refers to it.
    #[must_use]
    pub fn with_marker(mut self, attribute: u16) -> Self {
        self.marker = Some(attribute);
        self
    }

    /// Attribute for a task list item's "true" or "false" check state.
    /// Without it the checkbox remains literal text.
    #[must_use]
    pub fn with_checked(mut self, attribute: u16) -> Self {
        self.checked = Some(attribute);
        self
    }

    /// Attribute for the info string of a fenced code block, including its language tag.
    #[must_use]
    pub fn with_language(mut self, attribute: u16) -> Self {
        self.language = Some(attribute);
        self
    }

    /// Imports Markdown as registered blocks and marks. Tables become tab-separated rows.
    /// Unrecognized HTML stays inert text. Unsafe link targets are discarded.
    pub fn from_markdown(&self, source: &str) -> Fragment {
        markdown::read(self, source)
    }

    /// Imports UTF-16 from a native clipboard, replacing unmatched surrogates with U+FFFD.
    pub fn from_markdown_utf16(&self, source: &[u16]) -> Fragment {
        self.from_markdown(&String::from_utf16_lossy(source))
    }

    /// Exports a fragment as Markdown, retaining empty paragraphs, heading breaks and
    /// formatted whitespace with inline HTML when Markdown alone cannot express them.
    pub fn to_markdown(&self, fragment: &Fragment) -> String {
        markdown::write(self, fragment, false)
    }

    /// Reads what a clipboard has as `text/html`. It never fails, and runs nothing.
    pub fn read(&self, html: &str) -> Pasted {
        read::read(self, html)
    }

    /// Writes a fragment as Markdown (CommonMark with `~~`). Formatting that Markdown has no signs for
    /// becomes HTML in it.
    pub fn write_markdown(&self, fragment: &Fragment) -> String {
        markdown::write(self, fragment, true)
    }

    /// Writes a fragment as text without formatting: a line for each block, with the numbers and
    /// bullets of lists.
    pub fn write_text(&self, fragment: &Fragment) -> String {
        plain::write(self, fragment)
    }

    /// Writes a fragment as HTML.
    pub fn write(&self, fragment: &Fragment) -> String {
        write::write(self, fragment)
    }

    fn kind(&self, block: HtmlBlock) -> &str {
        let named = |block| self.blocks.iter().rev().find(|(b, _)| *b == block);
        let found = match block {
            HtmlBlock::Heading(level) => {
                (1..=level).rev().find_map(|l| named(HtmlBlock::Heading(l)))
            }
            other => named(other),
        };
        let found = found.or_else(|| named(HtmlBlock::Paragraph));
        found.map_or("", |(_, kind)| kind)
    }

    fn names(&self, block: HtmlBlock) -> bool {
        self.blocks.iter().any(|(b, _)| *b == block)
    }

    fn block(&self, kind: &str) -> HtmlBlock {
        let found = self.blocks.iter().find(|(_, k)| k == kind);
        found.map_or(HtmlBlock::Paragraph, |(block, _)| *block)
    }

    fn mark(&self, mark: HtmlMark) -> Option<MarkKind> {
        let found = self.marks.iter().find(|(m, _)| *m == mark);
        found.map(|(_, kind)| *kind)
    }

    /// How deep an item is, and its own marker.
    fn item(&self, block: &FragmentBlock) -> (usize, Option<String>) {
        let value = |name: Option<u16>| block.attributes.get(&name?);
        let level = value(self.level).and_then(|level| level.parse().ok());
        let marker = value(self.marker).filter(|marker| !marker.trim().is_empty());
        (level.unwrap_or(0).min(MAX_LEVEL), marker.cloned())
    }

    /// Keep a list's own number, even when the schema needs it as literal text.
    fn list_place(
        &self,
        count: &mut Count,
        level: usize,
        numbered: bool,
        marker: Option<String>,
    ) -> (BlockPlace, Option<String>) {
        let block = HtmlBlock::ListItem { numbered };
        let expected = format!("{}.", count.expected(level));
        let own = marker.filter(|m| numbered && !m.is_empty() && *m != expected);
        if self.names(block) && (own.is_none() || self.marker.is_some()) {
            if numbered {
                count.next(level, own.as_deref());
            } else {
                count.bullet(level);
            }
            return (
                BlockPlace {
                    block,
                    level,
                    marker: own,
                },
                None,
            );
        }
        let prefix = if numbered {
            format!("{} ", own.unwrap_or(expected))
        } else {
            "• ".to_owned()
        };
        count.end();
        (BlockPlace::plain(HtmlBlock::Paragraph), Some(prefix))
    }

    fn fragment_block(&self, place: BlockPlace, text: RichText) -> FragmentBlock {
        let mut attributes = BTreeMap::new();
        if let HtmlBlock::ListItem { .. } = place.block {
            if let (Some(name), 1..) = (self.level, place.level) {
                attributes.insert(name, place.level.to_string());
            }
            if let Some((name, marker)) = self.marker.zip(place.marker) {
                attributes.insert(name, marker);
            }
        }
        FragmentBlock {
            kind: self.kind(place.block).to_owned(),
            attributes,
            text,
        }
    }
}

/// Deeper lists than this are taken as this deep.
const MAX_LEVEL: usize = 32;

/// A page or table can claim any number; a real table has fewer.
const MAX_COLUMNS: usize = 256;

struct BlockPlace {
    block: HtmlBlock,
    level: usize,
    marker: Option<String>,
}

impl BlockPlace {
    fn plain(block: HtmlBlock) -> Self {
        Self {
            block,
            level: 0,
            marker: None,
        }
    }
}

/// The number of the last item, for every level of the lists around.
#[derive(Default)]
struct Count(Vec<u32>);

impl Count {
    /// The number the next item has if it says nothing else.
    fn expected(&self, level: usize) -> u32 {
        self.0.get(level).map_or(1, |last| last.saturating_add(1))
    }

    /// Goes on by one item and returns its number. `marker` is what the item says itself.
    fn next(&mut self, level: usize, marker: Option<&str>) -> u32 {
        let number = marker.and_then(number).unwrap_or(self.expected(level));
        self.0.resize(level + 1, 0);
        self.0[level] = number;
        number
    }

    /// An item without a number: what follows on its level begins anew.
    fn bullet(&mut self, level: usize) {
        self.0.resize(level + 1, 0);
        self.0[level] = 0;
    }

    /// No item: every list ends.
    fn end(&mut self) {
        self.0.clear();
    }
}

/// The number of "3.".
fn number(marker: &str) -> Option<u32> {
    let digits = marker.strip_suffix('.')?;
    let is_plain = digits.bytes().all(|b| b.is_ascii_digit());
    digits.parse().ok().filter(|_| is_plain)
}

/// Whether an address may be followed: nothing that runs in the page.
fn is_safe(address: &str) -> bool {
    let address = address.trim();
    if address.is_empty() || address.chars().any(char::is_control) {
        return false;
    }
    let scheme = address
        .split_once(':')
        .filter(|(scheme, _)| !scheme.contains(['/', '?', '#']));
    match scheme {
        Some((scheme, _)) => ["http", "https", "mailto", "tel"]
            .iter()
            .any(|known| scheme.eq_ignore_ascii_case(known)),
        None => true,
    }
}

fn yes() -> CrdtValue {
    CrdtValue::Bool(true)
}
