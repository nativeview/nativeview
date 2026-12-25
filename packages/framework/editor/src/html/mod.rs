//! Fragments as HTML, for the clipboard.

mod read;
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
}

/// Which HTML an application understands: every kind of block and formatting it names. The rest of a
/// pasted text keeps its words and loses its looks.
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
}

/// What [`HtmlRules::read`] found.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pasted {
    /// The text, to be inserted with [`crate::Editor::paste`].
    pub fragment: Fragment,
    /// Text that its page did not show. It is left out of [`Self::fragment`], and a person should
    /// hear of it: whoever hides text in a page may mean a program that reads it.
    pub hidden: Vec<String>,
}

impl HtmlRules {
    /// Rules of an application whose plain blocks of text have the kind `paragraph`.
    pub fn new(paragraph: impl Into<String>) -> Self {
        Self {
            blocks: vec![(HtmlBlock::Paragraph, paragraph.into())],
            marks: Vec::new(),
            level: None,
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

    /// Reads what a clipboard has as `text/html`. It never fails, and runs nothing.
    pub fn read(&self, html: &str) -> Pasted {
        read::read(self, html)
    }

    /// Writes a fragment for a clipboard.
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

    fn block(&self, kind: &str) -> HtmlBlock {
        let found = self.blocks.iter().find(|(_, k)| k == kind);
        found.map_or(HtmlBlock::Paragraph, |(block, _)| *block)
    }

    fn mark(&self, mark: HtmlMark) -> Option<MarkKind> {
        let found = self.marks.iter().find(|(m, _)| *m == mark);
        found.map(|(_, kind)| *kind)
    }

    fn fragment_block(&self, block: HtmlBlock, level: usize, text: RichText) -> FragmentBlock {
        let mut attributes = BTreeMap::new();
        if let (HtmlBlock::ListItem { .. }, Some(name), 1..) = (block, self.level, level) {
            attributes.insert(name, level.to_string());
        }
        FragmentBlock {
            kind: self.kind(block).to_owned(),
            attributes,
            text,
        }
    }
}

/// Whether an address may be followed: nothing that runs in the page.
fn is_safe(address: &str) -> bool {
    let address: String = address
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .collect();
    let scheme = address
        .split_once(':')
        .filter(|(scheme, _)| !scheme.contains(['/', '?', '#']));
    match scheme {
        Some((scheme, _)) => ["http", "https", "mailto", "tel"]
            .iter()
            .any(|known| scheme.eq_ignore_ascii_case(known)),
        None => !address.is_empty(),
    }
}

fn yes() -> CrdtValue {
    CrdtValue::Bool(true)
}
