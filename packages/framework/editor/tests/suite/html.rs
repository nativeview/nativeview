//! What word processors and browsers put on the clipboard, and what comes of it.

use nativeview_crdt::CrdtValue;
use nativeview_crdt::text::{MarkExpand, MarkKind};
use nativeview_editor::{Fragment, FragmentBlock, HtmlBlock, HtmlMark, HtmlRules, RichText};

const BOLD: MarkKind = MarkKind::new(1, MarkExpand::After);
const ITALIC: MarkKind = MarkKind::new(2, MarkExpand::After);
const LINK: MarkKind = MarkKind::new(3, MarkExpand::None);
const STRUCK: MarkKind = MarkKind::new(4, MarkExpand::After);
const LEVEL: u16 = 7;

fn rules() -> HtmlRules {
    HtmlRules::new("p")
        .with_block(HtmlBlock::Heading(1), "h1")
        .with_block(HtmlBlock::Heading(2), "h2")
        .with_block(HtmlBlock::ListItem { numbered: false }, "ul")
        .with_block(HtmlBlock::ListItem { numbered: true }, "ol")
        .with_block(HtmlBlock::Quote, "quote")
        .with_block(HtmlBlock::Code, "code")
        .with_block(HtmlBlock::Divider, "line")
        .with_mark(HtmlMark::Bold, BOLD)
        .with_mark(HtmlMark::Italic, ITALIC)
        .with_mark(HtmlMark::Link, LINK)
        .with_mark(HtmlMark::Strikethrough, STRUCK)
        .with_level(LEVEL)
}

/// Kind, level, and text of every block, formatting written as HTML.
fn show(html: &str) -> Vec<String> {
    let rules = rules();
    let pasted = rules.read(html);
    let blocks = pasted.fragment.blocks.into_iter().map(|block| {
        let level = block
            .attributes
            .get(&LEVEL)
            .map_or("", |level| level)
            .to_owned();
        let kind = block.kind.clone();
        let alone = Fragment {
            blocks: vec![FragmentBlock {
                kind: "p".to_owned(),
                text: block.text,
                ..FragmentBlock::default()
            }],
        };
        let text = rules.write(&alone);
        let text = text.trim_start_matches("<p>").trim_end_matches("</p>");
        format!("{kind}{level}: {text}")
    });
    blocks.collect()
}

fn hidden(html: &str) -> Vec<String> {
    rules().read(html).hidden
}

/// As Word writes it: a page with styles, conditional comments, and lists made of paragraphs.
const WORD: &str = r#"<html xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:w="urn:schemas-microsoft-com:office:word">
<head><meta name=Generator content="Microsoft Word 15"><!--[if gte mso 9]><xml><w:WordDocument><w:View>Normal</w:View></w:WordDocument></xml><![endif]-->
<style><!-- p.MsoNormal {margin:0cm; font-size:12.0pt;} --></style></head>
<body lang=DE style='tab-interval:35.4pt'><!--StartFragment-->

<h1>Agreement<o:p></o:p></h1>

<p class=MsoNormal>This is <b style='mso-bidi-font-weight:normal'>bold
text</b> and <i>italic</i>.<span style='mso-spacerun:yes'>  </span>End<o:p></o:p></p>

<p class=MsoNormal><o:p>&nbsp;</o:p></p>

<p class=MsoListParagraphCxSpFirst style='text-indent:-18.0pt;mso-list:l0 level1 lfo1'><![if !supportLists]><span
style='font-family:Symbol;mso-bidi-font-family:Symbol'><span style='mso-list:Ignore'>·<span
style='font:7.0pt "Times New Roman"'>&nbsp;&nbsp;&nbsp; </span></span></span><![endif]>First<o:p></o:p></p>

<p class=MsoListParagraphCxSpMiddle style='margin-left:72.0pt;mso-list:l0 level2 lfo1'><![if !supportLists]><span
style='font-family:"Courier New"'><span style='mso-list:Ignore'>o<span style='font:7.0pt "Times New Roman"'>&nbsp;&nbsp; </span></span></span><![endif]>Below<o:p></o:p></p>

