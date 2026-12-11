//! Navbar workbench (platform look, text size, reduced motion, layout inspector, native run
//! commands) and the article's Copy .md action.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use nativeview_clipboard::ClipboardBackend;
use nativeview_motion::projection::read_layout_projection;
use nativeview_docs::tokens::COMPACT_MAX_PX;
use nativeview_docs::{DocsViewport, LayoutInspectorHook};
use nativeview_tables::media::MediaQuery;
use nativeview_ui::{AppBrand, PlatformLook, Polarity, Theme};

use crate::common::{build_config, DocsHarness};

fn attr(h: &DocsHarness, key: &str) -> Option<String> {
    let root = h.find("docs-root");
    h.raw_str(root, key)
}

fn open(h: &mut DocsHarness) {
    assert!(h.maybe_find("docs-workbench-panel").is_none(), "closed at rest");
    h.press("docs-workbench-toggle");
    h.find("docs-workbench-panel");
}

#[test]
fn platform_look_rethemes_the_whole_app_and_auto_restores_docs_tokens() {
    let mut h = DocsHarness::mount("/guides/quickstart", DocsViewport::desktop_default());
    assert_eq!(attr(&h, "data-platform-look").as_deref(), Some("auto"));
    let docs = Theme::preset(Polarity::Light, AppBrand::Docs);
    assert_eq!(h.bg(h.find("docs-root")), docs.surface.canvas);
    open(&mut h);
    for look in [PlatformLook::Apple, PlatformLook::Material, PlatformLook::Fluent, PlatformLook::Adwaita] {
        h.press(&format!("docs-workbench-look-tab-{}", look.as_str()));
        assert_eq!(attr(&h, "data-platform-look").as_deref(), Some(look.as_str()));
        let expected = docs.with_platform_look(look);
        assert_eq!(h.bg(h.find("docs-root")), expected.surface.canvas, "{look:?} canvas");
        assert!(h.maybe_find("docs-workbench-panel").is_some(), "{look:?}: panel stays open while choosing");
    }
    h.press("docs-workbench-look-tab-auto");
    assert_eq!(h.bg(h.find("docs-root")), docs.surface.canvas);
}

#[test]
fn text_size_reduced_motion_and_inspector_controls_update_state() {
    let calls = Arc::new(AtomicU8::new(0));
    let last = Arc::new(AtomicU8::new(2));
    let hook = {
        let (calls, last) = (Arc::clone(&calls), Arc::clone(&last));
        LayoutInspectorHook(Arc::new(move |on| {
            calls.fetch_add(1, Ordering::SeqCst);
            last.store(u8::from(on), Ordering::SeqCst);
        }))
    };
    let mut h = DocsHarness::mount_with("/", DocsViewport::desktop_default(), build_config(), Some(hook));
    assert_eq!(last.load(Ordering::SeqCst), 0, "hook receives the initial closed state");
    open(&mut h);

    for (tab, value) in [("1-3", "1.30"), ("0-85", "0.85"), ("1", "1.00")] {
        h.press(&format!("docs-workbench-text-scale-tab-{tab}"));
        assert_eq!(attr(&h, "data-text-scale").as_deref(), Some(value));
    }

    assert_eq!(attr(&h, "data-reduced-motion").as_deref(), Some("false"));
    h.press("docs-workbench-reduced-motion");
    assert_eq!(attr(&h, "data-reduced-motion").as_deref(), Some("true"));
    h.press("docs-workbench-reduced-motion");
    assert_eq!(attr(&h, "data-reduced-motion").as_deref(), Some("false"));

    let before = calls.load(Ordering::SeqCst);
    h.press("docs-workbench-inspector");
    assert_eq!(attr(&h, "data-nv-inspector").as_deref(), Some("true"));
    assert_eq!(last.load(Ordering::SeqCst), 1);
    assert!(h.maybe_find("docs-workbench-panel").is_none(), "turning the inspector on closes the popover");
    open(&mut h);
    h.press("docs-workbench-inspector");
    assert_eq!(attr(&h, "data-nv-inspector").as_deref(), Some("false"));
    assert_eq!(last.load(Ordering::SeqCst), 0);
    assert!(h.maybe_find("docs-workbench-panel").is_some(), "turning it off keeps the popover open");
    assert_eq!(calls.load(Ordering::SeqCst), before + 2, "one host call per toggle");

    h.press("docs-workbench-inspector");
    assert_eq!(last.load(Ordering::SeqCst), 1);
    drop(h);
    assert_eq!(last.load(Ordering::SeqCst), 0, "unmounting the app turns the host inspector off");
}

#[test]
fn layout_inspector_switch_needs_a_host_inspector() {
    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());
    open(&mut h);
    h.find("docs-workbench-reduced-motion");
    assert!(h.maybe_find("docs-workbench-inspector").is_none(), "no host hook, no switch");
}

