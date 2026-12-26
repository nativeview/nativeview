//! Edge-case tests for `FilterBar` (`parse_filter_query`, `serialize_filter_query`,
//! `FilterBarState`, chip removal, Backspace-on-empty, presets, clear-all, `/` shortcut focus,
//! Light/Dark themes, and Web SSR).

use std::sync::{Arc, Mutex};

use nativeview_backend_web::WebBackend;
use nativeview_tables::tables::Interaction;
use nativeview_ui::{
    parse_filter_query, serialize_filter_query, FilterBar, FilterBarState, FilterPreset,
    FilterToken, ShortcutProvider, Theme, ThemeProvider,
};
use nativeview_view::{component, view, View};

use crate::common::{subtree_text, TextScope, UiHarness};

#[test]
fn filter_query_parser_serializer_handles_quotes_escapes_negation_and_unicode() {
    assert!(parse_filter_query("   \t\n  ").is_empty());

    let query = r#"status:open -env:prod author:"Ada \"Countess\" Lovelace" city:"München" -"false alarm" plain"#;
    let tokens = parse_filter_query(query);
    assert_eq!(
        tokens,
        vec![
            FilterToken::facet("status", "open"),
            FilterToken::negated_facet("env", "prod"),
            FilterToken::facet("author", "Ada \"Countess\" Lovelace"),
            FilterToken::facet("city", "München"),
            FilterToken {
                key: None,
                value: "false alarm".to_owned(),
                negated: true,
            },
            FilterToken::text("plain"),
        ]
    );

    // Round-trip invariant.
    let serialized = serialize_filter_query(&tokens);
    assert_eq!(parse_filter_query(&serialized), tokens);

    // Edge cases: unclosed quote, bare `-`, trailing `key:`.
    let edge = parse_filter_query(r#"- tag: title:"unterminated value"#);
    assert_eq!(
        edge,
        vec![
            FilterToken::text("-"),
            FilterToken::text("tag:"),
            FilterToken::facet("title", "unterminated value"),
        ]
    );
}

#[test]
fn filter_bar_state_commit_backspace_presets_and_clear() {
    let mut state = FilterBarState::from_query("env:staging");
    assert_eq!(state.tokens().len(), 1);

    state.set_draft("level:error");
    assert!(!state.handle_backspace(), "non-empty draft must not pop token");
    assert!(state.commit_draft());
    assert_eq!(state.tokens().len(), 2);
    assert!(state.draft().is_empty());

    assert!(state.handle_backspace(), "empty draft pops last token");
    assert_eq!(state.tokens(), &[FilterToken::facet("env", "staging")]);

    let preset = FilterPreset::new("errors", "Errors only", "level:error -muted:true");
    state.apply_preset(&preset);
    assert_eq!(state.active_preset(), Some("errors"));
    assert_eq!(state.tokens().len(), 2);

    state.clear();
    assert!(state.is_empty());
    assert_eq!(state.active_preset(), None);
}

#[test]
fn filter_bar_view_interactions_slash_shortcut_and_ssr() {
    let changes = Arc::new(Mutex::new(Vec::<Vec<FilterToken>>::new()));
    let preset_picks = Arc::new(Mutex::new(Vec::<String>::new()));
    let changes_cb = Arc::clone(&changes);
    let preset_cb = Arc::clone(&preset_picks);

    #[component]
    fn FilterApp(
        changes_cb: Arc<Mutex<Vec<Vec<FilterToken>>>>,
        preset_cb: Arc<Mutex<Vec<String>>>,
    ) -> impl View {
        let presets = vec![
            FilterPreset::new("active", "Active", "status:active"),
            FilterPreset::new("failed", "Failed", "status:failed -ignored:true"),
        ];
        view! {
            ThemeProvider(theme: Theme::DARK) {
                ShortcutProvider {
                    FilterBar(
                        test_id: "filters",
                        initial_query: "region:eu -env:dev",
                        presets: presets,
                        on_change: move |toks: Vec<FilterToken>| {
                            changes_cb.lock().unwrap().push(toks);
                        },
                        on_preset_select: move |p: FilterPreset| {
                            preset_cb.lock().unwrap().push(p.id);
                        },
                    )
                }
            }
        }
    }

    let mut h = UiHarness::new(move || {
        FilterApp::builder()
            .changes_cb(changes_cb)
            .preset_cb(preset_cb)
            .build()
    });

    assert_eq!(subtree_text(h.surface.store(), h.find("filter-chip-0"), TextScope::All), "region:eu×");
    assert_eq!(subtree_text(h.surface.store(), h.find("filter-chip-1"), TextScope::All), "-env:dev×");

    // Submit a new token through the text input.
    h.submit("filter-bar-input", "owner:\"Grace Hopper\"");
    assert!(h.maybe_find("filter-chip-2").is_some());

    // Backspace on empty input pops the newly added token.
    h.keydown("filter-bar-input", "Backspace", false);
    assert!(h.maybe_find("filter-chip-2").is_none());

    // Remove first chip by clicking its × button.
    h.press("filter-chip-remove-0");
    assert_eq!(subtree_text(h.surface.store(), h.find("filter-chip-0"), TextScope::All), "-env:dev×");

    // Activate preset pill.
    h.press("filter-preset-1");
    assert_eq!(*preset_picks.lock().unwrap(), vec!["failed".to_owned()]);
    assert_eq!(subtree_text(h.surface.store(), h.find("filter-chip-0"), TextScope::All), "status:failed×");

    // Pressing `/` outside text input sets autofocus on filter-bar-input via ShortcutProvider.
    h.keydown("filters", "/", false);
    let input_id = h.find("filter-bar-input");
    assert!(
        h.surface
            .store()
            .try_row::<Interaction>(input_id)
            .is_some_and(|i| i.autofocus()),
        "`/` shortcut must request focus on filter input"
    );

    // Clear all removes chips and hides Clear button.
    h.press("filter-bar-clear");
    assert!(h.maybe_find("filter-chip-0").is_none());
    assert!(h.maybe_find("filter-bar-clear").is_none());

    let ssr = WebBackend::new().render_html(h.surface.store());
    assert!(ssr.contains("Filter bar"));
    assert!(ssr.contains("Failed"));
}
