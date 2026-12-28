//! Zero-allocation heap-guard suite for `nativeview-docs` hot paths.

use std::hint::black_box;
use std::sync::{Arc, Mutex};

use nativeview_view::{Node, View};
use nativeview_docs::{
    active_heading_for_scroll, callout_tone, default_component_registry, docs_theme_config,
    search_match_segments, snapshot_appearance, syntax_color, DocsAppState, DocsHostServices,
    DocsRoute, DocsSiteConfig, DocsViewport, PlaygroundMeta, PlaygroundRegistry, ThemeModeCell,
};
use nativeview_interop::ContrastLevel;
use nativeview_mdx::{
    compile_site_with_validation, CalloutKind, CompileOptions, SearchHitRef, SiteSource, MdxTokenKind,
};
use nativeview_system_env::{ColorScheme, ThemeSnapshot};
use nativeview_ui::{Appearance, ThemeMode};

use nativeview_test_support::count_allocs;

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn dummy_demo() -> impl View {
    Node::new()
}

#[test]
fn counting_alloc_positive_probe() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let (nonzero, allocs) = count_allocs(|| black_box(vec![1u8; 64]));
    drop(nonzero);
    assert!(
        allocs >= 1,
        "positive probe failed: Vec allocation must increment CountingAlloc (got {allocs})"
    );
}

#[test]
fn theme_resolution_syntax_tokens_and_callout_tones_are_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let cell = ThemeModeCell::new(ThemeMode::System);
    let snapshots = [
        ThemeSnapshot {
            color_scheme: Some(ColorScheme::Dark),
            contrast: ContrastLevel::Standard,
            ..ThemeSnapshot::default()
        },
        ThemeSnapshot {
            color_scheme: Some(ColorScheme::Light),
            contrast: ContrastLevel::High,
            ..ThemeSnapshot::default()
        },
        ThemeSnapshot {
            color_scheme: None,
            contrast: ContrastLevel::Standard,
            ..ThemeSnapshot::default()
        },
    ];
    let token_kinds = [
        MdxTokenKind::Plain,
        MdxTokenKind::Keyword,
        MdxTokenKind::TypeName,
        MdxTokenKind::StringLit,
        MdxTokenKind::Comment,
        MdxTokenKind::Number,
        MdxTokenKind::Function,
        MdxTokenKind::Macro,
        MdxTokenKind::Attribute,
        MdxTokenKind::Punctuation,
        MdxTokenKind::DiffAdd,
        MdxTokenKind::DiffDel,
    ];
    let callout_kinds = [
        CalloutKind::Tip,
        CalloutKind::Info,
        CalloutKind::Warning,
        CalloutKind::Danger,
        CalloutKind::Note,
    ];

    let (checksum, allocs) = count_allocs(|| {
        let mut acc = 0u64;
        for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
            cell.set(mode);
            let loaded = cell.get();
            for snap in &snapshots {
                let appearance = snapshot_appearance(black_box(snap), true);
                let theme = docs_theme_config(loaded).resolve(appearance);
                for &tk in &token_kinds {
                    let c = syntax_color(&theme.syntax, tk);
                    acc = acc.wrapping_add(u64::from(c.r) + u64::from(c.g) + u64::from(c.b) + u64::from(c.a));
                }
                for &ck in &callout_kinds {
                    let tone = callout_tone(&theme, ck);
                    let c = tone.colors.text;
                    acc = acc.wrapping_add(
                        u64::from(c.r) + u64::from(c.g) + u64::from(c.b) + tone.label.len() as u64,
                    );
                }
            }
        }
        black_box(acc)
    });

    assert_ne!(checksum, 0);
    assert_eq!(
        allocs, 0,
        "docs theme / syntax_color / callout_tone hot paths must allocate 0 bytes (got {allocs})"
    );
}

