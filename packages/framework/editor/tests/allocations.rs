//! What reading a document allocates: nothing for looking at blocks, and for finding them an amount
//! that grows with their number and not faster.

use std::hint::black_box;

use nativeview_editor::{BlockContent, Editor, EditorError, Schema};
use nativeview_sync::{PeerId, RoomId, StateKey, SyncClient};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn document(blocks: usize) -> Result<(SyncClient, Editor), EditorError> {
    let mut client = SyncClient::with_peer_id(RoomId::of("allocations"), PeerId::new(1));
    let schema = Schema::new().with("paragraph", BlockContent::Text);
    let mut editor = Editor::new(StateKey::of("doc"), schema);
    let mut after = None;
    for _ in 0..blocks {
        after = Some(editor.insert_block(&mut client, 0, after, "paragraph", "some words")?);
    }
    Ok((client, editor))
}

#[test]
fn looking_at_blocks_allocates_nothing() {
    let (client, editor) = document(50).expect("document");
    let structure = editor.structure(client.doc());
    let (bytes, allocs) = count_allocs(|| {
        let found = structure.blocks.iter().map(|b| {
            let at = structure.block_of(b.id).expect("found");
            structure.blocks[at].len() + usize::from(b.is_empty())
        });
        black_box(found.sum::<usize>())
    });
    assert_eq!((bytes, allocs), (500, 0));
}

#[test]
fn reading_a_document_allocates_in_proportion_to_its_blocks() {
    let count = |blocks| {
        let (client, editor) = document(blocks).expect("document");
        let (structure, allocs) = count_allocs(|| editor.structure(client.doc()));
        assert_eq!(structure.blocks.len(), blocks);
        allocs
    };
    let (some, more) = (count(50), count(200));
    assert!(
        some > 0 && more < some * 5,
        "{some} for 50 blocks, {more} for 200"
    );
}
