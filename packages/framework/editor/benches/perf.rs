//! What a command costs in a document of 300 blocks: every one reads the whole structure.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native_bench {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_editor::{BlockContent, Edit, Editor, EditorError, Position, Schema};
    use nativeview_sync::{PeerId, RoomId, StateKey, SyncClient};

    const BLOCKS: usize = 300;

    /// A document where the first `rewrites` blocks have a replaced word, and as many again a
    /// suggested one.
    fn document(rewrites: usize) -> Result<(SyncClient, Editor), EditorError> {
        let mut client = SyncClient::with_peer_id(RoomId::of("bench"), PeerId::new(1));
        let schema = Schema::new().with("paragraph", BlockContent::Text);
        let mut editor = Editor::new(StateKey::of("bench.doc"), schema);
        let line = "a line of text with some words. ".repeat(6);
        let mut after = None;
        for _ in 0..BLOCKS {
            after = Some(editor.insert_block(&mut client, 0, after, "paragraph", &line)?);
        }
        let blocks = editor.structure(client.doc()).blocks;
        for (ix, block) in blocks.iter().enumerate().take(2 * rewrites) {
            let (from, to) = (Position::new(block.id, 2), Position::new(block.id, 6));
            let passage = editor.passage(client.doc(), from, to)?;
            if ix < rewrites {
                editor.rewrite(&mut client, 0, &passage, "word")?;
            } else {
                let text = "word".into();
                editor.suggest(&mut client, 0, &[Edit::Rewrite { passage, text }])?;
            }
        }
        Ok((client, editor))
    }

    fn structure(c: &mut Criterion) {
        for rewrites in [0, 100] {
            let (client, editor) = document(rewrites).expect("document");
            c.bench_function(
                &format!("editor_structure_{BLOCKS}_blocks_{rewrites}_rewrites"),
                |b| {
                    b.iter(|| black_box(editor.structure(client.doc())));
                },
            );
        }
    }

    fn typing(c: &mut Criterion) {
        let (mut client, mut editor) = document(0).expect("document");
        let block = editor.structure(client.doc()).blocks[BLOCKS / 2].id;
        c.bench_function("editor_type_and_undo_one_key", |b| {
            b.iter(|| {
                let at = Position::new(block, 5);
                editor
                    .insert_text(&mut client, 0, at, "x", false)
                    .expect("typed");
                editor.undo(&mut client, 0).expect("undone")
            });
        });
    }

    criterion_group! {
        name = benches;
        config = Criterion::default().sample_size(20);
        targets = structure, typing
    }
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native_bench::benches);
