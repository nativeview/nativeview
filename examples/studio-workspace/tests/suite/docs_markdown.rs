//! Docs Markdown codec ([`parse_markdown_blocks`] / `WorkspaceDoc::to_markdown`), the
//! `apply_active_doc_markdown` action, and the `nativeview-markdown` source editor panel.

use nativeview_abi::{EventBatchBuf, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_studio_workspace_app::{DocBlockKind, WorkspaceState, parse_markdown_blocks};
use nv_runtime::RuntimeApp;

use crate::common::MultiBackendHarness;

fn active_blocks(state: &WorkspaceState) -> Vec<(u32, DocBlockKind, String)> {
    state
        .active_doc()
        .expect("active doc")
        .blocks
        .iter()
        .map(|b| (b.id, b.kind, b.text.clone()))
        .collect()
}

#[test]
fn markdown_codec_roundtrips_seed_docs_and_parses_edge_cases() {
    let state = WorkspaceState::default();
    for doc in state.current.docs.iter() {
        let (title, blocks) = parse_markdown_blocks(&doc.to_markdown());
        assert_eq!(title.as_deref(), Some(doc.title.as_str()), "{}", doc.slug);
        let expected: Vec<_> = doc.blocks.iter().map(|b| (b.kind, b.text.clone())).collect();
        assert_eq!(blocks, expected, "{} must survive export -> import", doc.slug);
    }

    let src = "# First\r\n\r\nline one\nline two\n\n# Second\n### Deep\n####\n* [X] done\n- [ ] todo\n- [ ]   \n>  quoted \n>\n```rust\nfn a() {}\n\n  indented\n";
    let (title, blocks) = parse_markdown_blocks(src);
    assert_eq!(title.as_deref(), Some("First"), "first H1 is the title");
    assert_eq!(
        blocks,
        vec![
            (DocBlockKind::Heading1, "First".to_owned()),
            (DocBlockKind::Paragraph, "line one line two".to_owned()),
            (DocBlockKind::Heading1, "Second".to_owned()),
            (DocBlockKind::Heading2, "Deep".to_owned()),
            (DocBlockKind::Paragraph, "####".to_owned()),
            (DocBlockKind::Checklist { checked: true }, "done".to_owned()),
            (DocBlockKind::Checklist { checked: false }, "todo".to_owned()),
            (DocBlockKind::Paragraph, "- [ ]".to_owned()),
            (DocBlockKind::Callout, "quoted".to_owned()),
            (DocBlockKind::Paragraph, ">".to_owned()),
            (DocBlockKind::Code, "fn a() {}\n\n  indented".to_owned()),
        ],
        "unterminated fences keep their code; empty markers fall back to text"
    );
    assert_eq!(parse_markdown_blocks(""), (None, Vec::new()));
    assert_eq!(parse_markdown_blocks("```\n\n```\n\n"), (None, vec![(DocBlockKind::Code, String::new())]));
}

#[test]
fn apply_active_doc_markdown_reuses_ids_renames_and_is_one_undoable_action() {
    let mut state = WorkspaceState::default();
    let next_id = state.current.next_block_id;
    let history = state.history_len();
    let original = active_blocks(&state);

    assert_eq!(state.apply_active_doc_markdown("\n\n  \n"), None, "no blocks -> no-op");
    let unchanged = state.active_doc_markdown();
    assert_eq!(state.apply_active_doc_markdown(&unchanged), None, "unchanged -> no-op");
    assert_eq!(state.history_len(), history, "no-ops must not record history");

    let md = "# Renamed RFC\n\nNew intro.\n\n- [x] Ship it\n- [ ] Verify it";
    assert_eq!(state.apply_active_doc_markdown(md), Some(4));
    let doc = state.active_doc().expect("active doc");
    assert_eq!(doc.title, "Renamed RFC");
    assert_eq!(doc.to_markdown(), md);
    assert_eq!(
        doc.blocks.iter().map(|b| b.id).collect::<Vec<_>>(),
        [1, 2, 3, 4],
        "shrinking reuses the leading ids"
    );
    assert_eq!(state.current.next_block_id, next_id);
    assert_eq!(state.history_len(), history + 1);
    assert_eq!(state.current.action_label, "Apply Markdown -> Renamed RFC");
    assert_eq!(state.last_clipboard_notice.as_deref(), Some("Applied Markdown (4 blocks)"));

    let grown = format!("{md}\n\n## Extra\n\nMore text.");
    assert_eq!(state.apply_active_doc_markdown(&grown), Some(6));
    let ids: Vec<_> = active_blocks(&state).iter().map(|b| b.0).collect();
    assert_eq!(ids, [1, 2, 3, 4, next_id, next_id + 1], "growing allocates fresh ids");
    assert_eq!(state.current.next_block_id, next_id + 2);

    // Without a leading H1 the title is kept (and re-emitted by the exporter).
    assert_eq!(state.apply_active_doc_markdown("Only text."), Some(1));
    assert_eq!(state.active_doc().expect("doc").title, "Renamed RFC");
    assert_eq!(state.active_doc_markdown(), "# Renamed RFC\n\nOnly text.");

    state.scrub_undo();
    state.scrub_undo();
    state.scrub_undo();
    assert_eq!(active_blocks(&state), original, "time travel restores the original blocks");
    assert_eq!(state.active_doc().expect("doc").title, "RFC-042: Zero-Copy NvSceneView");
}

/// Presses `Cmd/Ctrl+<key>` (the editor's shortcut modifier) on `test_id`.
fn press_shortcut(h: &mut MultiBackendHarness, test_id: &str, key: &'static str) {
    let node = h.find_by_test_id(test_id).expect("editor textarea");
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node,
        timestamp: TimestampUs(h.next_frame * 16_000),
        key,
        code: key,
        flags: nativeview_ui::text_editing::editor_shortcut_modifier(),
        key_code: 0,
    });
    assert!(RuntimeApp::dispatch_events(&mut h.surface, batch.as_validated()));
    h.render_next();
}

