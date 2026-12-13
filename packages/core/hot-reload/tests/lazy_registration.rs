//! Regression test verifying `apply_hot_patch_now` lazily registers untouched core tables before
//! decoding raw `RowPatch` words (runs in its own fresh OS process with zero prior
//! `register_core_tables()` calls).

use nativeview_engine::HotPatchMsg;
use nativeview_hot_reload::{apply_hot_patch_now, AnchorKey, HotPatchIndex};
use nativeview_store::{slot_of, ChangeSet, NodeId, NodeStore, NvTable, Rgba};
use nativeview_tables::tables::Visual;

#[test]
fn apply_hot_patch_registers_untouched_core_tables_before_decoding_row_patch() {
    // In a fresh process that has never called `register_core_tables()` or touched `Visual`,
    // `Visual` must start unregistered so this test cannot pass vacuously.
    assert!(
        slot_of(Visual::KEY).is_none(),
        "Visual must be unregistered before apply_hot_patch_now"
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut index = HotPatchIndex::new();
    let anchor = AnchorKey::new(0x0123_4567_89AB_CDEF);

    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    index.register_anchor(node, anchor);

    // Encode raw `RowPatch` words directly from `Visual::DESC` (as the external `nv dev` CLI does)
    // without calling `Visual::slot()` or `StylePatchExt::bg`.
    let bg_field = Visual::DESC
        .fields
        .iter()
        .find(|f| f.name == "background")
        .expect("Visual::background field descriptor");
    let expected_bg = Rgba::rgb(34, 56, 78);
    let words = vec![
        1u32,                 // table_count
        Visual::KEY.lo(),     // table key lo
        Visual::KEY.hi(),     // table key hi
        1u32,                 // op_count
        u32::from(bg_field.word), // scalar op on background word
        u32::MAX,             // clear_mask (full 32-bit Rgba)
        expected_bg.0, // set_bits
    ];
    assert!(
        slot_of(Visual::KEY).is_none(),
        "encoding raw RowPatch words must not eagerly register Visual"
    );

    let msg = HotPatchMsg::TemplatePatch {
        generation: 1,
        template_key: anchor.raw(),
        node_path: Vec::new(),
        target_test_id: None,
        row_patch_words: words,
        text_updates: Vec::new(),
        text_replacements: Vec::new(),
    };

    {
        let mut tx = store.tx();
        assert!(apply_hot_patch_now(&mut index, &mut tx, &msg));
        tx.commit_into(&mut changes);
    }

    assert!(
        slot_of(Visual::KEY).is_some(),
        "apply_hot_patch_now must register core tables before applying RowPatch"
    );
    assert_eq!(
        store.try_row::<Visual>(node).expect("Visual row applied").background(),
        expected_bg
    );
}
