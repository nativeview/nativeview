//! Multi-block / nested `view!` ordinal tests, `RsxWatchCache` dual-dispatch tests, and end-to-end
//! `HotPatchIndex` + `NodeStore` roundtrip tests.

use nativeview_engine::HotPatchMsg;
use nativeview_hot_reload::{AnchorKey as HotAnchorKey, HotPatchIndex};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatchView};
use nativeview_tables::tables::{Layout, TextContent, Typography, Visual, register_core_tables};
use nativeview_view_syntax::compute_anchor_key;

use crate::rsx_diff::RsxWatchCache;

use super::super::{classify_for_watch, diff_view_source, has_view_macro};
use super::expect_tier1;

#[test]
fn multiple_and_nested_view_blocks_preserve_monotonic_ordinals_and_exact_anchors() {
    let base = r#"
fn header() -> impl View {
    // view! { "ignored comment" }
    let _lit = "view! { \"ignored string\" }";
    view! {
        Row(gap: 4.0) {
            "Header"
        }
    }
}

fn body() -> impl View {
    view! {
        Dialog(content: move || view! { Text("Inside dialog", font_size: 14.0) }) {
            "Trigger"
        }
    }
}
"#;
    let edited = base
        .replace("\"Header\"", "\"Top Bar\"")
        .replace("\"Inside dialog\"", "\"Updated dialog\"")
        .replace("font_size: 14.0", "font_size: 18.0")
        .replace("\"Trigger\"", "\"Open\"");

    let msgs = expect_tier1(diff_view_source(r".\src\ui\page.rs", base, &edited, 9));
    assert_eq!(msgs.len(), 3);

    let k0 = compute_anchor_key("src/ui/page.rs", 0, &[0, 0]).0;
    let k1 = compute_anchor_key("src/ui/page.rs", 1, &[0, 0]).0;
    let k2 = compute_anchor_key("src/ui/page.rs", 2, &[0]).0;

    let keys: Vec<u64> = msgs
        .iter()
        .map(|m| match m {
            HotPatchMsg::TemplatePatch {
                template_key,
                node_path,
                ..
            } => {
                assert!(node_path.is_empty());
                *template_key
            }
            other => unreachable!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(keys, vec![k0, k1, k2]);

    let HotPatchMsg::TemplatePatch {
        row_patch_words,
        text_replacements,
        ..
    } = &msgs[2]
    else {
        unreachable!();
    };
    assert_eq!(
        text_replacements.as_slice(),
        &[("Inside dialog".to_owned(), "Updated dialog".to_owned())]
    );
    let view = RowPatchView::from_words(row_patch_words).expect("valid RowPatch");
    assert_eq!(view.get_prop(Typography::FONT_SIZE), Some(18.0));
}

#[test]
fn end_to_end_roundtrip_applies_view_diff_patches_into_hot_patch_index_and_node_store() {
    register_core_tables();
    let rel_file = "examples/demo/src/app.rs";
    let base = r#"
fn app(items: &[&str]) -> impl View {
    view! {
        Column(style: TypedStyle::col().padding(8.0).bg(Rgba::rgb(10, 20, 30))) {
            Text("Hello", color: Rgba::rgb(200, 200, 200), font_size: 16.0)
            for item in items {
                Row(gap: 6.0) {
                    "Item badge"
                }
            }
        }
    }
}
"#;
    let edited = base
        .replace(".padding(8.0)", ".padding(24.0)")
        .replace("Rgba::rgb(10, 20, 30)", "Rgba::rgb(40, 50, 60)")
        .replace("\"Hello\"", "\"Hello NativeView\"")
        .replace("Rgba::rgb(200, 200, 200)", "Rgba::rgb(255, 255, 255)")
        .replace("font_size: 16.0", "font_size: 22.0")
        .replace("gap: 6.0", "gap: 14.0")
        .replace("\"Item badge\"", "\"Updated badge\"");

    let msgs = expect_tier1(diff_view_source(rel_file, base, &edited, 42));
    assert_eq!(msgs.len(), 4);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut index = HotPatchIndex::new();
    let (col_id, text_id, row_ids, badge_ids) = {
        let mut tx = store.tx();
        let col = tx.create();
        tx.edit::<Layout>(col).padding_top(Length::points(8.0));
        tx.edit::<Visual>(col).background(Rgba::rgb(10, 20, 30));

        let txt = tx.create();
        tx.edit::<TextContent>(txt).text("Hello");
        tx.edit::<Typography>(txt)
            .color(Rgba::rgb(200, 200, 200))
            .font_size(16.0);

        let mut col_children = vec![txt];
        let mut rows = Vec::new();
        let mut badges = Vec::new();
        for _ in 0..3 {
            let row = tx.create();
            tx.edit::<Layout>(row)
                .row_gap(Length::points(6.0))
                .column_gap(Length::points(6.0));
            let badge = tx.create();
            tx.edit::<TextContent>(badge).text("Item badge");
            tx.set_children(row, &[badge]);
            col_children.push(row);
            rows.push(row);
            badges.push(badge);
        }
        tx.set_children(col, &col_children);
        tx.set_children(NodeId::ROOT, &[col]);
        tx.commit_into(&mut changes);
        (col, txt, rows, badges)
    };

    index.register_anchor(
        col_id,
        HotAnchorKey::new(compute_anchor_key(rel_file, 0, &[0]).0),
    );
    index.register_anchor(
        text_id,
        HotAnchorKey::new(compute_anchor_key(rel_file, 0, &[0, 0]).0),
    );
    let for_row_key = HotAnchorKey::new(compute_anchor_key(rel_file, 0, &[0, 1, 0, 0]).0);
    let for_badge_key = HotAnchorKey::new(compute_anchor_key(rel_file, 0, &[0, 1, 0, 0, 0]).0);
    for &r in &row_ids {
        index.register_anchor(r, for_row_key);
    }
    for &b in &badge_ids {
        index.register_anchor(b, for_badge_key);
    }

    {
        let mut tx = store.tx();
        for msg in &msgs {
            let bytes = msg.to_bytes().expect("serialize HotPatchMsg");
            let decoded = HotPatchMsg::from_bytes(&bytes).expect("decode HotPatchMsg");
            assert!(
                index.apply_hot_patch_now(&mut tx, &decoded),
                "HotPatchIndex failed to apply {decoded:?}"
            );
        }
        tx.commit_into(&mut changes);
    }

    let col_layout = store.try_row::<Layout>(col_id).expect("col layout");
    assert_eq!(col_layout.padding_top(), Length::points(24.0));
    assert_eq!(col_layout.padding_bottom(), Length::points(24.0));
    assert_eq!(
        store.try_row::<Visual>(col_id).expect("col visual").background(),
        Rgba::rgb(40, 50, 60)
    );

    assert_eq!(
        store.try_row::<TextContent>(text_id).expect("text content").text(),
        "Hello NativeView"
    );
    let txt_typo = store.try_row::<Typography>(text_id).expect("text typo");
    assert_eq!(txt_typo.color(), Rgba::rgb(255, 255, 255));
    assert_eq!(txt_typo.font_size(), 22.0);

    for &r in &row_ids {
        let rl = store.try_row::<Layout>(r).expect("row layout");
        assert_eq!(rl.row_gap(), Length::points(14.0));
        assert_eq!(rl.column_gap(), Length::points(14.0));
    }
    for &b in &badge_ids {
        assert_eq!(
            store.try_row::<TextContent>(b).expect("badge text").text(),
            "Updated badge"
        );
    }
}

#[test]
fn watch_cache_dual_dispatch_handles_view_and_rsx_files_atomically() {
    let dir = std::env::temp_dir().join(format!("nv-view-diff-watch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let src_dir = dir.join("src");
    std::fs::create_dir_all(&src_dir).expect("create temp crate");
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .expect("write Cargo.toml");

    let view_file = src_dir.join("view_ui.rs");
    let rsx_file = src_dir.join("rsx_ui.rs");

    let view_base = "fn ui() -> impl View {\n    view! { Column(gap: 8.0) { \"Alpha\" } }\n}\n";
    let rsx_base =
        "fn legacy() -> Element {\n    rsx! { view { test_id: \"old\", padding: 4.0 } }\n}\n";
    assert!(has_view_macro(view_base));
    assert!(!has_view_macro(rsx_base));

    std::fs::write(&view_file, view_base).expect("write view_ui.rs");
    std::fs::write(&rsx_file, rsx_base).expect("write rsx_ui.rs");

    let mut cache = RsxWatchCache::new();
    cache.seed_dir(&src_dir);

    let view_v1 = view_base.replace("\"Alpha\"", "\"Beta\"");
    let rsx_v1 = rsx_base.replace("padding: 4.0", "padding: 12.0");
    std::fs::write(&view_file, &view_v1).expect("edit view_ui.rs");
    std::fs::write(&rsx_file, &rsx_v1).expect("edit rsx_ui.rs");

    let batch = cache
        .classify_batch_with(&[view_file.clone(), rsx_file.clone()], 2, classify_for_watch)
        .expect("mixed view! + rsx! Tier-1 batch");
    assert_eq!(batch.len(), 2);

    let expected_key = compute_anchor_key("src/view_ui.rs", 0, &[0, 0]).0;
    let HotPatchMsg::TemplatePatch {
        template_key,
        node_path,
        text_replacements,
        ..
    } = &batch[0].messages[0]
    else {
        unreachable!("expected view! TemplatePatch");
    };
    assert_eq!(*template_key, expected_key);
    assert!(node_path.is_empty());
    assert_eq!(
        text_replacements.as_slice(),
        &[("Alpha".to_owned(), "Beta".to_owned())]
    );

    let noop = cache
        .classify_batch_with(std::slice::from_ref(&view_file), 3, classify_for_watch)
        .expect("unchanged save is NoOp");
    assert!(noop.is_empty());

    let view_v2 = view_v1.replace("\"Beta\"", "\"Gamma\"");
    std::fs::write(&view_file, &view_v2).expect("edit view_ui.rs v2");
    let batch2 = cache
        .classify_batch_with(std::slice::from_ref(&view_file), 4, classify_for_watch)
        .expect("second view! edit");
    let HotPatchMsg::TemplatePatch {
        text_replacements, ..
    } = &batch2[0].messages[0]
    else {
        unreachable!();
    };
    assert_eq!(
        text_replacements.as_slice(),
        &[("Beta".to_owned(), "Gamma".to_owned())]
    );

    // Failed sibling Tier-2 edit leaves baselines untouched (atomic rollback).
    let view_v3 = view_v2.replace("gap: 8.0", "gap: 16.0");
    let rsx_broken = "fn legacy() -> Element { let x = 1; rsx! { view { padding: 12.0 } } }\n";
    std::fs::write(&view_file, &view_v3).expect("edit view_ui.rs v3");
    std::fs::write(&rsx_file, rsx_broken).expect("break rsx_ui.rs");
    assert!(
        cache
            .classify_batch_with(&[view_file.clone(), rsx_file.clone()], 5, classify_for_watch)
            .is_err()
    );
    let recovered = cache
        .classify_batch_with(std::slice::from_ref(&view_file), 6, classify_for_watch)
        .expect("view_file baseline preserved after failed sibling");
    assert_eq!(recovered.len(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn embed_card_canary_ui_parses_and_emits_tier1_patch() {
    register_core_tables();
    let rel_file = "examples/embed-card/src/ui.rs";
    let canary_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(rel_file);
    let base = std::fs::read_to_string(&canary_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", canary_path.display()));
    let base = base.as_str();
    assert!(has_view_macro(base), "embed-card/src/ui.rs must use view!");

    let edited = base
        .replace("\"+1 Increment\"", "\"+1 Boost\"")
        .replace(".font_size(13.0)", ".font_size(15.0)");
    assert_ne!(base, edited, "expected canary text/style tokens in embed-card/src/ui.rs");

    let msgs = expect_tier1(diff_view_source(rel_file, base, &edited, 1));
    assert_eq!(msgs.len(), 1, "text + style edit on same node merges into 1 atomic TemplatePatch");

    let HotPatchMsg::TemplatePatch {
        template_key,
        node_path,
        row_patch_words,
        text_replacements,
        ..
    } = &msgs[0]
    else {
        unreachable!("expected TemplatePatch");
    };
    assert_ne!(*template_key, 0);
    assert!(node_path.is_empty());
    assert_eq!(
        text_replacements.as_slice(),
        &[("+1 Increment".to_owned(), "+1 Boost".to_owned())]
    );
    let view = RowPatchView::from_words(row_patch_words).expect("valid RowPatch");
    assert_eq!(view.get_prop(Typography::FONT_SIZE), Some(15.0));
}
