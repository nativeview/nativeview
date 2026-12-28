//! Integration tests for pluggable [`CodeHighlighter`] propagation across `DocsSiteConfig` /
//! `DocsShell`, `CodeBlockView`, `<CodeGroup>`, `LiveDemoView`, `ApiSignatureView`, `MarkdownView`,
//! and `StreamingMarkdownView` (including O(1)-per-block call-count verification).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_docs::{
    CodeHighlighter, CustomPageRegistry, DocsAppState, DocsHostServices, DocsNavSection, DocsRoute,
    DocsShell, DocsSiteConfig, DocsStateHandle, DocsViewport, MarkdownCallbacks, MarkdownView,
    PlaygroundMeta, PlaygroundRegistry, StreamingMarkdownHandle, StreamingMarkdownView,
    create_docs_surface_with_pages, create_docs_surface_with_state, syntax_color,
};
use nativeview_docs::render::DocsArticle;
use nativeview_docs::render::code_block::CodeBlockView;
use nativeview_mdx::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiMember, ApiMemberKind, CodeBlock, CompileOptions,
    HighlightTokenRef, HighlightedCode, MdxTokenKind, SiteSource, StreamOptions, compile_site,
    highlight_lines_from_tokens,
};
use nativeview_reactive::provide_context;
use nativeview_store::NodeStore;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{TextContent, Typography};
use nativeview_ui::{Appearance, Skin, ThemeConfig, ThemeProvider};
use nativeview_view::{AnyView, ReactiveSurface, Text};

struct CountingTokenHighlighter {
    target_lang: &'static str,
    kind: MdxTokenKind,
    calls: Arc<AtomicUsize>,
}

impl CodeHighlighter for CountingTokenHighlighter {
    fn highlight(
        &self,
        lang_tag: Option<&str>,
        code: &str,
        highlight_lines: &[usize],
    ) -> Option<HighlightedCode> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        if lang_tag != Some(self.target_lang) {
            return None;
        }
        Some(highlight_lines_from_tokens(code, highlight_lines, |emit| {
            emit(HighlightTokenRef {
                kind: self.kind,
                text: code,
                start: 0,
                end: code.len(),
            });
        }))
    }
}

fn press_node(surface: &mut ReactiveSurface, id: NodeId) {
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_press(SurfaceId::ROOT, id, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(batch.as_validated());
}

fn has_colored_text(store: &NodeStore, needle: &str, expected_color: nativeview_abi::ColorRgba) -> bool {
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if let Some(txt) = store.try_row::<TextContent>(id).map(|t| t.text())
            && txt.contains(needle)
            && store.try_row::<Typography>(id).map(|t| t.color()) == Some(expected_color.into())
        {
            return true;
        }
        stack.extend_from_slice(store.children(id));
    }
    false
}

fn sample_api_index() -> ApiIndex {
    ApiIndex::new(
        vec![ApiCrate {
            name: "nativeview-demo".into(),
            lib_name: "nativeview_demo".into(),
            version: "0.1.0-rc.1".into(),
            summary: "Demo crate.".into(),
            docs: "Demo docs.".into(),
            published: true,
        }],
        vec![ApiItem {
            crate_idx: 0,
            language: nativeview_mdx::ApiLanguage::Rust,
            kind: ApiItemKind::Struct,
            name: "DemoHandle".into(),
            module_path: String::new(),
            signature: "pub struct DemoHandle".into(),
            summary: "Demo handle.".into(),
            docs: "Demo docs.".into(),
            source_file: "packages/demo/src/lib.rs".into(),
            source_line: 1,
            members: vec![ApiMember {
                kind: ApiMemberKind::Method,
                name: "ping".into(),
                signature: "pub fn ping(&self) -> bool".into(),
                summary: "Pings handle.".into(),
                docs: "Returns true.".into(),
                examples: Vec::new(),
            }],
        }],
    )
}


mod nesting_and_shadowing;
mod propagation;
