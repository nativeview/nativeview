//! Regression tests ensuring `nativeview` umbrella `markdown` and `docs` features enable
//! `compile` and `highlight-core` on `nativeview-markdown` and `nativeview-docs`.

#[cfg(feature = "markdown")]
#[test]
fn markdown_feature_exposes_compile_and_highlight_surface() {
    use nativeview::markdown::{
        editor, CodeHighlighter, LimnHighlighter, MarkdownInput, MarkdownView,
        StreamingMarkdownHandle, StreamingMarkdownView,
    };

    let _ = core::any::type_name::<MarkdownView>();
    let _ = core::any::type_name::<StreamingMarkdownView>();
    let _ = core::any::type_name::<StreamingMarkdownHandle>();
    let _ = core::any::type_name::<MarkdownInput>();
    let _ = editor::DEFAULT_MAX_HISTORY;

    let lines = LimnHighlighter
        .highlight(Some("rust"), "let x = 1;", &[])
        .expect("LimnHighlighter returns highlighted lines");
    assert_eq!(lines.len(), 1);
    assert!(lines[0].tokens.len() > 1, "highlight-core should tokenize Rust");
}

#[cfg(feature = "docs")]
#[test]
fn docs_feature_exposes_compile_surface() {
    use nativeview::docs::{
        default_component_registry, MarkdownView, StreamingMarkdownHandle, StreamingMarkdownView,
    };

    let _ = core::any::type_name::<MarkdownView>();
    let _ = core::any::type_name::<StreamingMarkdownView>();
    let _ = core::any::type_name::<StreamingMarkdownHandle>();
    let _registry = default_component_registry();
}