#[test]
fn docs_state_viewport_search_cursor_and_registry_lookups_are_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        "---\ntitle: \"Home\"\ndescription: \"Docs home\"\n---\n\n# Home\n\nWelcome.\n",
    );
    let (site, diags) = compile_site_with_validation(
        &src,
        &CompileOptions::default(),
        &default_component_registry(),
    );
    assert!(diags.is_empty(), "minimal site compiled with diagnostics: {diags:?}");
    let site = Arc::new(site);

    let mut playgrounds = PlaygroundRegistry::new();
    playgrounds.register(
        PlaygroundMeta::new("counter", "Counter", "fn main() {}"),
        dummy_demo,
    );
    let playgrounds = Arc::new(playgrounds);
    let host_services = DocsHostServices::new();
    let mut state = DocsAppState::new(
        DocsSiteConfig::new("NV Docs"),
        site,
        Arc::clone(&playgrounds),
        host_services,
        DocsRoute::root(),
        DocsViewport::desktop_default(),
    );

    let (ok, allocs) = count_allocs(|| {
        state.set_viewport(390.0, 844.0);
        let mobile_label = state.viewport.mode_label();
        state.set_viewport(1280.0, 800.0);
        let desktop_label = state.viewport.mode_label();
        state.open_search();
        state.move_search_selection(1, 5);
        state.move_search_selection(-2, 5);
        let sel = state.search_selected;
        state.close_search();
        let theme = state.theme();
        let mode = state.theme_mode();
        let collapsed = state.is_folder_collapsed("guides");
        let copied = state.is_code_copied("block-0");
        let has_demo = playgrounds.contains("counter") && playgrounds.get("counter").is_some();
        let external_none = DocsRoute::parse_link_target("https://example.com").is_none()
            && DocsRoute::parse_link_target("mailto:dev@example.com").is_none()
            && DocsRoute::parse_link_target("").is_none();

        mobile_label == "mobile"
            && desktop_label == "desktop"
            && sel == 4
            && theme.is_dark()
            && mode == ThemeMode::System
            && !collapsed
            && !copied
            && has_demo
            && external_none
            && state.appearance == Appearance::DARK
    });

    assert!(ok);
    assert_eq!(
        allocs, 0,
        "DocsAppState viewport/search-cursor/theme & PlaygroundRegistry lookup must allocate 0 bytes (got {allocs})"
    );
}

#[test]
fn query_search_into_scroll_spy_and_match_segments_are_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        "---\ntitle: \"Native View Engine\"\ndescription: \"Binary ABI and interactive Button & Tabs guide.\"\n---\n\n# Native View Engine\n\n## Architecture Overview\n\nBinary ABI frames.\n\n## Interactive Button Guide\n\nComposable Button and Tabs components.\n",
    );
    src.insert(
        "layout.mdx",
        "---\ntitle: \"Layout Engine\"\ndescription: \"Taffy Flexbox and Grid over NodeStore.\"\n---\n\n# Layout Engine\n\n## Flexbox Pipeline\n\nZero mirror trees.\n",
    );
    let (site, diags) = compile_site_with_validation(
        &src,
        &CompileOptions::default(),
        &default_component_registry(),
    );
    assert!(diags.is_empty(), "zero-alloc site diagnostics: {diags:?}");
    let site = Arc::new(site);

    let state = DocsAppState::new(
        DocsSiteConfig::new("NV Docs"),
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::root(),
        DocsViewport::desktop_default(),
    );

    let mut hits: Vec<SearchHitRef<'_>> = Vec::with_capacity(16);
    let mut segments: Vec<(&str, bool)> = Vec::with_capacity(16);
    let headings = [
        ("architecture-overview", -240.0_f32),
        ("interactive-button-guide", 48.0_f32),
        ("flexbox-pipeline", 420.0_f32),
    ];

    // Warm buffers once before measuring steady-state allocations.
    state.query_search_into("button", 8, &mut hits);
    search_match_segments("Interactive Button & Tabs Guide", "button tabs", &mut segments);

    let (summary, allocs) = count_allocs(|| {
        let mut total_hits = 0usize;
        let mut total_segs = 0usize;
        let mut active_len = 0usize;
        for _ in 0..32 {
            state.query_search_into(black_box("button"), 8, &mut hits);
            total_hits += hits.len();
            state.query_search_into(black_box(""), 8, &mut hits);
            total_hits += hits.len();
            search_match_segments(
                black_box("Interactive Button & Tabs Guide"),
                black_box("button tabs"),
                &mut segments,
            );
            total_segs += segments.len();
            if let Some(active) = active_heading_for_scroll(black_box(&headings), 80.0, false) {
                active_len += active.len();
            }
            if let Some(bottom) = active_heading_for_scroll(black_box(&headings), 80.0, true) {
                active_len += bottom.len();
            }
        }
        black_box((total_hits, total_segs, active_len))
    });

    assert!(summary.0 > 0 && summary.1 > 0 && summary.2 > 0);
    assert_eq!(
        allocs, 0,
        "query_search_into / active_heading_for_scroll / search_match_segments must allocate 0 bytes (got {allocs})"
    );
}