/// Whether the selected look tab's sliding indicator takes part in shared-element flights.
fn look_indicator_flies(h: &DocsHarness, tab: &str) -> bool {
    let store = h.surface.store();
    let tab = h.find(tab);
    assert_eq!(h.aria_selected(tab), Some(true), "{tab:?} selected");
    store.children(tab).iter().any(|&c| read_layout_projection(store, c).is_some_and(|p| p.is_shared()))
}

#[test]
fn reduce_motion_zeroes_press_transitions_and_snaps_sliding_indicators() {
    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());
    open(&mut h);
    h.press("docs-workbench-look-tab-apple");
    assert!(look_indicator_flies(&h, "docs-workbench-look-tab-apple"), "indicator springs by default");
    h.press("docs-workbench-reduced-motion");
    h.press("docs-workbench-look-tab-material");
    assert!(!look_indicator_flies(&h, "docs-workbench-look-tab-material"), "Reduce motion: no flight");
    h.press("docs-workbench-reduced-motion");
    h.press("docs-workbench-look-tab-fluent");
    assert!(look_indicator_flies(&h, "docs-workbench-look-tab-fluent"));
    let docs = Theme::preset(Polarity::Light, AppBrand::Docs);
    assert_eq!(nativeview_docs::tokens::press_ms(&docs), u32::from(docs.motion.fast_ms));
    let mut reduced = docs;
    reduced.motion = docs.motion.reduced();
    assert_eq!(nativeview_docs::tokens::press_ms(&reduced), 0, "Reduce motion zeroes press transitions");
}

#[test]
fn panel_closes_on_escape_toggle_and_click_away() {
    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());
    open(&mut h);
    h.keydown("docs-workbench-panel", "Escape", false, false, false, false);
    assert!(h.maybe_find("docs-workbench-panel").is_none(), "Escape closes");
    open(&mut h);
    h.keydown("docs-workbench-toggle", "Escape", false, false, false, false);
    assert!(h.maybe_find("docs-workbench-panel").is_none(), "Escape on the toggle closes too");
    open(&mut h);
    h.press("docs-workbench-toggle");
    assert!(h.maybe_find("docs-workbench-panel").is_none(), "toggle closes");
    open(&mut h);
    h.press("docs-workbench-dismiss");
    assert!(h.maybe_find("docs-workbench-panel").is_none(), "click-away closes");
}

#[test]
fn native_run_commands_appear_only_with_a_native_package_and_copy_real_cli_flags() {
    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());
    open(&mut h);
    assert!(h.maybe_find("docs-workbench-run-macos").is_none(), "no package, no commands");

    let config = build_config().with_native_package("my-docs-cdylib");
    let mut h = DocsHarness::mount_with("/", DocsViewport::desktop_default(), config, None);
    open(&mut h);
    for (row, cmd) in [
        ("docs-workbench-run-macos", "cargo nv run -p my-docs-cdylib -t macos"),
        ("docs-workbench-run-skia", "cargo nv run -p my-docs-cdylib -t macos --shell skia"),
        ("docs-workbench-run-ios-simulator", "cargo nv run -p my-docs-cdylib -t ios-sim"),
        ("docs-workbench-run-android", "cargo nv run -p my-docs-cdylib -t android"),
    ] {
        let flags = cmd.strip_prefix("cargo nv run -p my-docs-cdylib ").expect("flags");
        assert!(h.text_of(row).ends_with(flags), "{row} shows its flags: {}", h.text_of(row));
        h.press(row);
        assert_eq!(h.clipboard.read_text().unwrap().as_deref(), Some(cmd));
    }
}

#[test]
fn compact_viewports_hide_the_workbench() {
    let h = DocsHarness::mount("/", DocsViewport::new(390.0, 844.0));
    assert_eq!(
        h.node_show_on(h.find("docs-workbench")),
        Some(MediaQuery::min_width(COMPACT_MAX_PX + 1)),
        "workbench is a desktop/tablet tool"
    );
}

#[test]
fn copy_markdown_writes_the_page_markdown_with_copied_feedback() {
    let mut h = DocsHarness::mount("/guides/quickstart", DocsViewport::desktop_default());
    assert!(h.text_of("docs-copy-markdown").contains("Copy .md"));
    h.press("docs-copy-markdown");
    let copied = h.clipboard.read_text().unwrap().unwrap_or_default();
    assert!(copied.starts_with("# Quickstart\n"), "{copied}");
    assert!(copied.contains("## Install Toolchain"), "{copied}");
    assert!(!copied.contains("title: \"Quickstart\""), "frontmatter stripped: {copied}");
    assert!(!copied.contains(":::") && !copied.contains("::step"), "directives flattened: {copied}");
    assert_eq!(copied.matches("# Quickstart").count(), 1, "body H1 replaced by the title: {copied}");
    assert!(h.text_of("docs-copy-markdown").contains("Copied"));
}
