//! End-to-end tests for `SourceChange::AddVariant` through `SharedSources`.

use std::fs;
use std::path::PathBuf;

use crossbeam_channel::{unbounded, Receiver, Sender};
use nativeview_engine::devtools::{
    DevToolsResponse, SourceChange, SourceEdit, SourcePlace, SourceRequest,
};

use super::{SharedSources, Show};
use crate::dev::control::WatchTrigger;

fn mock_watch_loop() -> (Sender<WatchTrigger>, Receiver<Vec<PathBuf>>) {
    let (triggers, incoming) = unbounded();
    let (saved_tx, saved_rx) = unbounded();
    std::thread::spawn(move || {
        while let Ok(WatchTrigger::Show(show)) = incoming.recv() {
            match show {
                Show::Preview { reply, .. } | Show::EndPreview { reply } => {
                    let _ = reply.send(Ok(None));
                }
                Show::Saved { paths, reply, .. } => {
                    let _ = saved_tx.send(paths);
                    let _ = reply.send(Ok(None));
                }
            }
        }
    });
    (triggers, saved_rx)
}

#[test]
fn add_variant_via_source_request_updates_definition_call_site_imports_and_undoes_atomically() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("Cargo.toml"), "[package]\nname = \"app\"\n[workspace]\n").unwrap();
    let card_src = r#"use nativeview_style::TypedStyle;
use nativeview_view::{component, view, View};

#[component]
pub fn Card(title: String) -> impl View {
    let extra = TypedStyle::new().gap(4.0);
    view! { Node(class: "p-4 bg-card", style: extra) { Text(title, class: "text-sm") } }
}
"#;
    let page_src = r#"use crate::card::Card;

fn page() -> impl View {
    Card::new("Plans".into())
}
"#;
    fs::write(dir.path().join("src/card.rs"), card_src).unwrap();
    fs::write(dir.path().join("src/page.rs"), page_src).unwrap();
    let sources = SharedSources::new(&[dir.path().join("src")]);
    let card_p = dir.path().join("src/card.rs").canonicalize().unwrap();
    let page_p = dir.path().join("src/page.rs").canonicalize().unwrap();
    sources
        .lock()
        .adopt_build([(&card_p, &card_src.to_owned()), (&page_p, &page_src.to_owned())]);

    let (triggers, saved_rx) = mock_watch_loop();
    // Pass only the call site (as CLI `--new-variant` / MCP `new_variant` do).
    let edit = SourceEdit {
        place: SourcePlace {
            file: "src/page.rs".into(),
            line: 0,
            col: 0,
            now: Some((4, 5)),
            ..SourcePlace::default()
        },
        change: SourceChange::AddVariant { name: "Compact".into() },
        component: None,
    };
    let DevToolsResponse::Source(answer) = sources.serve(SourceRequest::Edit(edit), &triggers)
    else {
        panic!("expected Source answer");
    };
    assert_eq!(answer.saved.len(), 2, "both card.rs and page.rs saved atomically");
    assert!(answer.can_undo);
    assert!(!answer.shared.is_empty(), "shared TypedStyle reported: {:?}", answer.shared);
    assert_eq!(saved_rx.recv().unwrap().len(), 2);

    let card_after = fs::read_to_string(&card_p).unwrap();
    let page_after = fs::read_to_string(&page_p).unwrap();
    assert!(card_after.contains("pub struct CardRecipe"), "{card_after}");
    assert!(card_after.contains("Compact =>"), "{card_after}");
    assert!(page_after.contains("use crate::card::{Card, CardVariant};"), "{page_after}");
    assert!(page_after.contains(".variant(CardVariant::Compact)"), "{page_after}");

    // Single undo restores both files byte-for-byte!
    let DevToolsResponse::Source(undone) = sources.serve(SourceRequest::Undo, &triggers) else {
        panic!("expected undo answer");
    };
    assert_eq!(undone.saved.len(), 2);
    assert_eq!(fs::read_to_string(&card_p).unwrap(), card_src);
    assert_eq!(fs::read_to_string(&page_p).unwrap(), page_src);
}