#[test]
fn docs_markdown_editor_edits_mentions_reverts_and_applies_back_into_blocks() {
    let mut h = MultiBackendHarness::new(1280.0, 800.0);
    h.press("nav-docs");
    h.press("doc-export-md");
    assert!(h.ascii().contains("MARKDOWN EXPORT"));

    h.press("doc-md-mode-edit");
    for id in [
        "doc-md-editor-root",
        "doc-md-editor-textarea",
        "doc-md-editor-preview",
        "doc-md-editor-stats",
        "doc-md-editor-fmt-heading",
    ] {
        assert!(h.find_by_test_id(id).is_some(), "missing `{id}`\n{}", h.ascii());
    }
    let tree = h.ascii();
    assert!(tree.contains("MARKDOWN SOURCE"));
    assert!(tree.contains("In sync with the blocks"));
    assert!(tree.contains(" words") && tree.contains(" characters"), "stats footer");
    h.assert_no_horizontal_overflow("docs-markdown-editor-1280x800");

    // `@` completes workspace document slugs.
    h.type_text("doc-md-editor-textarea", "# RFC-042: Zero-Copy NvSceneView\n\nSee @rel");
    assert!(h.find_by_test_id("doc-md-editor-mention-release-v1").is_some());
    assert!(h.find_by_test_id("doc-md-editor-mention-rfc-042").is_none());
    h.press("doc-md-editor-mention-release-v1");
    assert!(h.ascii().contains("See @release-v1"));
    assert!(h.ascii().contains("Unapplied edits"));
    assert!(h.find_by_test_id("doc-block-4").is_some(), "drafts do not touch blocks");

    h.press("doc-md-revert");
    assert!(h.ascii().contains("In sync with the blocks"));
    assert!(!h.ascii().contains("See @release-v1"));

    h.type_text(
        "doc-md-editor-textarea",
        "# RFC-042: Zero-Copy NvSceneView\n\nRewritten in the Markdown editor.\n\n- [ ] Ship the editor",
    );
    h.press("doc-md-apply");
    let tree = h.ascii();
    assert!(tree.contains("In sync with the blocks"));
    assert!(tree.contains("3 blocks | 0/1 checks"), "{tree}");
    assert!(tree.contains("Applied Markdown (3 blocks)"));
    for id in ["doc-block-1", "doc-block-2", "doc-block-3"] {
        assert!(h.find_by_test_id(id).is_some(), "missing `{id}`");
    }
    assert!(h.find_by_test_id("doc-block-4").is_none());

    // Cmd/Ctrl+Enter applies too; the new trailing block gets a fresh id.
    h.type_text(
        "doc-md-editor-textarea",
        "# RFC-042: Zero-Copy NvSceneView\n\nRewritten in the Markdown editor.\n\n- [ ] Ship the editor\n\n> Applied from the keyboard",
    );
    press_shortcut(&mut h, "doc-md-editor-textarea", "Enter");
    assert!(h.ascii().contains("4 blocks | 0/1 checks"));
    assert!(h.find_by_test_id("doc-block-16").is_some());

    // The Rendered mode shows the rebuilt blocks; time travel restores the seed document.
    h.press("doc-md-mode-rendered");
    assert!(h.find_by_test_id("doc-markdown-rendered").is_some());
    assert!(h.ascii().contains("Applied from the keyboard"));
    h.press("tt-undo");
    h.press("tt-undo");
    assert!(h.ascii().contains("7 blocks | 1/2 checks"));
    assert!(h.ascii().contains("Binary ABI Invariants"));
    assert!(h.find_by_test_id("doc-block-16").is_none());

    // Compact layout: the editor starts in Write mode and does not overflow.
    let mut h_mob = MultiBackendHarness::new(393.0, 852.0);
    h_mob.press("mobile-toggle-nav");
    h_mob.press("nav-docs");
    h_mob.press("doc-export-md");
    h_mob.press("doc-md-mode-edit");
    assert!(h_mob.find_by_test_id("doc-md-editor-textarea").is_some());
    assert!(h_mob.find_by_test_id("doc-md-editor-preview").is_none());
    h_mob.assert_no_horizontal_overflow("docs-markdown-editor-393x852");
}

