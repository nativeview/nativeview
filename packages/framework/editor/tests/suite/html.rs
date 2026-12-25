//! What word processors and browsers put on the clipboard, and what comes of it.

use nativeview_crdt::CrdtValue;
use nativeview_crdt::text::{MarkExpand, MarkKind};
use nativeview_editor::{Fragment, FragmentBlock, HtmlBlock, HtmlMark, HtmlRules, RichText};

const BOLD: MarkKind = MarkKind::new(1, MarkExpand::After);
const ITALIC: MarkKind = MarkKind::new(2, MarkExpand::After);
const LINK: MarkKind = MarkKind::new(3, MarkExpand::None);
const STRUCK: MarkKind = MarkKind::new(4, MarkExpand::After);
const LEVEL: u16 = 7;
const MARKER: u16 = 8;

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
        .with_marker(MARKER)
}

/// Kind, level, own marker, and text of every block, formatting written as HTML.
fn show(html: &str) -> Vec<String> {
    show_with(&rules(), html)
}

fn show_with(rules: &HtmlRules, html: &str) -> Vec<String> {
    let pasted = rules.read(html);
    let blocks = pasted.fragment.blocks.into_iter().map(|block| {
        let level = block
            .attributes
            .get(&LEVEL)
            .map_or("", |level| level)
            .to_owned();
        let kind = block.kind.clone();
        let marker = block.attributes.get(&MARKER);
        let marker = marker.map_or(String::new(), |marker| format!(" [{marker}]"));
        let alone = Fragment {
            blocks: vec![FragmentBlock {
                kind: "p".to_owned(),
                text: block.text,
                ..FragmentBlock::default()
            }],
        };
        let text = rules.write(&alone);
        let text = text.trim_start_matches("<p>").trim_end_matches("</p>");
        let text = text.replace("<span style=\"white-space:pre\">\t</span>", "\t");
        format!("{kind}{level}{marker}: {text}")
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
fn a_block_of_code_is_not_formatted_as_code() {
    let rules = rules().with_mark(HtmlMark::Code, MarkKind::new(6, MarkExpand::None));
    let read = rules.read("<pre><code class=x>a\n  b</code></pre><p>c <code>d</code></p>");
    let written = "<pre>a\n  b</pre><p>c <code>d</code></p>";
    assert_eq!(rules.write(&read.fragment), written);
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
        "#_ftn1",
        "",
    ] {
        assert_eq!(
            show(&format!("<a href=\"{address}\">x</a>")),
            ["p: x"],
            "{address:?}"
        );
    }
    for address in ["https://a.b/c:d", "mailto:a@b.c", "/a:b"] {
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

/// Two footnotes as Word writes them: their text stands behind what was copied.
const NOTES: &str = r##"<body><!--StartFragment-->
<p class=MsoNormal>Paid<a style='mso-footnote-id:ftn1' href="#_ftn1" name="_ftnref1" title=""><span
class=MsoFootnoteReference><span style='mso-special-character:footnote'><![if !supportFootnotes]><span
class=MsoFootnoteReference><span style='font-size:12.0pt'>[1]</span></span><![endif]></span></span></a> twice.<o:p></o:p></p>
<!--EndFragment-->
<div style='mso-element:footnote-list'><![if !supportFootnotes]><br clear=all>
<hr align=left size=1 width="33%">
<![endif]>
<div style='mso-element:footnote' id=ftn1>
<p class=MsoFootnoteText><a style='mso-footnote-id:ftn1' href="#_ftnref1" name="_ftn1" title=""><span
class=MsoFootnoteReference><span style='mso-special-character:footnote'><![if !supportFootnotes]><span
class=MsoFootnoteReference>[1]</span><![endif]></span></span></a> By <i>check</i>.<o:p></o:p></p>
</div></div></body>"##;

#[test]
fn footnotes_come_along() {
    let blocks = ["p: Paid[1] twice.", "line: ", "p: [1] By <i>check</i>."];
    assert_eq!(show(NOTES), blocks);
    // LibreOffice raises a plain number, which must not become part of the word before it.
    let html = r##"<p>Paid<a class="sdfootnoteanc" href="#sdfootnote1sym"><sup>1</sup></a></p>"##;
    assert_eq!(show(html), ["p: Paid¹"]);
}

#[test]
fn numbers_that_counting_does_not_give_are_kept() {
    let item = |marker: &str, text: &str| {
        format!(
            "<p style='mso-list:l0 level1 lfo1'><![if !supportLists]><span style='mso-list:Ignore'>{marker}<span style='font:7.0pt \"Times New Roman\"'>&nbsp; </span></span><![endif]>{text}</p>"
        )
    };
    let html = item("1.", "one")
        + &item("2.", "two")
        + &item("a)", "sub")
        + &item("7.", "seven")
        + &item("8.", "eight")
        + "<p>between</p>"
        + &item("9.", "nine")
        + &item("§ 2", "two")
        + &item("1.", "anew");
    let with_marker = [
        "ol: one",
        "ol: two",
        "ol [a)]: sub",
        "ol [7.]: seven",
        "ol: eight",
        "p: between",
        "ol [9.]: nine",
        "ol [§ 2]: two",
        "ol [1.]: anew",
    ];
    assert_eq!(show(&html), with_marker);
    // The way to HTML and back.
    let rules = rules();
    let read = rules.read(&html).fragment;
    assert_eq!(rules.read(&rules.write(&read)).fragment, read);

    // An application without the attribute has them as text.
    let plain = HtmlRules::new("p").with_block(HtmlBlock::ListItem { numbered: true }, "ol");
    let without = [
        "ol: one",
        "ol: two",
        "p: a) sub",
        "p: 7. seven",
        "p: 8. eight",
        "p: between",
        "p: 9. nine",
        "p: § 2 two",
        "ol: anew",
    ];
    assert_eq!(show_with(&plain, &html), without);
    // One without lists has all of them as text.
    let html = "<ul><li>a<ol start=4><li><b>b</b></li></ol></li></ul>";
    let read = HtmlRules::new("p")
        .with_mark(HtmlMark::Bold, BOLD)
        .read(html)
        .fragment;
    assert_eq!(read.blocks[0].text.as_str(), "• a");
    assert_eq!(
        read.blocks[1].text,
        RichText::new("4. b").with_mark(3..4, BOLD, CrdtValue::Bool(true))
    );
}

#[test]
fn lists_of_pages_count_as_they_say() {
    let html = "<ol start=3><li>c<li value=7>g<li>h</ol><ol type=A><li>x</li></ol><ol style='list-style-type:lower-roman'><li>i<ol><li>1</ol><li>ii</ol><ul style='list-style:none'><li>bare</ul>";
    let blocks = [
        "ol [3.]: c",
        "ol [7.]: g",
        "ol: h",
        "ol [A.]: x",
        "ol [i.]: i",
        "ol1: 1",
        "ol [ii.]: ii",
        "p: bare",
    ];
    assert_eq!(show(html), blocks);
    // Only the first paragraph of an item is the item.
    let html = "<ol><li><p>a</p><p>more</p></li><li><p>b</p></li></ol>";
    assert_eq!(show(html), ["ol: a", "p: more", "ol [2.]: b"]);
}

#[test]
fn a_numbered_heading_has_its_number_in_its_text() {
    let html = "<h2 style='mso-list:l0 level2 lfo1'><![if !supportLists]><span style='mso-list:Ignore'>1.2<span style='font:7.0pt \"Times New Roman\"'>&nbsp;&nbsp; </span></span><![endif]>Price</h2><p class=MsoTitle>Offer</p>";
    assert_eq!(show(html), ["h2: 1.2 Price", "h1: Offer"]);
}

#[test]
fn the_columns_of_a_table_stay_below_each_other() {
    let html = "<table><tr><td rowspan=2>a<td colspan=2>b<td>c<tr><td>d<td><p><o:p>&nbsp;</o:p></p><td>e<tr><td><ol><li>f<li>g</ol></table>";
    assert_eq!(show(html), ["p: a\tb\t\tc", "p: \td\t\te", "p: 1. f 2. g"]);
}

#[test]
fn small_numbers_and_signs_keep_their_meaning() {
    let html = "<p>10<sup>-3</sup> m<sup>2</sup>, H<sub>2</sub>O, 1<sup>st</sup>, x<span style='vertical-align:super'>2</span></p>";
    assert_eq!(show(html), ["p: 10⁻³ m², H₂O, 1st, x²"]);
    const RAISED: MarkKind = MarkKind::new(9, MarkExpand::None);
    let rules = rules().with_mark(HtmlMark::Superscript, RAISED);
    let read = rules.read("m<sup>2</sup>").fragment;
    assert_eq!(rules.write(&read), "<p>m<sup>2</sup></p>");

    // Word turns "-->" into a letter of a font of signs.
    let sign = |font: &str, letter: &str| {
        format!(
            "<p>a <span style='font-family:{font};mso-char-type:symbol;mso-symbol-font-family:{font}'><span style='mso-char-type:symbol;mso-symbol-font-family:{font}'>{letter}</span></span> b</p>"
        )
    };
    assert_eq!(show(&sign("Wingdings", "à")), ["p: a → b"]);
    assert_eq!(show(&sign("Symbol", "£")), ["p: a ≤ b"]);
    assert_eq!(show(&sign("Symbol", "\u{f061}")), ["p: a α b"]);
    assert_eq!(show(&sign("Arial", "à")), ["p: a à b"]);
    assert_eq!(
        show("<p style='font-family:Symbol'>plain</p>"),
        ["p: plain"]
    );
    // A tab is written as spaces.
    let tab = "<p>Name:<span style='mso-tab-count:2'>&nbsp;&nbsp;&nbsp; </span>Ann</p>";
    assert_eq!(show(tab), ["p: Name:\t\tAnn"]);
}

#[test]
fn what_cannot_be_shown_stays_as_text() {
    let html = "<p>a <img src=x alt='A  chart'> b <img src=x> <img src=x alt='🙂'><img width=1 height=1 alt=no></p><p><input type=checkbox checked>done <input type=checkbox>open</p>";
    assert_eq!(show(html), ["p: a [A chart] b 🙂", "p: ☑ done ☐ open"]);
    assert_eq!(rules().read(html).pictures, 2);
    // Struck text without a way to strike it would count.
    let html = "<p>costs <del>10</del> 20</p>";
    assert_eq!(
        show_with(&HtmlRules::new("p"), html),
        ["p: costs ~~10~~ 20"]
    );
    assert_eq!(show("<textarea>typed</textarea>"), ["p: typed"]);
}

fn markdown(html: &str) -> String {
    let rules = rules();
    rules.write_markdown(&rules.read(html).fragment)
}

#[test]
fn a_copy_as_markdown() {
    let html = "<h1>T<br>t</h1><p>a <b>b <i>c</i></b><i> d</i> <s>e</s><b>f</b>g</p><ul><li>1<ol><li>2<br>two</li><li>3</li></ol></li><li>4</li></ul><ol start=5><li>5</li></ol><ol><li>x</ol><ol type=a><li>y</ol><pre>x\n ```\n  y</pre><p></p><hr><blockquote>q<br>r</blockquote><p><a href='https://a/b c'><b>l</b></a>!<a href='https://a'>m</a></p>";
    let expected = "\
# T t

a **b <i>c</i>**<i> d</i> ~~e~~**f**g

- 1
  1. 2\\
     two
  2. 3
- 4
5) 5
1. x

a. y

````
x
 ```
  y
````

---

> q\\
> r

[**l**](<https://a/b%20c>)\\![m](<https://a>)";
    assert_eq!(markdown(html), expected);
}

#[test]
fn an_empty_item_stays_an_item_in_markdown() {
    let html = "<ul><li>a<ul><li></ul><li></ul>";
    assert_eq!(markdown(html), "- a\n  - &nbsp;\n- &nbsp;");
    // An empty paragraph parts two lists.
    let html = "<ol><li>a</ol><p></p><ol><li>b</ol>";
    assert_eq!(markdown(html), "1. a\n1) b");
}

#[test]
fn letters_are_no_signs_of_markdown() {
    for (text, expected) in [
        ("1. a", "1\\. a"),
        ("12) a", "12\\) a"),
        ("v1. a", "v1. a"),
        ("# a #", "\\# a \\#"),
        ("a#b", "a#b"),
        ("- a - b", "\\- a - b"),
        ("&gt; a", "\\> a"),
        ("*a* _b_ `c` ~d~", "\\*a\\* \\_b\\_ \\`c\\` \\~d\\~"),
        ("[a](b) &lt;i&gt; a\\b", "\\[a\\](b) \\<i> a\\\\b"),
        ("&amp;amp; a &amp; b", "\\&amp; a & b"),
        ("a<br>- b", "a\\\n\\- b"),
        ("&nbsp;", ""),
    ] {
        assert_eq!(markdown(&format!("<p>{text}</p>")), expected, "{text}");
    }
    // Signs only where they are read as such.
    for (html, expected) in [
        ("a<b>:b</b>", "a<b>:b</b>"),
        ("a <b>:b:</b> c", "a **:b:** c"),
        ("<b>b </b>c", "**b** c"),
        ("<b>a</b><i>b</i>", "**a**<i>b</i>"),
        ("<b> </b>", ""),
        ("x<b>b</b>y", "x**b**y"),
    ] {
        assert_eq!(markdown(&format!("<p>{html}</p>")), expected, "{html}");
    }
}

#[test]
fn a_copy_as_plain_text() {
    let rules = rules();
    let text = |html: &str| rules.write_text(&rules.read(html).fragment);
    let html = "<h1>T</h1><ul><li>a<ol><li>b<li>c</ol></ul><ol type=a><li>d</ol><p>e<b>f</b></p>";
    assert_eq!(text(html), "T\n• a\n    1. b\n    2. c\na. d\nef");
    assert_eq!(text("<ul><li>only</ul>"), "only");
}

/// What the editor writes, it reads again as it was.
#[test]
fn a_copy_survives_the_clipboard() {
    let html = "<h1>T</h1><p>a <b>b <i>c</i></b><i> d</i></p><p>x<span style=\"white-space:pre\">\t</span>y</p><ul><li>1<ol><li>2</li><li>3</li></ol></li><li>4</li></ul><ol><li>5</li></ol><pre>x\n  y</pre><p></p><hr><blockquote>q<br>r</blockquote>";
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
