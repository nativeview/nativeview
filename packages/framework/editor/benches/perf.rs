//! What reading a document costs, and one keystroke in it: every command reads the whole structure.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native_bench {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_editor::{BlockContent, Edit, Editor, EditorError, Position, Schema};
    use nativeview_sync::{PeerId, RoomId, StateKey, SyncClient};

    /// Blocks, and how many of them have a replaced word.
    const DOCUMENTS: [(usize, usize); 5] = [
        (300, 0),
        (300, 100),
        (2_000, 0),
        (2_000, 500),
        (3_000, 0),
    ];

    /// A document where the first `rewrites` blocks have a replaced word, and as many again a
    /// suggested one.
    fn document(count: usize, rewrites: usize) -> Result<(SyncClient, Editor), EditorError> {
        let mut client = SyncClient::with_peer_id(RoomId::of("bench"), PeerId::new(1));
        let schema = Schema::new().with("paragraph", BlockContent::Text);
        let mut editor = Editor::new(StateKey::of("bench.doc"), schema);
        let line = "a line of text with some words. ".repeat(6);
        let mut last = editor.insert_block(&mut client, 0, None, "paragraph", &line)?;
        for _ in 1..count {
            last = editor.insert_block(&mut client, 0, Some(last), "paragraph", &line)?;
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

    fn reading_and_typing(c: &mut Criterion) {
        for (count, rewrites) in DOCUMENTS {
            let (mut client, mut editor) = document(count, rewrites).expect("document");
            let name = format!("editor_{count}_blocks_{rewrites}_rewrites");
            c.bench_function(&format!("{name}_cold_read"), |b| {
                b.iter(|| black_box(nativeview_editor::Structure::read(client.doc(), StateKey::of("bench.doc"))));
            });
            c.bench_function(&format!("{name}_read"), |b| {
                b.iter(|| black_box(editor.structure(client.doc())));
            });
            let blocks = editor.structure(client.doc()).blocks;
            let block = blocks[count / 2].id;
            c.bench_function(&format!("{name}_type"), |b| {
                b.iter(|| {
                    let at = Position::new(block, 5);
                    let typed = editor.insert_text(&mut client, 0, at, "x", true);
                    typed.expect("typed")
                });
            });
            if rewrites > 0 {
                let rewritten_block = blocks[0].id;
                c.bench_function(&format!("{name}_type_rewritten"), |b| {
                    b.iter(|| {
                        let at = Position::new(rewritten_block, 10);
                        let typed = editor.insert_text(&mut client, 0, at, "x", true);
                        typed.expect("typed")
                    });
                });
            }
        }
    }

    fn undoing(c: &mut Criterion) {
        let (mut client, mut editor) = document(300, 0).expect("document");
        let block = editor.structure(client.doc()).blocks[150].id;
        let at = Position::new(block, 5);
        let typed = editor.insert_text(&mut client, 0, at, "x", false);
        typed.expect("typed");
        c.bench_function("editor_undo_and_redo_one_key", |b| {
            b.iter(|| {
                editor.undo(&mut client, 0).expect("undone");
                editor.redo(&mut client, 0).expect("redone")
            });
        });
    }

    criterion_group! {
        name = benches;
        config = Criterion::default().sample_size(20);
        targets = reading_and_typing, undoing
    }
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native_bench::benches);
