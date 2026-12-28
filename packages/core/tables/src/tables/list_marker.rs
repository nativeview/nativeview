//! List markers: `list-style-type`, `list-style-position`, marker templates (`::marker {
//! content }`), and the counter value of each list item.
//!
//! Every host renders the same marker text: native hosts lay out the string written by
//! [`ListStyleType::write_marker`], the web emits the equivalent CSS (`counter(nv-li, <style>)`),
//! and both follow the CSS Counter Styles algorithms for the predefined styles (including their
//! out-of-range fallback to `decimal`).

use nativeview_store::{NodeId, NodeStore, ResourceId, Rgba, WordEnum};

use super::{Accessibility, AriaRole, Display, Layout, TextContent, Typography, TypographyRef};

/// Counter style of a list item's marker (CSS `list-style-type`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ListStyleType {
    /// No marker (unless a marker template is set).
    #[default]
    None = 0,
    /// `•`
    Disc = 1,
    /// `◦`
    Circle = 2,
    /// `▪` (text presentation)
    Square = 3,
    /// `1.` `2.` `3.`
    Decimal = 4,
    /// `01.` `02.` … `10.`
    DecimalLeadingZero = 5,
    /// `a.` … `z.` `aa.` (`decimal` for values below 1).
    LowerAlpha = 6,
    /// `A.` … `Z.` `AA.` (`decimal` for values below 1).
    UpperAlpha = 7,
    /// `i.` `ii.` `iii.` (`decimal` outside `1..=3999`).
    LowerRoman = 8,
    /// `I.` `II.` `III.` (`decimal` outside `1..=3999`).
    UpperRoman = 9,
}

/// Where the marker sits relative to the list item (CSS `list-style-position`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ListStylePosition {
    /// In the gutter before the item's inline-start edge; the item's content stays aligned.
    #[default]
    Outside = 0,
    /// As the item's first in-flow box.
    Inside = 1,
}

/// Text a [`super::TextContent`] node generates instead of its own payload.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum GeneratedText {
    /// The node shows its own `text`.
    #[default]
    None = 0,
    /// The marker of the parent list item (`::marker`): its counter value formatted by the
    /// inherited [`ListStyleType`] and marker template.
    ListMarker = 1,
}

/// One piece of a marker template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerPart<'a> {
    /// Literal text.
    Text(&'a str),
    /// The item's counter value (`{n}`).
    Counter,
}

/// Placeholder that a marker template replaces with the item's counter value.
pub const MARKER_COUNTER_PLACEHOLDER: &str = "{n}";

const ROMAN: [(i32, &str, &str); 13] = [
    (1000, "m", "M"),
    (900, "cm", "CM"),
    (500, "d", "D"),
    (400, "cd", "CD"),
    (100, "c", "C"),
    (90, "xc", "XC"),
    (50, "l", "L"),
    (40, "xl", "XL"),
    (10, "x", "X"),
    (9, "ix", "IX"),
    (5, "v", "V"),
    (4, "iv", "IV"),
    (1, "i", "I"),
];

