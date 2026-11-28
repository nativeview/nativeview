//! Dioxus RSX rich-text authoring tests covering inline formatting elements (`b`, `strong`, `i`,
//! `em`, `u`, `s`, `code`, `small`, `sup`, `sub`, `br`, `a`) and reactive signal interpolation
//! inside `text {}`.

use nve_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nve_dioxus::prelude::*;
use nve_store::NodeId;
use nve_tables::tables::{
    DebugId, FontStyle, Link, TextContent, TextDecoration, Typography, VerticalAlign,
};

#[test]
fn dioxus_rich_text_inline_elements_apply_semantic_defaults_and_inline_flags() {
    #[component]
    fn RichTextApp() -> Element {
        let mut count = use_signal(|| 7u32);
        rsx! {
            view {
                pressable {
                    test_id: "bump",
                    onpress: move |_| count += 1,
                    text { "Bump" }
                }
                text {
                    test_id: "rich-para",
                    "Count: "
                    "{count}"
                    " "
                    b { "bold" }
                    strong { "strong" }
                    i { "ital" }
                    em { "em" }
                    u { "under" }
                    s { "strike" }
                    code { "fn()" }
                    small { "tiny" }
                    sup { "2" }
                    sub { "0" }
                    br {}
                    a { href: "/docs", "docs" }
                }
            }
        }
    }

    let mut surface = DioxusSurface::new(SurfaceId::ROOT, RichTextApp);
    let _ = surface.reconcile(FrameId(1));

    let find_by_test_id = |store: &nve_store::NodeStore, target: &str| -> NodeId {
        let mut stack = vec![NodeId::ROOT];
        while let Some(id) = stack.pop() {
            if id != NodeId::ROOT
                && let Some(dbg) = store.try_row::<DebugId>(id)
                && dbg.test_id() == target
            {
                return id;
            }
            stack.extend_from_slice(store.children(id));
        }
        panic!("missing test_id={target}");
    };

    let para = find_by_test_id(surface.store(), "rich-para");
    let bump = find_by_test_id(surface.store(), "bump");
    assert!(
        surface.store().is_inline_context_root(para),
        "text {{ ... }} must establish an inline formatting context"
    );

    let mut stack: Vec<NodeId> = surface.store().children(para).to_vec();
    assert!(stack.len() >= 10, "expected inline children inside text {{}}");

    let mut saw_bold = false;
    let mut saw_italic = false;
    let mut saw_underline = false;
    let mut saw_strike = false;
    let mut saw_mono = false;
    let mut saw_sup = false;
    let mut saw_sub = false;
    let mut saw_br = false;
    let mut saw_link = false;

    while let Some(cid) = stack.pop() {
        assert!(
            surface.store().is_inline(cid),
            "descendant {cid:?} inside text {{}} must carry INLINE flag"
        );
        stack.extend_from_slice(surface.store().children(cid));
        if let Some(t) = surface.store().try_row::<Typography>(cid) {
            if t.font_weight() >= 700 {
                saw_bold = true;
            }
            if t.font_style() == FontStyle::Italic {
                saw_italic = true;
            }
            if t.text_decoration().contains(TextDecoration::UNDERLINE) {
                saw_underline = true;
            }
            if t.text_decoration().contains(TextDecoration::LINE_THROUGH) {
                saw_strike = true;
            }
            if t.font_family() == "monospace" {
                saw_mono = true;
            }
            if t.vertical_align() == VerticalAlign::Super {
                saw_sup = true;
            }
            if t.vertical_align() == VerticalAlign::Sub {
                saw_sub = true;
            }
        }
        if let Some(tc) = surface.store().try_row::<TextContent>(cid)
            && tc.text() == "\n"
        {
            saw_br = true;
        }
        if let Some(link) = surface.store().try_row::<Link>(cid)
            && link.href() == "/docs"
        {
            saw_link = true;
        }
    }

    assert!(saw_bold, "b/strong must set font_weight=700");
    assert!(saw_italic, "i/em must set FontStyle::Italic");
    assert!(saw_underline, "u must set TextDecoration::UNDERLINE");
    assert!(saw_strike, "s must set TextDecoration::LINE_THROUGH");
    assert!(saw_mono, "code must set font_family=monospace");
    assert!(saw_sup, "sup must set VerticalAlign::Super");
    assert!(saw_sub, "sub must set VerticalAlign::Sub");
    assert!(saw_br, "br must emit newline TextContent");
    assert!(saw_link, "inline a must keep Link href=/docs");

    // Verify reactive signal update mutates the interpolated inline leaf cleanly.
    let mut buf = EventBatchBuf::new();
    buf.push_press(SurfaceId::ROOT, bump, TimestampUs(1), 5.0, 5.0);
    let validated = buf.as_validated();
    assert!(surface.dispatch_events(validated));
    let _ = surface.reconcile(FrameId(2));

    let combined_prefix: String = surface
        .store()
        .children(para)
        .iter()
        .take(3)
        .filter_map(|&c| surface.store().try_row::<TextContent>(c).map(|t| t.text()))
        .collect();
    assert_eq!(combined_prefix, "Count: 8 ");
}
