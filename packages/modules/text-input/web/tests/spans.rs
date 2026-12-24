//! Rich-span SSR legibility, deduplicated stylesheet rules, `NodeStore`-derived backdrop CSS,
//! monospace metric alignment, password suppression, and XSS escaping tests for
//! `nativeview-text-input-web`.

use nativeview_abi::ColorRgba;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Typography, Visual};
use nativeview_text_input::{InputKind, TextInput, TextInputSpan, TextInputSpans, TextInputSpansView};
use nativeview_text_input_web::{
    needs_shared_monospace_metrics, render_spans_backdrop_html, write_backdrop_node_css,
    TextInputWebSystem,
};

fn new_web_with_text_input() -> WebBackend {
    let mut web = WebBackend::new();
    web.register_table_system(TextInputWebSystem::new());
    web
}

#[test]
fn spans_ssr_attrs_inline_css_password_suppression_and_xss_escaping() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = new_web_with_text_input();

    let mut spans = TextInputSpans::new();
    spans.push(
        TextInputSpan::new(0, 17)
            .with_color(ColorRgba::rgba(37, 99, 235, 255))
            .with_background(ColorRgba::rgba(226, 232, 240, 128))
            .with_font_weight(700)
            .italic()
            .underline()
            .strikethrough()
            .monospace(),
    );

    let xss_text = "<script>\"&'</script>\n";
    let (spanned, spanned_default_ink, spanned_mono) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let b2 = tx.create();
        let b3 = tx.create();
        let c = tx.create();
        let d = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b, b2, b3, c, d]);

        tx.edit::<TextInput>(a).value("plain");

        tx.edit::<Layout>(b)
            .padding_left(Length::points(12.0))
            .padding_top(Length::points(8.0));
        tx.edit::<Visual>(b)
            .background(Rgba::rgb(248, 250, 252))
            .border_width(1.0)
            .border_radius(6.0);
        tx.edit::<Typography>(b)
            .color(Rgba::rgb(15, 23, 42))
            .font_size(14.0)
            .font_family(Some(&nativeview_store::TextRes::from("Inter, sans-serif")));
        tx.edit::<TextInput>(b)
            .multiline(true)
            .value(xss_text)
            .spans(Some(&spans));

        // Spanned input without explicit Typography::color -> must fall back to `CanvasText` (never `auto`).
        tx.edit::<TextInput>(b2)
            .value("fallback caret")
            .spans(Some(&spans));

        // Spanned input already using a monospace family -> no forced font-family override needed.
        tx.edit::<Typography>(b3)
            .font_family(Some(&nativeview_store::TextRes::from("\"JetBrains Mono\", ui-monospace, monospace")));
        tx.edit::<TextInput>(b3)
            .multiline(true)
            .value("fn main() {}")
            .spans(Some(&spans));

        tx.edit::<TextInput>(c)
            .secure(true)
            .value("secret")
            .spans(Some(&spans));

        tx.edit::<TextInput>(d)
            .input_kind(InputKind::Password)
            .value("secret2")
            .spans(Some(&spans));

        tx.commit_into(&mut changes);
        (b, b2, b3)
    };

    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);

    // Exactly THREE non-password spanned nodes get `data-nv-spans="1"`.
    assert_eq!(ssr.html.matches("data-nv-spans=\"1\"").count(), 3, "{}", ssr.html);
    // SSR must NEVER emit `color:transparent` or `-webkit-text-fill-color:transparent` inline on
    // `<input>`/`<textarea>` (text stays 100% legible before live backdrop hydration).
    assert!(
        !ssr.html.contains("color:transparent"),
        "SSR HTML must never hide text via inline color:transparent: {}",
        ssr.html
    );
    assert!(
        !ssr.html.contains("data-nv-spans-live"),
        "SSR HTML must not activate live-only transparent ink attribute: {}",
        ssr.html
    );
    assert!(ssr.html.contains("--nv-tis-caret:rgb(15,23,42);"), "{}", ssr.html);
    assert!(
        ssr.html.contains("--nv-tis-caret:CanvasText;"),
        "unresolved ink must fall back to CanvasText, never auto: {}",
        ssr.html
    );
    assert!(!ssr.html.contains("caret-color:auto"), "{}", ssr.html);
    assert!(ssr.html.contains("anchor-name:--nv-tis-"), "{}", ssr.html);
    // Deduplicated stylesheet rules carry the live-only transparent-ink rule and anchor positioning.
    assert!(ssr.style_css.contains("[data-nv-spans-live=\"1\"]"), "{}", ssr.style_css);
    assert!(
        ssr.style_css.contains("caret-color:var(--nv-tis-caret,CanvasText)!important"),
        "{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains(":where(:has(>[data-nv-spans-live=\"1\"])){position:relative}"),
        "{}",
        ssr.style_css
    );
    assert!(ssr.style_css.contains("@supports (anchor-name:--nv-a)"), "{}", ssr.style_css);

    // Password inputs MUST never get span styling or inline span CSS.
    assert_eq!(ssr.html.matches("type=\"password\"").count(), 2, "{}", ssr.html);
    assert_eq!(
        ssr.html.matches("--nv-tis-caret:").count(),
        3,
        "only non-password spanned inputs may emit span caret custom property: {}",
        ssr.html
    );

    // Verify backdrop CSS derives background, padding, border, radius, typography, and anchor from NodeStore.
    let mut words = Vec::new();
    assert!(spans.write_words(&mut words));
    let view = TextInputSpansView::decode(&words).expect("valid spans");
    let mut backdrop_css = String::new();
    write_backdrop_node_css(&store, spanned, view, &mut backdrop_css);
    assert!(backdrop_css.contains("background:#f8fafc;"), "{backdrop_css}");
    assert!(backdrop_css.contains("border-width:1px;"), "{backdrop_css}");
    assert!(backdrop_css.contains("border-radius:6px;"), "{backdrop_css}");
    assert!(backdrop_css.contains("padding-left:12px;"), "{backdrop_css}");
    assert!(backdrop_css.contains("padding-top:8px;"), "{backdrop_css}");
    assert!(backdrop_css.contains("font-size:14px;"), "{backdrop_css}");
    assert!(backdrop_css.contains("font-family:Inter, sans-serif;"), "{backdrop_css}");
    assert!(backdrop_css.contains("position-anchor:--nv-tis-"), "{backdrop_css}");
    assert!(
        needs_shared_monospace_metrics(&store, spanned, view),
        "proportional input with monospace span must enable shared monospace metric alignment"
    );
    assert!(
        !needs_shared_monospace_metrics(&store, spanned_mono, view),
        "input already styled with a monospace family must keep its own monospace face"
    );

    // Verify backdrop HTML escapes `<script>`, `"`, `&`, `'`, clamps safely, and adds trailing ZWSP for `\n`.
    let mut html = String::new();
    render_spans_backdrop_html(xss_text, view, true, &mut html);
    assert!(!html.contains("<script>"), "XSS tag must be escaped: {html}");
    assert!(html.contains("&lt;script&gt;"), "{html}");
    assert!(html.contains("\"&amp;'"), "{html}");
    assert!(html.contains("color:rgb(37,99,235);"), "{html}");
    assert!(html.contains("background-color:rgba(226,232,240,0.502);border-radius:3px;"), "{html}");
    assert!(html.contains("font-weight:700;"), "{html}");
    assert!(html.contains("font-style:italic;"), "{html}");
    assert!(html.contains("ui-monospace"), "{html}");
    assert!(html.contains("text-decoration:underline line-through;"), "{html}");
    assert!(html.ends_with("&#8203;"), "trailing newline must append ZWSP sentinel: {html}");

    // Clearing spans reverts cleanly back to plain native `<textarea>` / `<input>`.
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(spanned).spans(None);
        tx.edit::<TextInput>(spanned_default_ink).spans(None);
        tx.edit::<TextInput>(spanned_mono).spans(None);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    let cleared = web.render_ssr(&store);
    assert!(!cleared.html.contains("data-nv-spans"), "{}", cleared.html);
    assert!(!cleared.html.contains("--nv-tis-caret"), "{}", cleared.html);
}

#[test]
fn spans_backdrop_mirrors_padding_phys_with_rtl_and_percent_lengths() {
    use nativeview_tables::tables::Direction;
    use nativeview_text_input_web::SPANS_STYLESHEET_RULES;

    // `--nv-rtl` now inherits (`inherits:true`) from HTML `dir` boundaries and CSS-only `direction`
    // ancestors; the backdrop must NOT override inherited `--nv-rtl` with `:dir(rtl)`.
    assert!(
        !SPANS_STYLESHEET_RULES.contains(":dir(rtl)"),
        "backdrop stylesheet must inherit --nv-rtl instead of overriding with :dir(rtl)"
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut spans = TextInputSpans::new();
    spans.push(TextInputSpan::new(0, 4).with_color(ColorRgba::rgba(37, 99, 235, 255)));

    let (inh_rtl, exp_rtl, phys_pct) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b, c]);

        // 1. Inherited direction + logical inline-start 16px + physical left notch 59px.
        tx.edit::<Layout>(a)
            .padding_left(Length::points(16.0))
            .padding_right(Length::points(4.0))
            .padding_inline_logical(true)
            .padding_phys_left(59.0);
        tx.edit::<TextInput>(a).value("test").spans(Some(&spans));

        // 2. Explicit RTL + logical inline-start 16px + physical left notch 59px.
        tx.edit::<Layout>(b)
            .direction(Direction::Rtl)
            .padding_left(Length::points(16.0))
            .padding_right(Length::points(0.0))
            .padding_inline_logical(true)
            .padding_phys_left(59.0);
        tx.edit::<TextInput>(b).value("test").spans(Some(&spans));

        // 3. Physical percentage + physical left notch 59px -> calc(10% + 59px).
        tx.edit::<Layout>(c)
            .padding_left(Length::percent(10.0))
            .padding_right(Length::points(8.0))
            .padding_phys_left(59.0);
        tx.edit::<TextInput>(c).value("test").spans(Some(&spans));

        tx.commit_into(&mut changes);
        (a, b, c)
    };

    let mut words = Vec::new();
    assert!(spans.write_words(&mut words));
    let view = TextInputSpansView::decode(&words).expect("valid spans");

    let mut css = String::new();
    write_backdrop_node_css(&store, inh_rtl, view, &mut css);
    assert!(
        css.contains("padding-left:calc(75px - 12px * var(--nv-rtl,0));"),
        "inherited logical backdrop left mismatch: {css}"
    );
    assert!(
        css.contains("padding-right:calc(4px + 12px * var(--nv-rtl,0));"),
        "inherited logical backdrop right mismatch: {css}"
    );

    css.clear();
    write_backdrop_node_css(&store, exp_rtl, view, &mut css);
    assert!(css.contains("direction:rtl;--nv-rtl:1;"), "{css}");
    assert!(css.contains("padding-left:59px;"), "{css}");
    assert!(css.contains("padding-right:16px;"), "{css}");

    css.clear();
    write_backdrop_node_css(&store, phys_pct, view, &mut css);
    assert!(css.contains("padding-left:calc(10% + 59px);"), "{css}");
    assert!(css.contains("padding-right:8px;"), "{css}");
}