impl ListStyleType {
    /// CSS keyword (`list-style-type` value and `counter()` style name).
    pub const fn css_name(self) -> &'static str {
        const NAMES: [&str; 10] = [
            "none",
            "disc",
            "circle",
            "square",
            "decimal",
            "decimal-leading-zero",
            "lower-alpha",
            "upper-alpha",
            "lower-roman",
            "upper-roman",
        ];
        NAMES[self as usize]
    }

    /// Inverse of [`Self::css_name`] (ASCII case-insensitive; `lower-latin` / `upper-latin`
    /// alias the alpha styles).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("lower-latin") {
            return Some(Self::LowerAlpha);
        }
        if s.eq_ignore_ascii_case("upper-latin") {
            return Some(Self::UpperAlpha);
        }
        Self::ALL.iter().copied().find(|t| s.eq_ignore_ascii_case(t.css_name()))
    }

    /// `true` for styles that show the item's number (digits, letters or roman numerals).
    pub const fn is_counting(self) -> bool {
        !matches!(self, Self::None | Self::Disc | Self::Circle | Self::Square)
    }

    /// Counter style a template's `{n}` uses: `self`, or `decimal` for `none`.
    pub const fn counter_style(self) -> Self {
        match self {
            Self::None => Self::Decimal,
            other => other,
        }
    }

    /// Text after the counter in a marker without a template (`". "` for counting styles, `" "`
    /// for bullets, `""` for `none`), as in the CSS predefined counter styles.
    pub const fn suffix(self) -> &'static str {
        const SUFFIXES: [&str; 10] = ["", " ", " ", " ", ". ", ". ", ". ", ". ", ". ", ". "];
        SUFFIXES[self as usize]
    }

    /// Appends the CSS `counter(<value>, <style>)` representation of `value` (no suffix) using
    /// [`Self::counter_style`]. Never allocates beyond growing `out`.
    pub fn write_counter(self, value: i32, out: &mut Vec<u8>) {
        match self.counter_style() {
            Self::Disc => out.extend_from_slice("•".as_bytes()),
            Self::Circle => out.extend_from_slice("◦".as_bytes()),
            // U+FE0E keeps the text presentation: U+25AA alone renders as a color emoji on Apple
            // platforms, which ignores the marker color.
            Self::Square => out.extend_from_slice("▪\u{FE0E}".as_bytes()),
            Self::DecimalLeadingZero => {
                // `pad: 2 "0"`; a negative sign counts towards the padded width.
                if (0..10).contains(&value) {
                    out.push(b'0');
                }
                write_decimal(value, out);
            }
            Self::LowerAlpha if value >= 1 => write_alpha(value, b'a', out),
            Self::UpperAlpha if value >= 1 => write_alpha(value, b'A', out),
            Self::LowerRoman if (1..=3999).contains(&value) => write_roman(value, false, out),
            Self::UpperRoman if (1..=3999).contains(&value) => write_roman(value, true, out),
            _ => write_decimal(value, out),
        }
    }

    /// Appends the full marker text of the item whose counter is `value`.
    ///
    /// A non-empty `template` replaces the default marker: its `{n}` placeholders become the
    /// counter (see [`Self::write_counter`]) and the rest is literal. Without a template the
    /// marker is the counter plus [`Self::suffix`], and `none` writes nothing.
    pub fn write_marker(self, template: &str, value: i32, out: &mut Vec<u8>) {
        if template.is_empty() {
            if self != Self::None {
                self.write_counter(value, out);
                out.extend_from_slice(self.suffix().as_bytes());
            }
            return;
        }
        for part in marker_parts(template) {
            match part {
                MarkerPart::Text(text) => out.extend_from_slice(text.as_bytes()),
                MarkerPart::Counter => self.write_counter(value, out),
            }
        }
    }

    /// `true` when an item with this style and `template` shows a marker.
    pub fn has_marker(self, template: &str) -> bool {
        self != Self::None || !template.is_empty()
    }
}

/// Splits a marker template into literal text and `{n}` counter placeholders (zero allocations).
pub fn marker_parts(template: &str) -> impl Iterator<Item = MarkerPart<'_>> {
    let mut rest = template;
    let mut pending_counter = false;
    core::iter::from_fn(move || {
        if pending_counter {
            pending_counter = false;
            return Some(MarkerPart::Counter);
        }
        if rest.is_empty() {
            return None;
        }
        match rest.find(MARKER_COUNTER_PLACEHOLDER) {
            Some(0) => {
                rest = &rest[MARKER_COUNTER_PLACEHOLDER.len()..];
                Some(MarkerPart::Counter)
            }
            Some(at) => {
                let text = &rest[..at];
                rest = &rest[at + MARKER_COUNTER_PLACEHOLDER.len()..];
                pending_counter = true;
                Some(MarkerPart::Text(text))
            }
            None => {
                let text = rest;
                rest = "";
                Some(MarkerPart::Text(text))
            }
        }
    })
}