#[test]
fn multi_locale_query_search_into_is_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        "---\ntitle: \"Overview\"\ndescription: \"English overview and billing guide.\"\n---\n\n# Overview\n\nBinary ABI frames.\n",
    );
    src.insert(
        "guides/auth.mdx",
        "---\ntitle: \"Authentication\"\ndescription: \"Sign in with passkeys.\"\n---\n\n# Authentication\n\nEnglish auth.\n",
    );
    src.insert(
        "guides/billing.mdx",
        "---\ntitle: \"Billing\"\ndescription: \"Manage invoices and billing plans.\"\n---\n\n# Billing\n\nEnglish billing fallback.\n",
    );
    src.insert(
        "de/index.mdx",
        "---\ntitle: \"Übersicht\"\ndescription: \"Deutsche Übersicht.\"\n---\n\n# Übersicht\n\nBinäre ABI-Frames.\n",
    );
    src.insert(
        "de/guides/auth.mdx",
        "---\ntitle: \"Authentifizierung\"\ndescription: \"Mit Passkeys anmelden.\"\n---\n\n# Authentifizierung\n\nDeutsche Authentifizierung.\n",
    );
    let (site, diags) = compile_site_with_validation(
        &src,
        &CompileOptions::default(),
        &default_component_registry(),
    );
    assert!(diags.is_empty(), "multi-locale zero-alloc diagnostics: {diags:?}");
    let site = Arc::new(site);

    let cfg = DocsSiteConfig::new("NV Docs")
        .with_docs_prefix("/docs")
        .with_locales(
            vec![
                nativeview_docs::DocsLocaleConfig::english(),
                nativeview_docs::DocsLocaleConfig::german(),
            ],
            "en",
        );
    let mut state = DocsAppState::new(
        cfg,
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs/de"),
        DocsViewport::desktop_default(),
    );
    state.switch_locale("de");

    let mut hits: Vec<SearchHitRef<'_>> = Vec::with_capacity(16);
    // Warm buffers once before measuring steady-state allocations.
    state.query_search_into("billing", 8, &mut hits);
    state.query_search_into("authentifizierung", 8, &mut hits);
    state.query_search_into("", 8, &mut hits);

    let (summary, allocs) = count_allocs(|| {
        let mut total = 0usize;
        for _ in 0..32 {
            state.query_search_into(black_box("billing"), 8, &mut hits);
            total += hits.len();
            state.query_search_into(black_box("authentifizierung"), 8, &mut hits);
            total += hits.len();
            state.query_search_into(black_box(""), 8, &mut hits);
            total += hits.len();
        }
        black_box(total)
    });

    assert!(summary > 0, "multi-locale German + fallback search must return hits");
    assert_eq!(
        allocs, 0,
        "configured multi-locale query_search_into must allocate 0 bytes (got {allocs})"
    );
}
