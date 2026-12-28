//! Unified strict borrowed nested path parser (`address.city`, `items[0].sku`,
//! `orders.items[0].sku`) and structured [`NestedValue`] tree projection.

use std::collections::BTreeMap;

use super::DraftValue;

/// Maximum nesting depth permitted when parsing or materializing a form field path.
pub const MAX_FORM_PATH_DEPTH: usize = 32;

/// Maximum array index materialized when building a [`NestedValue::Array`] projection or
/// restoring a draft.
pub const MAX_FORM_ARRAY_PROJECTION_INDEX: usize = 4096;

/// Maximum total nodes (objects, arrays, padding and leaves) materialized by one
/// [`build_nested_values`] projection, bounding chained `[i][j]` expansion across all entries.
pub const MAX_FORM_NESTED_PROJECTION_NODES: usize = 65_536;

/// Object keys rejected in form paths because they alias JavaScript prototype machinery when
/// drafts or nested projections cross into Web hosts.
const RESERVED_PATH_KEYS: [&str; 3] = ["__proto__", "constructor", "prototype"];

#[inline]
fn is_valid_key_segment(key: &str) -> bool {
    !RESERVED_PATH_KEYS.contains(&key)
        && !key
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '/' || c == '\\')
}

/// One parsed step in a nested form field path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormPathSegment<'a> {
    /// Object property segment (e.g. `"address"`, `"city"`, `"items"`).
    Key(&'a str),
    /// Zero-based array index segment (e.g. `0` in `"items[0].sku"`).
    Index(usize),
}

/// Strict zero-allocation iterator parsing dot and bracket notation (`address.city`,
/// `items[0].sku`, `orders.items[0].sku`).
///
/// Rejects malformed paths such as `.name`, `name.`, `a..b`, `items[0]sku`, `items]`, `items[]`,
/// `items[-1]`, leading-zero indices (`items[00]`), keys containing control characters,
/// whitespace, `/` or `\`, and prototype-aliasing keys (`__proto__`, `constructor`, `prototype`).
pub struct FieldPathIter<'a> {
    rest: &'a str,
    expect_first: bool,
    after_index: bool,
    failed: bool,
}

impl<'a> FieldPathIter<'a> {
    /// Starts a strict borrowed path iterator over `path`.
    #[inline]
    pub const fn new(path: &'a str) -> Self {
        Self {
            rest: path,
            expect_first: true,
            after_index: false,
            failed: path.is_empty(),
        }
    }

    /// Returns `true` if a syntax error was encountered while iterating.
    #[inline]
    pub const fn has_error(&self) -> bool {
        self.failed
    }
}

impl<'a> Iterator for FieldPathIter<'a> {
    type Item = FormPathSegment<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.rest.is_empty() {
            return None;
        }
        if self.expect_first {
            self.expect_first = false;
            if self.rest.starts_with(['.', '[', ']']) {
                self.failed = true;
                return None;
            }
        } else if let Some(after_dot) = self.rest.strip_prefix('.') {
            if after_dot.is_empty() || after_dot.starts_with(['.', '[', ']']) {
                self.failed = true;
                return None;
            }
            self.rest = after_dot;
            self.after_index = false;
        } else if self.rest.starts_with('[') {
            // Chained `[i][j]` or `key[i]` is allowed.
        } else {
            // After `]` any key segment MUST be separated by `.`.
            self.failed = true;
            return None;
        }

        if let Some(after_open) = self.rest.strip_prefix('[') {
            let Some(close) = after_open.find(']') else {
                self.failed = true;
                return None;
            };
            let idx_str = &after_open[..close];
            if idx_str.is_empty()
                || !idx_str.bytes().all(|b| b.is_ascii_digit())
                || (idx_str.len() > 1 && idx_str.starts_with('0'))
            {
                self.failed = true;
                return None;
            }
            let Ok(idx) = idx_str.parse::<usize>() else {
                self.failed = true;
                return None;
            };
            self.rest = &after_open[close + 1..];
            self.after_index = true;
            return Some(FormPathSegment::Index(idx));
        }

