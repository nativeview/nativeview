//! The formatting of a text as elements inside of each other.

use std::collections::BTreeSet;
use std::ops::Range;

use nativeview_crdt::CrdtValue;

use super::{HtmlMark, HtmlRules, is_safe};
use crate::rich::RichText;

/// The order in which formatting is nested, from the outside.
const ORDER: [HtmlMark; 8] = [
    HtmlMark::Link,
    HtmlMark::Bold,
    HtmlMark::Italic,
    HtmlMark::Underline,
    HtmlMark::Strikethrough,
    HtmlMark::Superscript,
    HtmlMark::Subscript,
    HtmlMark::Code,
];

/// A walk through a text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Step<'t> {
    /// Formatting begins; a link with its address.
    Open(HtmlMark, &'t str),
    Close(HtmlMark),
    Text(&'t str),
}

/// The element of a formatting.
pub(super) fn tag(mark: HtmlMark) -> &'static str {
    match mark {
        HtmlMark::Bold => "b",
        HtmlMark::Italic => "i",
        HtmlMark::Underline => "u",
        HtmlMark::Strikethrough => "s",
        HtmlMark::Code => "code",
        HtmlMark::Link => "a",
        HtmlMark::Superscript => "sup",
        HtmlMark::Subscript => "sub",
    }
}

/// Cuts formatting that crosses, so that everything closes in the order in which it was opened.
pub(super) fn nest<'t>(rules: &HtmlRules, text: &'t RichText) -> Vec<Step<'t>> {
    let all = text.as_str();
    let known: Vec<(usize, &Range<usize>, &str)> = text
        .marks
        .iter()
        .filter_map(|(range, kind, value)| {
            let is_kind = |mark: &HtmlMark| rules.mark(*mark) == Some(*kind);
            let place = ORDER.iter().position(is_kind)?;
            match value {
                CrdtValue::Bool(true) => Some((place, range, "")),
                CrdtValue::Utf8(address) if ORDER[place] == HtmlMark::Link && is_safe(address) => {
                    Some((place, range, address))
                }
                _ => None,
            }
        })
        .collect();
    let mut cuts: BTreeSet<usize> = [0, all.len()].into();
    cuts.extend(
        known
            .iter()
            .flat_map(|(_, range, _)| [range.start, range.end]),
    );
    let cuts: Vec<usize> = cuts.into_iter().collect();
    let mut open: Vec<(usize, &str)> = Vec::new();
    let mut out = Vec::new();
    for pair in cuts.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let covers = known
            .iter()
            .filter(|(_, range, _)| range.start <= start && end <= range.end);
        let mut wanted: Vec<_> = covers.map(|&(place, _, value)| (place, value)).collect();
        wanted.sort_by_key(|(place, _)| *place);
        wanted.dedup_by_key(|(place, _)| *place);
        let same = open.iter().zip(&wanted).take_while(|(a, b)| a == b).count();
        let ended = open.drain(same..).rev();
        out.extend(ended.map(|(place, _)| Step::Close(ORDER[place])));
        let begun = wanted[same..].iter();
        out.extend(begun.map(|&(place, value)| Step::Open(ORDER[place], value)));
        open = wanted;
        out.push(Step::Text(&all[start..end]));
    }
    out.extend(
        open.iter()
            .rev()
            .map(|&(place, _)| Step::Close(ORDER[place])),
    );
    out
}