fn editor_value(h: &MultiBackendHarness) -> String {
    let id = h
        .find_by_test_id("doc-md-editor-textarea")
        .expect("editor textarea");
    h.surface
        .surface()
        .store()
        .try_row::<nativeview_text_input::TextInput>(id)
        .expect("text input row")
        .value()
        .to_owned()
}

#[test]
fn docs_markdown_editor_undo_history_is_per_document() {
    let mut h = MultiBackendHarness::new(1280.0, 800.0);
    h.press("nav-docs");
    h.press("doc-export-md");
    h.press("doc-md-mode-edit");
    let rfc = editor_value(&h);
    assert!(rfc.starts_with("# RFC-042"), "{rfc}");
    h.type_text("doc-md-editor-textarea", "# RFC-042 draft only in doc 1");
    assert_eq!(editor_value(&h), "# RFC-042 draft only in doc 1");

    // Switching documents remounts the editor with a fresh history: Undo has nothing to undo
    // and never writes doc 1's text into doc 2.
    h.press("doc-tab-2");
    let release = editor_value(&h);
    assert!(release.starts_with("# Release Checklist"), "{release}");
    press_shortcut(&mut h, "doc-md-editor-textarea", "z");
    assert_eq!(editor_value(&h), release);
    assert!(h.ascii().contains("In sync with the blocks"));

    // Back on doc 1 the unapplied draft is still shown, again with its own fresh history.
    h.press("doc-tab-1");
    assert_eq!(editor_value(&h), "# RFC-042 draft only in doc 1");
    press_shortcut(&mut h, "doc-md-editor-textarea", "z");
    assert_eq!(editor_value(&h), "# RFC-042 draft only in doc 1");
}
