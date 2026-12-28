//! Persistent layout region and hard-navigation modifiers (`data-nv-persist`,
//! `data-nv-active-class`, `data-nv-hard-nav`) for progressive soft navigation.

use nativeview_view::ModifierList;

use super::static_data_attrs_mod;

/// Marks a node as a persistent layout region (`data-nv-persist="<key>"`) whose live DOM subtree,
/// scroll position, input values, and disclosure state are transplanted intact across progressive
/// soft navigations.
///
/// Blank keys return an empty [`ModifierList`]. On non-`web-html` builds this is a clean no-op.
#[must_use]
pub fn persist_region(key: impl Into<String>) -> ModifierList {
    let raw = key.into();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ModifierList::new();
    }
    static_data_attrs_mod(vec![("nv-persist".to_owned(), trimmed.to_owned())])
}

/// Marks a node as a persistent layout region (`data-nv-persist="<key>"`) and declares one or more
/// space-separated CSS classes (`data-nv-active-class="<classes>"`) toggled alongside
/// `aria-current="page"` on active navigation links inside the region during soft navigation.
///
/// Blank keys return an empty [`ModifierList`]. Blank `active_class` omits `data-nv-active-class`.
#[must_use]
pub fn persist_region_with_active_class(
    key: impl Into<String>,
    active_class: impl Into<String>,
) -> ModifierList {
    let raw_key = key.into();
    let trimmed_key = raw_key.trim();
    if trimmed_key.is_empty() {
        return ModifierList::new();
    }
    let raw_class = active_class.into();
    let trimmed_class = raw_class.trim();
    let mut pairs = Vec::with_capacity(2);
    pairs.push(("nv-persist".to_owned(), trimmed_key.to_owned()));
    if !trimmed_class.is_empty() {
        pairs.push(("nv-active-class".to_owned(), trimmed_class.to_owned()));
    }
    static_data_attrs_mod(pairs)
}

/// Marks a link (`<a>`) as requiring a full browser navigation (`data-nv-hard-nav="true"`),
/// opting it out of Speculation Rules prefetching and progressive soft navigation interception.
#[must_use]
pub fn hard_nav() -> ModifierList {
    static_data_attrs_mod(vec![("nv-hard-nav".to_owned(), "true".to_owned())])
}
