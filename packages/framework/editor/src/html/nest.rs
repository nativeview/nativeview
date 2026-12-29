//! The formatting of a text as elements inside of each other.

use std::collections::BTreeMap;
use std::ops::Range;

use nativeview_crdt::CrdtValue;

use super::{HtmlMark, HtmlRules, is_safe};
use crate::rich::RichText;

/// The order in which formatting is nested, from the outside.
pub(super) const ORDER: [HtmlMark; 8] = [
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
    // A clipboard can hold thousands of short runs. At a boundary, update only
    // the runs starting or ending there. The first covering mark of a kind wins.
    let mut cuts = BTreeMap::<usize, Vec<usize>>::new();
    cuts.entry(0).or_default();
    cuts.entry(all.len()).or_default();
    for (i, (_, range, _)) in known.iter().enumerate() {
        cuts.entry(range.start).or_default().push(i);
        cuts.entry(range.end).or_default().push(i);
    }
    let mut active: [BTreeMap<usize, &str>; ORDER.len()] = std::array::from_fn(|_| BTreeMap::new());
    let mut open: Vec<(usize, &str)> = Vec::new();
    let mut out = Vec::new();
    let mut cuts = cuts.into_iter().peekable();
    while let Some((start, events)) = cuts.next() {
        let Some(&(end, _)) = cuts.peek() else {
            break;
        };
        for i in events {
            let (place, range, value) = known[i];
            if start == range.start {
                active[place].insert(i, value);
            } else {
                active[place].remove(&i);
            }
        }
        let wanted: Vec<_> = active
            .iter()
            .enumerate()
            .filter_map(|(place, runs)| runs.first_key_value().map(|(_, value)| (place, *value)))
            .collect();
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