        if self.after_index {
            self.failed = true;
            return None;
        }
        let end = self.rest.find(['.', '[', ']']).unwrap_or(self.rest.len());
        if end == 0 || self.rest.as_bytes().get(end) == Some(&b']') {
            self.failed = true;
            return None;
        }
        let key = &self.rest[..end];
        if !is_valid_key_segment(key) {
            self.failed = true;
            return None;
        }
        self.rest = &self.rest[end..];
        Some(FormPathSegment::Key(key))
    }
}

/// Parses a field path into strict [`FormPathSegment`]s, rejecting malformed syntax or paths
/// deeper than [`MAX_FORM_PATH_DEPTH`].
pub fn parse_field_path(path: &str) -> Option<Vec<FormPathSegment<'_>>> {
    let mut iter = FieldPathIter::new(path);
    let mut out = Vec::new();
    for seg in &mut iter {
        if out.len() >= MAX_FORM_PATH_DEPTH {
            return None;
        }
        out.push(seg);
    }
    (!iter.has_error() && !out.is_empty()).then_some(out)
}

/// Zero-allocation check returning `true` when `path` is syntactically valid and within
/// [`MAX_FORM_PATH_DEPTH`].
pub fn is_valid_field_path(path: &str) -> bool {
    let mut iter = FieldPathIter::new(path);
    let mut depth = 0usize;
    for _ in &mut iter {
        depth += 1;
        if depth > MAX_FORM_PATH_DEPTH {
            return false;
        }
    }
    !iter.has_error() && depth > 0
}

/// Strictly parses an array path (supporting both top-level `"items[2].sku"` and nested prefixes
/// like `"orders.items[2].address.city"`) into `(array_prefix, index, subfield)`.
///
/// Rejects malformed paths such as `.items[0].sku`, `items[0]sku`, or `items[0].`.
pub fn parse_array_path(path: &str) -> Option<(&str, usize, &str)> {
    if !is_valid_field_path(path) {
        return None;
    }
    let open = path.find('[')?;
    let array = &path[..open];
    if array.is_empty() {
        return None;
    }
    let after_open = &path[open + 1..];
    let close = after_open.find(']')?;
    let idx: usize = after_open[..close].parse().ok()?;
    let rest = &after_open[close + 1..];
    let subfield = match rest {
        "" => "",
        s => s.strip_prefix('.')?,
    };
    Some((array, idx, subfield))
}

/// Formats a canonical array subfield path (`"{array}[{index}].{subfield}"`, or
/// `"{array}[{index}]"` when `subfield` is empty).
#[must_use]
pub fn format_array_field_path(array: &str, index: usize, subfield: &str) -> String {
    if subfield.is_empty() {
        format!("{array}[{index}]")
    } else {
        format!("{array}[{index}].{subfield}")
    }
}

/// Structured tree representation built from flat dot/bracket form paths (`address.city`,
/// `items[0].sku`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NestedValue {
    /// Leaf scalar value.
    Leaf(DraftValue),
    /// Ordered map of nested object properties.
    Object(BTreeMap<String, NestedValue>),
    /// Ordered array of nested elements.
    Array(Vec<NestedValue>),
}

impl NestedValue {
    /// Looks up a child by property key if this node is an [`Self::Object`].
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(map) => map.get(key),
            _ => None,
        }
    }

    /// Looks up a child by array index if this node is an [`Self::Array`].
    pub fn get_index(&self, index: usize) -> Option<&Self> {
        match self {
            Self::Array(items) => items.get(index),
            _ => None,
        }
    }

    /// Borrows the leaf [`DraftValue`] if this node is a [`Self::Leaf`].
    pub fn as_leaf(&self) -> Option<&DraftValue> {
        match self {
            Self::Leaf(v) => Some(v),
            _ => None,
        }
    }

    /// Traverses a dot/bracket path (e.g. `"address.city"` or `"items[1].sku"`).
    pub fn resolve_path(&self, path: &str) -> Option<&Self> {
        let segments = parse_field_path(path)?;
        let mut cur = self;
        for seg in segments {
            cur = match seg {
                FormPathSegment::Key(k) => cur.get(k)?,
                FormPathSegment::Index(i) => cur.get_index(i)?,
            };
        }
        Some(cur)
    }
}

