//! Integration tests for `#[story]` macro, `StorySpec`, `StoryContext`, and `StoryRegistry`.

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_style::TypedStyle;
use nativeview_view::prelude::*;
use nativeview_view::story::{StoryRegistry, lookup_story, lookup_story_by_id, stories_in_group};

#[story]
fn default_card_example() -> impl View {
    view! {
        Node(test_id: "default-story-card", style: TypedStyle::col().padding(12.0)) {
            Text("Default story")
        }
    }
}

#[story(
    name = "Long Title Card",
    group = "Cards",
    widths = [320, 390, 768, 1280],
    contexts = [StoryContext::mobile(), StoryContext::dark(), StoryContext::rtl()]
)]
pub fn configured_card_example() -> impl View {
    view! {
        Node(test_id: "configured-story-card", style: TypedStyle::col().gap(8.0)) {
            Text("Meridian — Brand Guidelines for Partners")
        }
    }
}

#[test]
fn story_macro_emits_typed_spec_with_accurate_metadata_and_source_location() {
    let def = default_card_example_story();
    assert_eq!(def.name, "default_card_example");
    assert_eq!(def.fn_name, "default_card_example");
    assert_eq!(def.group, "");
    assert!(def.widths.is_empty());
    assert!(def.declared_contexts().is_empty());
    assert_eq!(def.resolve_contexts().len(), 1);
    assert!(def.file.ends_with("story.rs"));
    assert!(def.line > 0);
    assert!(def.column > 0);
    assert_ne!(def.id.raw(), 0);

    let cfg = configured_card_example_story();
    assert_eq!(cfg.name, "Long Title Card");
    assert_eq!(cfg.fn_name, "configured_card_example");
    assert_eq!(cfg.group, "Cards");
    assert_eq!(cfg.widths, &[320, 390, 768, 1280]);
    let ctxs = cfg.resolve_contexts();
    assert_eq!(ctxs.len(), 3);
    assert_eq!(ctxs[0].width, 390.0);
    assert_eq!(ctxs[0].pointer, StoryPointer::Touch);
    assert_eq!(ctxs[1].polarity, StoryPolarity::Dark);
    assert_eq!(ctxs[2].direction, StoryDirection::Rtl);
    assert_eq!(ctxs[2].locale, "ar-SA");
    assert_ne!(def.id, cfg.id);
}

#[test]
fn story_self_registers_on_call_and_mounts_in_story_context() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let ctx = StoryContext::mobile().with_polarity(StoryPolarity::Dark);
        ctx.wrap(configured_card_example_story().build_view())
    });
    surface.reconcile(FrameId(1));

    let text = nativeview_view::surface_text_of(&surface, "configured-story-card");
    assert!(text.is_ok() || surface.store().live_nodes().count() >= 3);

    // Tier-1 lazy registration populated the global zero-linker registry.
    let found = lookup_story("Long Title Card").expect("registered by display name");
    assert_eq!(found.id, configured_card_example_story().id);
    assert_eq!(lookup_story_by_id(found.id).map(|s| s.name), Some("Long Title Card"));
    assert!(stories_in_group("Cards").iter().any(|s| s.id == found.id));
}

#[story]
#[cfg(any())]
fn disabled_cfg_story() -> impl View {
    view! { Text("never compiled") }
}

#[story(name = "Enabled Cfg Story")]
#[allow(clippy::non_minimal_cfg)]
#[cfg(all())]
fn enabled_cfg_story() -> impl View {
    view! { Text("always compiled") }
}

#[story(name = "Legacy Story")]
#[deprecated(note = "use configured_card_example")]
#[doc(hidden)]
fn deprecated_story() -> impl View {
    view! { Text("legacy") }
}

#[test]
fn story_preserves_cfg_deprecated_and_doc_hidden_attributes() {
    let enabled = enabled_cfg_story_story();
    assert_eq!(enabled.name, "Enabled Cfg Story");

    #[allow(deprecated)]
    let legacy = deprecated_story_story();
    assert_eq!(legacy.name, "Legacy Story");
    let _view = legacy.build_view();
}

#[test]
fn isolated_story_registry_dedups_and_queries_by_group_and_path() {
    let mut reg = StoryRegistry::new();
    let a = default_card_example_story();
    let b = configured_card_example_story();

    reg.register_all(&[a, b, b]);
    assert_eq!(reg.len(), 2);
    assert_eq!(reg.find_by_name("Cards/Long Title Card").map(|s| s.id), Some(b.id));
    assert_eq!(reg.find_by_name("configured_card_example").map(|s| s.id), Some(b.id));
    assert_eq!(reg.in_group("Cards").len(), 1);
    assert_eq!(reg.list().len(), 2);

    reg.clear();
    assert!(reg.is_empty());
}
