//! In-place sidebar filter input (`docs-sidebar-filter`): narrows the tree as you type, Enter opens
//! the first match, Escape or the clear button empties it.

use nativeview_style::TypedStyle;
use nativeview_view::{component, View};

use super::tree::{filter_nodes, first_route};
use crate::primitives::search_field::SearchField;
use crate::state::{navigate_to, use_docs_state, DocsState};

fn open_first_match(state: DocsState, root_slug: Option<&str>) {
    let target = state.with_untracked(|s| {
        let locale_items = crate::locale::filter_nav_for_locale(
            &s.site.nav.items,
            &s.config.locales,
            Some(s.config.default_locale_code()),
            &s.locale,
        );
        let items = s.config.scoped_sidebar_items(&locale_items, root_slug);
        let hits = filter_nodes(&items, s.sidebar.filter());
        first_route(&hits).map(|r| s.localized_route_for_content(r))
    });
    if let Some(route) = target {
        navigate_to(state, route);
    }
}

/// Filter input shown above a section's sidebar tree when the section configures one.
#[component]
pub(crate) fn SidebarFilter(placeholder: String, root_slug: Option<String>, input_id: String) -> impl View {
    let state = use_docs_state();
    SearchField::new(input_id, placeholder, 32.0, move || state.sidebar_filter(), move |v| state.set_sidebar_filter(v))
        .on_submit(move || open_first_match(state, root_slug.as_deref()))
        .clear_button("docs-sidebar-filter-clear")
        .build()
        .style(TypedStyle::new().width_pct(100.0).position_relative().flex_row().margin_bottom(10.0))
}
