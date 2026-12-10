//! Live Markdown span highlighting for the editor `TextInput`.

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_markdown::{MarkdownInput, MarkdownInputMode, highlight_markdown_spans};
use nativeview_store::{FlatResource, ResourceId};
use nativeview_tables::TestIdExt;
use nativeview_text_input::{
    TextInput as TextInputTable, TextInputEventBufExt, TextInputSpans, TextInputSpansView,
};
use nativeview_ui::{AppBrand, Appearance, Theme, ThemeConfig, ThemeProvider};
use nativeview_view::ReactiveSurface;

#[test]
fn highlight_markdown_spans_covers_blocks_inline_utf8_and_wire_decode_parity() {
    let doc = concat!(
        "# 🚀 Heading مرحبا\n",
        "> Quote with **bold**, *italic*, ~~strike~~, `code`, [docs](https://nv.org), and @alice!\n",
        "- [x] Done with email@example.com and @bob_2\n",
        "1. Ordered *item* **here**\n",
        "```rust\n",
        "let x = \"你好\";\n",
        "```\n",
    );

    let spans = highlight_markdown_spans(doc, &Theme::DARK);
    assert!(!spans.is_empty());

    let mut prev_end = 0u32;
    let mut slices: Vec<&str> = Vec::new();
    for (idx, sp) in spans.as_slice().iter().enumerate() {
        assert!(sp.start_byte < sp.end_byte, "empty span at {idx}");
        assert!(idx == 0 || sp.start_byte >= prev_end);
        let s = sp.start_byte as usize;
        let e = sp.end_byte as usize;
        assert!(doc.is_char_boundary(s));
        assert!(doc.is_char_boundary(e));
        slices.push(&doc[s..e]);
        prev_end = sp.end_byte;
    }

    assert!(slices.contains(&"#"));
    assert!(slices.contains(&"🚀 Heading مرحبا"));
    assert!(slices.contains(&">"));
    assert!(slices.contains(&"**bold**"));
    assert!(slices.contains(&"*italic*"));
    assert!(slices.contains(&"~~strike~~"));
    assert!(slices.contains(&"`code`"));
    assert!(slices.contains(&"[docs]"));
    assert!(slices.contains(&"(https://nv.org)"));
    assert!(slices.contains(&"@alice"));
    assert!(slices.contains(&"[x]"));
    assert!(slices.contains(&"@bob_2"));
    assert!(slices.contains(&"1."));
    assert!(slices.contains(&"```rust"));
    assert!(slices.contains(&"let x = \"你好\";"));
    assert!(slices.contains(&"```"));
    assert!(!slices.iter().any(|s| s.contains("@example")));

    let mut words = Vec::new();
    assert!(spans.write_words(&mut words));
    let view = TextInputSpansView::decode(&words).expect("valid wire decode");
    assert_eq!(view.len(), spans.len());
    let decoded: Vec<_> = view.iter().collect();
    assert_eq!(decoded.as_slice(), spans.as_slice());
}

#[test]
fn markdown_input_wires_live_reactive_spans_into_text_input_node() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
        ThemeProvider::new().theme(theme).children(
            MarkdownInput::new()
                .initial_value("# Title\n\nHello **world** and `code`".to_owned())
                .initial_mode(MarkdownInputMode::Write)
                .id_prefix("live".to_owned()),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("frame 1");

    let ta_id = surface
        .store()
        .get_by_test_id("live-textarea")
        .expect("textarea");
    let row = surface
        .store()
        .try_row::<TextInputTable>(ta_id)
        .expect("text input row");
    assert_ne!(row.spans(), ResourceId::NONE);
    let view1 = surface
        .store()
        .resource::<TextInputSpans>(row.spans())
        .expect("spans resource");
    assert!(view1.len() >= 4);
    let hash1 = view1.content_hash();

    let mut change_ev = EventBatchBuf::with_capacity(1, 32);
    change_ev.push_text_change(
        SurfaceId::ROOT,
        ta_id,
        TimestampUs(10),
        "Plain unstyled text",
    );
    surface.dispatch_events(change_ev.as_validated());
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("frame 2");
    let row2 = surface
        .store()
        .try_row::<TextInputTable>(ta_id)
        .expect("row2");
    assert_eq!(row2.spans(), ResourceId::NONE);

    let mut change_ev2 = EventBatchBuf::with_capacity(1, 64);
    change_ev2.push_text_change(SurfaceId::ROOT, ta_id, TimestampUs(20), "Hi @alice ~~old~~");
    surface.dispatch_events(change_ev2.as_validated());
    surface
        .commit_to(FrameId(3), &mut backend)
        .expect("frame 3");
    let row3 = surface
        .store()
        .try_row::<TextInputTable>(ta_id)
        .expect("row3");
    let view3 = surface
        .store()
        .resource::<TextInputSpans>(row3.spans())
        .expect("updated spans");
    assert_eq!(view3.len(), 2);
    assert_ne!(view3.content_hash(), hash1);
}

#[test]
fn highlight_markdown_spans_is_linear_on_pathological_unclosed_delimiters() {
    use std::time::Instant;

    let mut pathological = String::new();
    for _ in 0..15_000 {
        pathological.push_str("*a ");
    }
    pathological.push('\n');
    for _ in 0..10_000 {
        pathological.push_str("**a ");
    }
    pathological.push('\n');
    for _ in 0..10_000 {
        pathological.push_str("~~a ");
    }
    pathological.push('\n');
    for k in 1..=220 {
        for _ in 0..k {
            pathological.push('`');
        }
        pathological.push('x');
    }

    let start = Instant::now();
    let spans = highlight_markdown_spans(&pathological, &Theme::DARK);
    let elapsed = start.elapsed();
    assert!(spans.is_empty());
    assert!(elapsed.as_secs_f64() < 1.0);

    let mixed = "** not-open **real** and ~~ not-open ~~gone~~ and `a` ``b``";
    let mixed_spans = highlight_markdown_spans(mixed, &Theme::DARK);
    let slices: Vec<&str> = mixed_spans
        .as_slice()
        .iter()
        .map(|s| &mixed[s.start_byte as usize..s.end_byte as usize])
        .collect();
    assert_eq!(slices, vec!["**real**", "~~gone~~", "`a`", "``b``"]);
}