<p class=MsoListParagraphCxSpLast style='mso-list:l1 level1 lfo2'><![if !supportLists]><span
style='mso-list:Ignore'>1.<span style='font:7.0pt "Times New Roman"'>&nbsp;&nbsp; </span></span><![endif]>Counted<o:p></o:p></p>

<!--EndFragment--></body></html>"#;

#[test]
fn a_text_from_word_keeps_its_structure() {
    assert_eq!(
        show(WORD),
        [
            "h1: Agreement",
            "p: This is <b>bold text</b> and <i>italic</i>. \u{a0}End",
            "p: ",
            "ul: First",
            "ul1: Below",
            "ol: Counted",
        ]
    );
    assert_eq!(hidden(WORD), [""; 0]);
}

/// Google Docs wraps everything into a `<b>` that is not bold.
#[test]
fn a_text_from_google_docs() {
    let html = r#"<meta charset='utf-8'><meta charset="utf-8"><b style="font-weight:normal;" id="docs-internal-guid-1"><h2 dir="ltr" style="line-height:1.38;"><span style="font-size:16pt;font-weight:400;">Title</span></h2><p dir="ltr"><span style="font-weight:400;">Some </span><span style="font-weight:700;">bold</span><span style="font-style:italic"> words</span></p><br /><ul style="margin:0"><li dir="ltr" style="list-style-type:disc" aria-level="1"><p dir="ltr" role="presentation"><span>One</span></p></li><ul><li dir="ltr" aria-level="2"><p dir="ltr"><span>Two</span></p></li></ul></ul></b>"#;
    let blocks = show(html);
    assert_eq!(blocks[0], "h2: Title");
    assert_eq!(blocks[1], "p: Some <b>bold</b><i> words</i>");
    assert_eq!(blocks[blocks.len() - 2..], ["ul: One", "ul1: Two"]);
}

#[test]
fn a_text_from_a_browser() {
    let html = r#"<meta charset='utf-8'><h1 class="x" style="color: rgb(0, 0, 0); font-size: 2em;">A &amp; B</h1><p>One<br>two <a href="https://example.org/?a=1&amp;b=2" style="text-decoration: underline">link</a>,
      <a href="javascript:alert(1)">no link</a> <s>gone</s></p><ol><li>a<ol><li>b</li></ol></li><li>c</li></ol><blockquote><p>Said</p></blockquote><pre>x
  y</pre><hr><table><tr><td>1</td><td><p>2</p></td></tr><tr><td>3<td>4</table>last"#;
    assert_eq!(
        show(html),
        [
            "h1: A &amp; B",
            "p: One<br>two <a href=\"https://example.org/?a=1&amp;b=2\">link</a>, no link <s>gone</s>",
            "ol: a",
            "ol1: b",
            "ol: c",
            "quote: Said",
            "code: x<br> \u{a0}y",
            "line: ",
            "p: 1\t2",
            "p: 3\t4",
            "p: last",
        ]
    );
}

#[test]
fn hidden_text_is_left_out_and_reported() {
    for style in [
        "display:none",
        "DISPLAY : NONE !important",
        "visibility:hidden",
        "font-size:0",
        "font-size:1px",
        "opacity:0",
        "color:transparent",
        "mso-hide:all",
        "background:url(';');display:none",
    ] {
        let html = format!("<p>seen <span style=\"{style}\">not <b>seen</b></span>too</p>");
        assert_eq!(show(&html), ["p: seen too"], "{style}");
        assert_eq!(hidden(&html), ["not", "seen"], "{style}");
    }
    assert_eq!(hidden("<p hidden>x</p>y"), ["x"]);
    // In the color of the ground it stands on.
    for (ground, ink) in [
        ("#FFF", "rgb(255, 255, 255)"),
        ("white", "#ffffff"),
        ("black", "#000"),
    ] {
        let on = |ink: &str| {
            format!(
                "<div style='background-color:{ground}'><p>a <span style='color:{ink}'>b</span>"
            )
        };
        assert_eq!(hidden(&on(ink)), ["b"], "{ground} {ink}");
        assert_eq!(hidden(&on("#777")), [""; 0]);
    }
    assert_eq!(
        hidden("<span style='color:white;mso-themecolor:background1'>x</span>"),
        ["x"]
    );
    let dark = "<p style='background:black;color:white;mso-themecolor:background1'>x</p>";
    assert_eq!(hidden(dark), [""; 0], "white on black can be read");
    // Signs for programs, which no page shows.
    assert_eq!(show("<p>a\u{e0041}\u{200b}\u{feff}b</p>"), ["p: ab"]);
    // Comments and scripts are no text.
    assert_eq!(
        show("<!-- a --><script>b()</script><style>c{}</style><title>d</title>e"),
        ["p: e"]
    );
    for visible in [
        "font-size:0.9em",
        "font-size:80%",
        "opacity:0.5",
        "display:block",
    ] {
        assert_eq!(
            show(&format!("<p style='{visible}'>x")),
            ["p: x"],
            "{visible}"
        );
    }
}

