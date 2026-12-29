//! Signal synchronization from [`crate::DocsAppState`] into [`crate::DocsUiSignalsStore`],
//! safely handling disposed scopes and avoiding host `ReactiveTraitStore` mutations in embedded
//! mode.

use nativeview_interop::traits::reactive::use_trait_store;
use nativeview_interop::traits::{ReducedMotion, TextScale};
use nativeview_reactive::{batch, untrack};

use crate::hooks::DocsState;
use crate::route::DocsRoute;

impl DocsState {
    /// Synchronizes all fine-grained [`crate::DocsUiSignalsStore`] fields (and, in standalone mode,
    /// the root `TextScale` / `ReducedMotion` traits) from the backing `SharedSignal<DocsAppState>`
    /// inside a single [`batch`].
    pub fn sync_signals_from_shared(&self) {
        let _ = self.try_sync_signals_from_shared();
    }

    /// Fallible variant of [`Self::sync_signals_from_shared`]: returns `false` without panicking
    /// when this [`DocsState`]'s reactive scope has already been disposed.
    pub fn try_sync_signals_from_shared(&self) -> bool {
        let Some((
            route, locale, search_open, search_query, search_selected, mobile_drawer_open,
            copied_code_seq, anchor_nav_seq, requested_scroll_seq, theme_mode_u8,
            text_scale, appearance, active_anchor, copied_code_key, requested_scroll_y,
            sidebar_rev,
            (platform_look_u8, reduced_motion, inspector_open, language_u8, sidebar_collapsed),
            (entity_search_rev, entity_search_loading, entity_search_error),
            (viewport_rev, page_rev, history_entry_id),
        )) = self.try_with_untracked(|s| {
            let (req_y, req_seq) = s.scroll_spy.requested_scroll();
            (
                s.active_route.as_str().to_owned(), s.locale.clone(), s.search_open,
                s.search_query.clone(), s.search_selected as u32, s.mobile_drawer_open,
                s.copied_code_seq, s.anchor_nav_seq, req_seq, s.theme_mode().as_u8(),
                s.text_scale, s.appearance, s.active_anchor.clone(), s.copied_code_key.clone(),
                req_y, s.sidebar.rev(),
                (
                    s.platform_look as u8, s.reduced_motion, s.inspector_open,
                    s.language().as_u8(), s.sidebar_collapsed,
                ),
                (s.entity_search_rev, s.entity_search_loading, s.entity_search_error.clone()),
                (s.viewport_rev, s.page_rev, s.history_entry()),
            )
        }) else {
            return false;
        };

        let sigs = self.signals;
        let sync_host_traits = self.sync_host_traits;
        batch(|| {
            if untrack(|| sigs.route_signal().with_view(|cur| cur != route.as_str())) {
                let _ = sigs.route_signal().set_str(&route);
                let next_route = DocsRoute::new(&route);
                if self.route_selector.set(next_route.clone()) {
                    let next_section = self.try_with_untracked(|s| {
                        s.config
                            .active_section_for(next_route.as_str())
                            .map(|sec| sec.id.clone())
                    }).flatten();
                    self.section_selector.set(next_section);
                }
            }
            if untrack(|| sigs.locale_signal().with_view(|cur| cur != locale.as_str())) {
                let _ = sigs.locale_signal().set_str(&locale);
            }
            sigs.set_entity_search_rev(entity_search_rev);
            sigs.set_entity_search_loading(entity_search_loading);
            if sigs.entity_search_error().with_untracked(|cur| *cur != entity_search_error) {
                sigs.set_entity_search_error(entity_search_error);
            }
            sigs.set_search_open(search_open);
            if untrack(|| {
                sigs.search_query_signal()
                    .with_view(|cur| cur != search_query.as_str())
            }) {
                let _ = sigs.search_query_signal().set_str(&search_query);
            }
            sigs.set_search_selected(search_selected);
            sigs.set_mobile_drawer_open(mobile_drawer_open);
            sigs.set_sidebar_collapsed(sidebar_collapsed);
            sigs.set_sidebar_rev(sidebar_rev);
            sigs.set_copied_code_seq(copied_code_seq);
            sigs.set_anchor_nav_seq(anchor_nav_seq);
            if sigs.requested_scroll_seq().peek() != requested_scroll_seq {
                sigs.set_requested_scroll_y(requested_scroll_y);
                sigs.set_requested_scroll_seq(requested_scroll_seq);
            }
            sigs.set_theme_mode_u8(theme_mode_u8);
            sigs.set_platform_look_u8(platform_look_u8);
            sigs.set_language_u8(language_u8);
            sigs.set_reduced_motion(reduced_motion);
            sigs.set_inspector_open(inspector_open);
            if (sigs.text_scale().peek() - text_scale).abs() > f32::EPSILON {
                sigs.set_text_scale(text_scale);
            }
            if sigs.appearance().peek() != appearance {
                sigs.set_appearance(appearance);
            }
            if sigs.viewport_rev().peek() != viewport_rev {
                sigs.set_viewport_rev(viewport_rev);
            }
            if sigs.page_rev().peek() != page_rev {
                sigs.set_page_rev(page_rev);
            }
            if sigs.history_entry_id().peek() != history_entry_id {
                sigs.set_history_entry_id(history_entry_id);
            }
            if sigs.active_anchor().with_untracked(|cur| *cur != active_anchor) {
                sigs.set_active_anchor(active_anchor);
            }
            if sigs
                .copied_code_key()
                .with_untracked(|cur| *cur != copied_code_key)
            {
                sigs.set_copied_code_key(copied_code_key);
            }
            if sync_host_traits && let Some(store) = use_trait_store() {
                let _ = store.set::<TextScale>(text_scale);
                let _ = store.set::<ReducedMotion>(reduced_motion);
            }
        });
        true
    }
}
