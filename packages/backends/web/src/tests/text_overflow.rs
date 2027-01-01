//! Line clamp + `text-overflow` CSS: one `nowrap` line uses standard `text-overflow` (a token
//! after its `ellipsis` fallback for engines without `<string>` support), wrapping clamps use
//! `-webkit-line-clamp` (ellipsis; tokens fall back to it) or a `lh` height cap for `clip`, and
//! the mode / token inherit from ancestors.

use core::num::NonZeroU16;

use super::*;
use crate::css::text::{write_line_clamp_css, write_text_overflow_css, LineClamp};
use nativeview_tables::tables::{TextOverflow, WhiteSpace};

fn clamp(lines: u16, nowrap: bool, overflow: TextOverflow, token: &str) -> String {
    let lines = NonZeroU16::new(lines).unwrap();
    let form = LineClamp::of(lines, nowrap, overflow, token);
    let mut out = String::from(form.display());
    write_line_clamp_css(lines, form, overflow, token, &mut out);
    out
}

#[test]
fn single_nowrap_line_uses_standard_text_overflow_with_a_string_fallback() {
    assert_eq!(clamp(1, true, TextOverflow::Ellipsis, ""), "display:block;overflow:hidden;text-overflow:ellipsis;");
    assert_eq!(clamp(1, true, TextOverflow::Clip, "x"), "display:block;overflow:hidden;text-overflow:clip;");
    assert_eq!(
        clamp(1, true, TextOverflow::Token, "… more"),
        "display:block;overflow:hidden;text-overflow:ellipsis;text-overflow:\"… more\";"
    );
    // An empty token clips; quotes and markup are escaped inside the CSS string.
    assert_eq!(clamp(1, true, TextOverflow::Token, ""), "display:block;overflow:hidden;text-overflow:clip;");
    let mut out = String::new();
    write_text_overflow_css(TextOverflow::Token, "\"</style>\\", &mut out);
    assert_eq!(out, "text-overflow:ellipsis;text-overflow:\"\\\"</style>\\\\\";");
}

#[test]
fn wrapping_clamps_line_clamp_or_cap_the_height_for_clip() {
    let line_clamp = "display:-webkit-box;-webkit-box-orient:vertical;overflow:hidden;-webkit-line-clamp:3;";
    assert_eq!(clamp(3, false, TextOverflow::Ellipsis, ""), line_clamp);
    // `-webkit-line-clamp` always draws an ellipsis: a token falls back to it.
    assert_eq!(clamp(3, false, TextOverflow::Token, "…more"), line_clamp);
    assert_eq!(clamp(3, false, TextOverflow::Clip, ""), "display:block;overflow:hidden;max-height:3lh;");
    assert_eq!(clamp(2, true, TextOverflow::Token, ""), "display:block;overflow:hidden;max-height:2lh;");
    // One wrapping line is still a line clamp, not `text-overflow`.
    assert_eq!(clamp(1, false, TextOverflow::Ellipsis, ""), line_clamp.replace(":3;", ":1;"));
}

#[cfg(feature = "ssr")]
#[test]
fn ssr_resolves_the_inherited_mode_and_token_at_the_clamped_node() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (parent, text, own) = {
        let mut tx = store.tx();
        let [parent, text, own] = [(); 3].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[parent, own]);
        tx.set_children(parent, &[text]);
        tx.edit::<Typography>(parent)
            .text_overflow(TextOverflow::Token)
            .text_overflow_token(Some(&nativeview_store::TextRes::from("… more")));
        tx.edit::<TextContent>(text).text("inherits the parent's token");
        tx.edit::<Typography>(text).max_lines(NonZeroU16::new(1)).white_space(WhiteSpace::NoWrap);
        tx.edit::<TextContent>(own).text("own clip");
        tx.edit::<Typography>(own)
            .max_lines(NonZeroU16::new(2))
            .text_overflow(TextOverflow::Clip);
        tx.commit_into(&mut changes);
        (parent, text, own)
    };
    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let doc = web.render_ssr_document(&store, &SsrDocumentOptions::default());
    let _ = (parent, text, own);
    assert!(
        doc.contains("display:block;overflow:hidden;text-overflow:ellipsis;text-overflow:\"… more\";"),
        "the clamped child resolves its parent's token: {doc}"
    );
    assert!(doc.contains("text-overflow:ellipsis;text-overflow:\"… more\";"), "{doc}");
    assert!(doc.contains("display:block;overflow:hidden;max-height:2lh;"), "{doc}");
    assert!(!doc.contains("-webkit-line-clamp"), "{doc}");
}