#[test]
fn addresses_that_run_something_are_no_links() {
    for address in [
        "javascript:x",
        " JaVa\nScript:x",
        "data:text/html,x",
        "vbscript:x",
        "file:///x",
        "",
    ] {
        assert_eq!(
            show(&format!("<a href=\"{address}\">x</a>")),
            ["p: x"],
            "{address:?}"
        );
    }
    for address in ["https://a.b/c:d", "mailto:a@b.c", "/a:b", "#a"] {
        assert_eq!(
            show(&format!("<a href=\"{address}\">x</a>")),
            [format!("p: <a href=\"{address}\">x</a>")]
        );
    }
    let link =
        |to: &str| RichText::new("x").with_mark_everywhere(LINK, CrdtValue::Utf8(to.to_owned()));
    let block = |to| FragmentBlock {
        kind: "p".into(),
        text: link(to),
        ..FragmentBlock::default()
    };
    let fragment = Fragment {
        blocks: vec![block("javascript:x"), block("https://\"><b>")],
    };
    assert_eq!(
        rules().write(&fragment),
        "<p>x</p><p><a href=\"https://&quot;&gt;&lt;b&gt;\">x</a></p>"
    );
}

/// What the editor writes, it reads again as it was.
#[test]
fn a_copy_survives_the_clipboard() {
    let html = "<h1>T</h1><p>a <b>b <i>c</i></b><i> d</i></p><ul><li>1<ol><li>2</li><li>3</li></ol></li><li>4</li></ul><ol><li>5</li></ol><pre>x\n  y</pre><p></p><hr><blockquote>q<br>r</blockquote>";
    let rules = rules();
    let read = rules.read(html).fragment;
    assert_eq!(rules.write(&read), html);
    let mut text = RichText::new("abcd");
    text = text.with_mark(0..3, BOLD, CrdtValue::Bool(true)).with_mark(
        2..4,
        ITALIC,
        CrdtValue::Bool(true),
    );
    let crossing = Fragment {
        blocks: vec![FragmentBlock {
            kind: "p".into(),
            text,
            ..FragmentBlock::default()
        }],
    };
    assert_eq!(rules.write(&crossing), "<p><b>ab<i>c</i></b><i>d</i></p>");
}

#[test]
fn nothing_breaks_the_reader() {
    let parts = [
        "<p>",
        "</p>",
        "<li>",
        "<ul>",
        "</ul>",
        "<ol>",
        "</li>",
        "<td>",
        "</td>",
        "<tr>",
        "</tr>",
        "<table>",
        "</table>",
        "<b>",
        "</b>",
        "<span style='display:none'>",
        "</span>",
        "<br>",
        "<hr>",
        "<pre>",
        "</pre>",
        "ä",
        " ",
        "x",
        "&nbsp;",
        "\n",
        "<!--",
        "-->",
        "<",
        "<a href='https://a'>",
        "</a>",
        "<h1>",
        "</h1>",
    ];
    let rules = rules();
    let mut seed = 7u32;
    for _ in 0..3_000 {
        let mut html = String::new();
        for _ in 0..12 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            html.push_str(parts[(seed >> 16) as usize % parts.len()]);
        }
        let read = rules.read(&html).fragment;
        let again = rules.read(&rules.write(&read)).fragment;
        let words = |f: &Fragment| {
            f.blocks
                .iter()
                .flat_map(|b| b.text.as_str().split_whitespace().map(str::to_owned))
                .collect::<String>()
        };
        assert_eq!(words(&read), words(&again), "{html:?}");
    }
}
