//! What the server sends for a field with formatted text.

use nativeview_abi::ColorRgba;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_text_input::{InputKind, TextInput, TextInputSpan, TextInputSpans};
use nativeview_text_input_web::TextInputWebSystem;

fn render(edit: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId)) -> (String, String) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();
    web.register_table_system(TextInputWebSystem::new());
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    edit(&mut tx, node);
    tx.commit_into(&mut changes);
    web.commit(&store, &changes).expect("commit");
    let page = web.render_ssr(&store);
    (page.html, page.style_css)
}

fn everything() -> TextInputSpans {
    TextInputSpans::from_spans([TextInputSpan::new(0, 17)
        .with_color(ColorRgba::rgba(37, 99, 235, 255))
        .with_background(ColorRgba::rgba(226, 232, 240, 128))
        .with_font_weight(700)
        .italic()
        .underline()
        .strikethrough()
        .monospace()])
}

#[test]
fn a_rich_field_is_one_visible_element_with_escaped_text() {
    let (html, css) = render(|tx, node| {
        tx.edit::<TextInput>(node)
            .rich(true)
            .multiline(true)
            .read_only(true)
            .placeholder("Write")
            .placeholder_color(Some(Rgba::rgb(1, 2, 3)))
            .value("<script>\"&'</script>\n")
            .spans(Some(&everything()));
    });
    assert!(html.contains("data-nv-rich=\"text\""), "{html}");
    assert!(html.contains("aria-multiline=\"true\"") && html.contains("aria-readonly=\"true\""), "{html}");
    assert!(html.contains("data-placeholder=\"Write\""), "{html}");
    assert!(!html.contains("<textarea") && !html.contains("<input"), "{html}");
    assert!(!html.contains("<script>") && html.contains("&lt;script&gt;"), "{html}");
    for style in [
        "color:rgb(37,99,235);",
        "background-color:rgba(226,232,240,0.502);",
        "font-weight:700;",
        "font-style:italic;",
        "font-family:ui-monospace",
        "text-decoration:underline line-through;",
    ] {
        assert!(html.contains(style), "{style}: {html}");
    }
    // Nobody types into it before it listens, and nothing hides the text.
    assert!(!html.contains("contenteditable") && !html.contains("transparent"), "{html}");
    assert!(css.contains("[data-nv-rich]{display:block"), "{css}");
}

#[test]
fn an_empty_rich_field_shows_its_placeholder() {
    let (html, _) = render(|tx, node| {
        tx.edit::<TextInput>(node).rich(true).placeholder("Search");
    });
    assert!(html.contains("data-nv-rich=\"line\"") && html.contains("aria-multiline=\"false\"") && html.contains("data-nv-empty=\"1\""), "{html}");
}

#[test]
fn plain_and_password_fields_stay_controls_and_show_no_spans() {
    for (rich, secure, kind, tag) in [
        (false, false, InputKind::Text, "<input"),
        (true, true, InputKind::Text, "type=\"password\""),
        (true, false, InputKind::Password, "type=\"password\""),
        (true, false, InputKind::Email, "type=\"email\""),
    ] {
        let (html, _) = render(|tx, node| {
            tx.edit::<TextInput>(node)
                .rich(rich)
                .secure(secure)
                .input_kind(kind)
                .value("secret value here")
                .spans(Some(&everything()));
        });
        assert!(html.contains(tag), "{html}");
        assert!(!html.contains("data-nv-rich") && !html.contains("font-weight"), "{html}");
    }
}