/// Charges `cost` nodes against the remaining projection `budget`, returning `false` (and
/// charging nothing) when the cumulative [`MAX_FORM_NESTED_PROJECTION_NODES`] cap would be exceeded.
#[inline]
fn charge_nodes(budget: &mut usize, cost: usize) -> bool {
    if cost > *budget {
        return false;
    }
    *budget -= cost;
    true
}

/// Pre-checks the worst-case node cost of inserting `segments` so a rejected entry never leaves
/// a partially materialized branch behind.
fn insert_cost(segments: &[FormPathSegment<'_>]) -> usize {
    segments.iter().fold(1usize, |acc, seg| match *seg {
        FormPathSegment::Key(_) => acc.saturating_add(1),
        FormPathSegment::Index(idx) => acc.saturating_add(idx.saturating_add(1)),
    })
}

fn insert_nested(
    target: &mut NestedValue,
    segments: &[FormPathSegment<'_>],
    value: DraftValue,
    budget: &mut usize,
) {
    let Some((first, rest)) = segments.split_first() else {
        *target = NestedValue::Leaf(value);
        return;
    };
    match *first {
        FormPathSegment::Key(key) => {
            if !matches!(target, NestedValue::Object(_)) {
                *target = NestedValue::Object(BTreeMap::new());
            }
            if let NestedValue::Object(map) = target {
                if !map.contains_key(key) && !charge_nodes(budget, 1) {
                    return;
                }
                let entry = map
                    .entry(key.to_owned())
                    .or_insert_with(|| NestedValue::Leaf(DraftValue::Null));
                insert_nested(entry, rest, value, budget);
            }
        }
        FormPathSegment::Index(idx) => {
            if idx > MAX_FORM_ARRAY_PROJECTION_INDEX {
                return;
            }
            if !matches!(target, NestedValue::Array(_)) {
                *target = NestedValue::Array(Vec::new());
            }
            if let NestedValue::Array(items) = target {
                if items.len() <= idx {
                    if !charge_nodes(budget, idx + 1 - items.len()) {
                        return;
                    }
                    items.resize_with(idx + 1, || NestedValue::Leaf(DraftValue::Null));
                }
                if let Some(slot) = items.get_mut(idx) {
                    insert_nested(slot, rest, value, budget);
                }
            }
        }
    }
}

/// Projects a flat map of dot/bracket paths (`"address.city"`, `"items[0].sku"`) into a
/// structured [`NestedValue::Object`] tree. Invalid paths stay at top-level verbatim keys.
/// Entries whose expansion would push the projection past [`MAX_FORM_NESTED_PROJECTION_NODES`]
/// cumulative nodes are dropped, bounding memory for adversarial chained `[i][j]` paths.
#[must_use]
pub fn build_nested_values<'a>(
    entries: impl IntoIterator<Item = (&'a str, DraftValue)>,
) -> NestedValue {
    let mut root = NestedValue::Object(BTreeMap::new());
    let mut budget = MAX_FORM_NESTED_PROJECTION_NODES;
    for (path, val) in entries {
        if let Some(segments) = parse_field_path(path) {
            if insert_cost(&segments) <= budget {
                insert_nested(&mut root, &segments, val, &mut budget);
            }
        } else if let NestedValue::Object(ref mut map) = root
            && (map.contains_key(path) || charge_nodes(&mut budget, 1))
        {
            map.insert(path.to_owned(), NestedValue::Leaf(val));
        }
    }
    root
}
