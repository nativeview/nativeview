//! BiDi text shaping, grapheme-safe cursor hit-testing, and IME cursor rect tests over `NodeStore`.

use nve_tables::tables::{InputKind, Interaction, Layout, TextInput, Typography};
use nve_engine::{is_focusable_self, is_text_entry_node, StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore};

use crate::SkiaBackend;

#[test]
fn captures_text_keys_non_text_input_is_text_entry_but_not_skia_text_input() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        nve_abi::SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );

    let mut tx = store.tx();
    let custom_editor = tx.create();
    let real_input = tx.create();
    let hidden_input = tx.create();
    tx.set_children(NodeId::ROOT, &[custom_editor, real_input, hidden_input]);
    tx.edit::<Layout>(custom_editor)
        .width(Length::points(200.0))
        .height(Length::points(40.0));
    tx.edit::<Interaction>(custom_editor)
        .captures_text_keys(true);
    tx.edit::<TextInput>(real_input)
        .input_kind(InputKind::Text)
        .value("abc");
    tx.edit::<TextInput>(hidden_input)
        .input_kind(InputKind::Hidden)
        .value("secret");
    tx.commit_into(&mut changes);

    backend.commit(&store, &changes).unwrap();

    // Non-TextInput with `captures_text_keys(true)` participates in text-entry / focusability
    // queries without being hijacked by Skia's `TextInput` editor.
    assert!(is_text_entry_node(&store, custom_editor));
    assert!(is_focusable_self(&store, custom_editor));
    assert!(!backend.is_text_input(&store, custom_editor));
    assert_eq!(backend.text_input_value(&store, custom_editor), None);
    assert_eq!(backend.cursor_index_at_x(&store, custom_editor, 10.0), None);
    backend.set_focused_node(&store, Some(custom_editor));
    assert_eq!(backend.focused_node(), Some(custom_editor));
    assert_eq!(backend.ime_cursor_rect(&store), None);

    // Real non-hidden TextInput remains handled by Skia's editor; hidden TextInput does not.
    assert!(is_text_entry_node(&store, real_input));
    assert!(backend.is_text_input(&store, real_input));
    assert!(!is_text_entry_node(&store, hidden_input));
    assert!(!backend.is_text_input(&store, hidden_input));
}

#[test]
fn text_input_bidi_caret_selection_and_ime_cursor_rect() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        nve_abi::SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );

    let mut tx = store.tx();
    let input = tx.create();
    tx.set_children(NodeId::ROOT, &[input]);
    tx.edit::<Layout>(input)
        .width(Length::points(260.0))
        .height(Length::points(36.0))
        .padding_left(Length::points(8.0));
    tx.edit::<TextInput>(input).value("Hello مرحبا 🌍");
    tx.edit::<Typography>(input).font_size(16.0);
    tx.commit_into(&mut changes);

    backend.commit(&store, &changes).unwrap();
    backend.set_focused_node(&store, Some(input));
    assert_eq!(backend.focused_node(), Some(input));
    assert!(backend.is_text_input(&store, input));

    let caret_start = backend.cursor_index_at_x(&store, input, 0.0).unwrap();
    assert_eq!(caret_start, 0);

    let val = backend.text_input_value(&store, input).unwrap();
    let rects = backend.selection_rects_for_range(&store, input, 0, val.len());
    assert!(!rects.is_empty());

    backend.set_ime_preedit(&store, Some("かな".into()), Some((0, 6)));
    let ime_rect = backend.ime_cursor_rect(&store).unwrap();
    assert!(ime_rect.width >= 1.0 && ime_rect.height > 0.0);
}
