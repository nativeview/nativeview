//! From a fragment to text without formatting.

use std::fmt::Write as _;

use super::{Count, HtmlBlock, HtmlRules};
use crate::fragment::Fragment;

pub(super) fn write(rules: &HtmlRules, fragment: &Fragment) -> String {
    let mut out = String::new();
    let mut count = Count::default();
    for (ix, block) in fragment.blocks.iter().enumerate() {
        if ix > 0 {
            out.push('\n');
        }
        let text = block.text.as_str();
        let HtmlBlock::ListItem { numbered } = rules.block(&block.kind) else {
            count.end();
            out.push_str(text);
            continue;
        };
        let (level, marker) = rules.item(block);
        let marker = if numbered {
            let number = count.next(level, marker.as_deref());
            marker.unwrap_or(format!("{number}."))
        } else {
            count.bullet(level);
            "•".to_owned()
        };
        // Whoever copies one line of a list wants its words.
        if fragment.blocks.len() > 1 {
            let _ = write!(out, "{:1$}{marker} ", "", level * 4);
        }
        out.push_str(text);
    }
    out
}