/// Counter value of the item at 0-based `ordinal` among `count` counted items of a list (HTML
/// `<ol start reversed>`): `start` defaults to `1`, or to `count` when `reversed`; reversed lists
/// count down. Saturates at the `i32` range like browser counters.
pub const fn list_item_value(start: Option<i32>, reversed: bool, ordinal: u32, count: u32) -> i32 {
    let step = if ordinal > i32::MAX as u32 { i32::MAX } else { ordinal as i32 };
    if reversed {
        let first = match start {
            Some(s) => s,
            None if count > i32::MAX as u32 => i32::MAX,
            None => count as i32,
        };
        first.saturating_sub(step)
    } else {
        let first = match start {
            Some(s) => s,
            None => 1,
        };
        first.saturating_add(step)
    }
}

fn write_decimal(value: i32, out: &mut Vec<u8>) {
    let mut buf = [0u8; 11];
    let mut at = buf.len();
    let mut v = i64::from(value).unsigned_abs();
    loop {
        at -= 1;
        buf[at] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    if value < 0 {
        out.push(b'-');
    }
    out.extend_from_slice(&buf[at..]);
}

/// Bijective base-26 (`a` … `z`, `aa` …), `value >= 1`.
fn write_alpha(value: i32, first: u8, out: &mut Vec<u8>) {
    let mut buf = [0u8; 8];
    let mut at = buf.len();
    let mut v = value as u32;
    while v > 0 {
        v -= 1;
        at -= 1;
        buf[at] = first + (v % 26) as u8;
        v /= 26;
    }
    out.extend_from_slice(&buf[at..]);
}

/// Additive roman numerals, `1..=3999`.
fn write_roman(mut value: i32, upper: bool, out: &mut Vec<u8>) {
    for (weight, lower, upper_sym) in ROMAN {
        while value >= weight {
            out.extend_from_slice(if upper { upper_sym } else { lower }.as_bytes());
            value -= weight;
        }
    }
}

/// A node's inherited list marker style (the `Typography` list fields resolved up its ancestors).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct InheritedListStyle {
    /// Counter style.
    pub kind: ListStyleType,
    /// Marker placement.
    pub position: ListStylePosition,
    /// Marker template [`nativeview_store::TextRes`] resource id (`ResourceId::NONE` = default marker).
    pub template: ResourceId,
    /// Marker color (`None` = the text color).
    pub color: Option<Rgba>,
}

impl InheritedListStyle {
    /// Overrides every field `row` sets explicitly.
    #[inline]
    pub fn inherit(&mut self, store: &NodeStore, row: &TypographyRef<'_>) {
        if row.is_list_style_type_explicit() {
            self.kind = row.list_style_type();
        }
        if row.is_list_style_position_explicit() {
            self.position = row.list_style_position();
        }
        if row.is_list_marker_explicit() {
            let id = row.list_marker();
            self.template = if store.text_res(id).is_empty() {
                ResourceId::NONE
            } else {
                id
            };
        }
        if row.is_marker_color_explicit() {
            self.color = row.marker_color();
        }
    }

    /// `true` when items with this style show a marker.
    #[inline]
    pub fn has_marker(&self) -> bool {
        self.kind != ListStyleType::None || !self.template.is_none()
    }
}

/// Resolves `id`'s [`InheritedListStyle`]: each field from the nearest node (itself or an
/// ancestor) whose `Typography` row sets it explicitly (0 allocs).
pub fn resolve_inherited_list_style(store: &NodeStore, id: NodeId) -> InheritedListStyle {
    let mut style = InheritedListStyle::default();
    let (mut kind, mut position, mut template, mut color) = (false, false, false, false);
    let mut cur = Some(id);
    for _ in 0..nativeview_store::MAX_TREE_DEPTH {
        let Some(n) = cur else { break };
        if let Some(row) = store.try_row::<Typography>(n) {
            if !kind && row.is_list_style_type_explicit() {
                style.kind = row.list_style_type();
                kind = true;
            }
            if !position && row.is_list_style_position_explicit() {
                style.position = row.list_style_position();
                position = true;
            }
            if !template && row.is_list_marker_explicit() {
                let rid = row.list_marker();
                style.template = if store.text_res(rid).is_empty() {
                    ResourceId::NONE
                } else {
                    rid
                };
                template = true;
            }
            if !color && row.is_marker_color_explicit() {
                style.color = row.marker_color();
                color = true;
            }
            if kind && position && template && color {
                break;
            }
        }
        cur = store.parent(n).filter(|&p| p != n);
    }
    style
}