#[test]
fn spans_backdrop_snaps_sub_millipixel_padding_phys_like_input_css() {
    use nativeview_backend_web::write_store_node_css;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut spans = TextInputSpans::new();
    spans.push(TextInputSpan::new(0, 4).with_color(ColorRgba::rgba(37, 99, 235, 255)));

    let (sub_px, nan_neg) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);

        // Sub-millipixel physical insets (< 0.0005) must snap to 0.0 so input and backdrop both
        // emit logical `padding-inline-start`/`padding-inline-end` instead of `calc(...)`.
        tx.edit::<Layout>(a)
            .padding_left(Length::points(16.0))
            .padding_right(Length::points(4.0))
            .padding_inline_logical(true)
            .padding_phys_left(0.0004)
            .padding_phys_right(0.0001);
        tx.edit::<TextInput>(a).value("test").spans(Some(&spans));

        tx.edit::<Layout>(b)
            .padding_left(Length::points(12.0))
            .padding_right(Length::points(6.0))
            .padding_inline_logical(true)
            .padding_phys_left(f32::NAN)
            .padding_phys_right(-3.0);
        tx.edit::<TextInput>(b).value("test").spans(Some(&spans));

        tx.commit_into(&mut changes);
        (a, b)
    };

    let mut words = Vec::new();
    assert!(spans.write_words(&mut words));
    let view = TextInputSpansView::decode(&words).expect("valid spans");

    for node in [sub_px, nan_neg] {
        let mut input_css = String::new();
        write_store_node_css(&store, node, false, &mut input_css);
        let mut backdrop_css = String::new();
        write_backdrop_node_css(&store, node, view, &mut backdrop_css);

        assert!(
            input_css.contains("padding-inline-start:") && input_css.contains("padding-inline-end:"),
            "input CSS should emit logical inline padding: {input_css}"
        );
        assert!(
            backdrop_css.contains("padding-inline-start:")
                && backdrop_css.contains("padding-inline-end:"),
            "backdrop CSS must snap sub-millipixel padding_phys_* and match input logical form: {backdrop_css}"
        );
        assert!(
            !backdrop_css.contains("var(--nv-rtl"),
            "backdrop CSS must not enter write_directional_padding_css for snapped 0.0 insets: {backdrop_css}"
        );
    }
}