/// `true` when `id` is the generated marker of its parent list item.
#[inline]
pub fn is_list_marker(store: &NodeStore, id: NodeId) -> bool {
    store.is_inline_context_root(id)
        && store
            .try_row::<TextContent>(id)
            .is_some_and(|t| t.generated() == GeneratedText::ListMarker)
}

/// `true` when `id` is a live list item (`AriaRole::ListItem`) not hidden according to `is_hidden`.
#[inline]
pub fn is_counted_list_item_with(
    store: &NodeStore,
    id: NodeId,
    is_hidden: impl FnOnce(NodeId) -> bool,
) -> bool {
    store.is_live(id)
        && store.try_row::<Accessibility>(id).is_some_and(|a| a.role() == Some(AriaRole::ListItem))
        && !is_hidden(id)
}

/// `true` when `id` is a list item that takes part in its list's numbering: role
/// [`AriaRole::ListItem`] and not `display: none` in its base style.
#[inline]
pub fn is_counted_list_item(store: &NodeStore, id: NodeId) -> bool {
    is_counted_list_item_with(store, id, |n| {
        store.try_row::<Layout>(n).is_some_and(|l| l.display() == Display::None)
    })
}

/// 0-based position of list item `item` among its list's counted items (per `is_hidden`), and
/// their count (`aria-posinset - 1`, `aria-setsize`); `None` when `item` is not counted.
pub fn list_item_position_with(
    store: &NodeStore,
    item: NodeId,
    mut is_hidden: impl FnMut(NodeId) -> bool,
) -> Option<(u32, u32)> {
    if !is_counted_list_item_with(store, item, &mut is_hidden) {
        return None;
    }
    let list = store.parent(item).filter(|&p| p != item)?;
    let (mut ordinal, mut count, mut found) = (0u32, 0u32, false);
    for &child in store.children(list) {
        if child == item {
            ordinal = count;
            count = count.saturating_add(1);
            found = true;
        } else if is_counted_list_item_with(store, child, &mut is_hidden) {
            count = count.saturating_add(1);
        }
    }
    found.then_some((ordinal, count))
}

/// 0-based position of list item `item` among its list's counted items, and their count
/// (`aria-posinset` - 1 / `aria-setsize`); `None` when `item` is not a counted list item.
pub fn list_item_position(store: &NodeStore, item: NodeId) -> Option<(u32, u32)> {
    list_item_position_with(store, item, |n| {
        store.try_row::<Layout>(n).is_some_and(|l| l.display() == Display::None)
    })
}

/// Counter value of list item `item` within its parent list (`<ol start reversed>` on the
/// parent's `Accessibility` row) using `is_hidden`, or `None` when `item` is not counted.
pub fn list_item_counter_with(
    store: &NodeStore,
    item: NodeId,
    is_hidden: impl FnMut(NodeId) -> bool,
) -> Option<i32> {
    let (ordinal, count) = list_item_position_with(store, item, is_hidden)?;
    let (start, reversed) = store
        .parent(item)
        .and_then(|list| store.try_row::<Accessibility>(list))
        .map_or((None, false), |a| (a.list_start(), a.reversed()));
    Some(list_item_value(start, reversed, ordinal, count))
}

/// The counter value of list item `item` within its parent list (`<ol start reversed>` on the
/// parent's `Accessibility` row), or `None` when `item` is not a counted list item.
pub fn list_item_counter(store: &NodeStore, item: NodeId) -> Option<i32> {
    list_item_counter_with(store, item, |n| {
        store.try_row::<Layout>(n).is_some_and(|l| l.display() == Display::None)
    })
}

/// Appends the marker text of marker node `marker` (child of a list item) styled by `style`;
/// writes nothing when the parent is not a counted list item or the style shows no marker.
pub fn write_list_marker(store: &NodeStore, marker: NodeId, style: &InheritedListStyle, out: &mut Vec<u8>) {
    if !style.has_marker() {
        return;
    }
    let Some(value) = store.parent(marker).and_then(|item| list_item_counter(store, item)) else {
        return;
    };
    style.kind.write_marker(store.text_res(style.template), value, out);
}
