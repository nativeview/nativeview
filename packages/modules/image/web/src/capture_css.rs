//! Pure CSS cascade assembly, source-viewport media-query freezing, XML-safe CDATA `<style>`
//! serialization, and XHTML capture sanitization shared by [`crate::capture`].

/// DOM attribute set transiently on excluded elements during Web capture passes and restored
/// immediately afterward via [`crate::capture::ExclusionRestoreGuard`].
pub const DATA_CAPTURE_EXCLUDE_ATTR: &str = "data-nv-capture-exclude";
/// DOM attribute marking the single dedicated root wrapper inside a serialized capture document.
pub const DATA_CAPTURE_ROOT_ATTR: &str = "data-nv-capture-root";

#[inline]
fn is_inactive_screen_media_clause(clause: &str) -> bool {
    let trimmed = clause.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut toks = trimmed.split_whitespace();
    let t0 = toks.next().unwrap_or("");
    let t1 = toks.next();
    let t2 = toks.next();
    // `print`/`speech` media types never match screen captures; exact unconditional `"not all"`
    // never matches (while `"not all and (...)"` IS negated as `not (all and (...))` per MQ4 and
    // must NOT be statically rejected).
    t0.eq_ignore_ascii_case("print")
        || t0.eq_ignore_ascii_case("speech")
        || (t0.eq_ignore_ascii_case("only")
            && t1.is_some_and(|s| s.eq_ignore_ascii_case("print") || s.eq_ignore_ascii_case("speech")))
        || (t0.eq_ignore_ascii_case("not")
            && t1.is_some_and(|s| s.eq_ignore_ascii_case("all"))
            && t2.is_none())
}

/// Returns `true` when every comma-separated media query in `media_text` is statically inactive
/// for screen capture (e.g. `print`, `only print`, `speech`, or exact unconditional `not all`).
#[must_use]
pub fn is_inactive_screen_media(media_text: &str) -> bool {
    let trimmed = media_text.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
        return false;
    }
    trimmed.split(',').all(is_inactive_screen_media_clause)
}

fn skip_css_string(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn skip_css_comment(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 2;
    while i + 1 < bytes.len() {
        if bytes[i] == b'*' && bytes[i + 1] == b'/' {
            return i + 2;
        }
        i += 1;
    }
    bytes.len()
}

fn find_matching_brace(bytes: &[u8], open_brace: usize) -> usize {
    let mut depth = 0usize;
    let mut i = open_brace;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = skip_css_string(bytes, i),
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => i = skip_css_comment(bytes, i),
            b'{' => { depth += 1; i += 1; }
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    bytes.len()
}

fn starts_with_media_at_rule(bytes: &[u8], i: usize) -> bool {
    let Some(slice) = bytes.get(i..i + 6) else { return false; };
    if !slice.eq_ignore_ascii_case(b"@media") {
        return false;
    }
    bytes.get(i + 6).is_some_and(|&b| b.is_ascii_whitespace() || b == b'(' || b == b'{')
}

fn freeze_css_media_into(css: &str, matches_media: &mut impl FnMut(&str) -> bool, out: &mut String) {
    let bytes = css.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => {
                let end = skip_css_string(bytes, i);
                out.push_str(&css[i..end]);
                i = end;
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                let end = skip_css_comment(bytes, i);
                out.push_str(&css[i..end]);
                i = end;
            }
            b'@' if starts_with_media_at_rule(bytes, i) => {
                let mut scan = i + 6;
                let mut open_brace = None;
                while scan < bytes.len() {
                    match bytes[scan] {
                        b'"' | b'\'' => scan = skip_css_string(bytes, scan),
                        b'/' if scan + 1 < bytes.len() && bytes[scan + 1] == b'*' => {
                            scan = skip_css_comment(bytes, scan);
                        }
                        b'{' => { open_brace = Some(scan); break; }
                        b';' => { scan += 1; break; }
                        _ => scan += 1,
                    }
                }
                if let Some(open) = open_brace {
                    let close = find_matching_brace(bytes, open);
                    let query = css[i + 6..open].trim();
                    let body = &css[open + 1..close];
                    let active = query.is_empty()
                        || query.eq_ignore_ascii_case("all")
                        || (!is_inactive_screen_media(query) && matches_media(query));
                    if active {
                        freeze_css_media_into(body, matches_media, out);
                    }
                    i = (close + 1).min(bytes.len());
                } else {
                    i = scan;
                }
            }
            _ => {
                let ch = css[i..].chars().next().unwrap_or('\0');
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
}

/// Evaluates nested `@media` blocks in `css` against `matches_media` (the source viewport),
/// unwrapping matching blocks so they apply unconditionally inside narrower SVG capture viewports
/// and dropping non-matching blocks.
#[must_use]
pub fn freeze_css_media(css: &str, mut matches_media: impl FnMut(&str) -> bool) -> String {
    let mut out = String::with_capacity(css.len());
    freeze_css_media_into(css, &mut matches_media, &mut out);
    out
}

/// Evaluates a stylesheet's `media_text` and any nested `@media` rules against the source
/// viewport `matches_media`, returning the matching CSS unwrapped (or `None` when inactive/empty).
#[must_use]
pub fn freeze_sheet_for_viewport(
    media_text: &str,
    css: &str,
    mut matches_media: impl FnMut(&str) -> bool,
) -> Option<String> {
    if css.trim().is_empty() {
        return None;
    }
    let media = media_text.trim();
    if !media.is_empty()
        && !media.eq_ignore_ascii_case("all")
        && (is_inactive_screen_media(media) || !matches_media(media))
    {
        return None;
    }
    let frozen = freeze_css_media(css, &mut matches_media);
    (!frozen.trim().is_empty()).then_some(frozen)
}

/// Concatenates stylesheet rule blocks in exact CSS cascade order: document `styleSheets`
/// first, followed by constructable `adoptedStyleSheets`.
#[must_use]
pub fn assemble_cascade_css<'a>(
    document_sheets: impl IntoIterator<Item = &'a str>,
    adopted_sheets: impl IntoIterator<Item = &'a str>,
) -> String {
    let mut out = String::new();
    for chunk in document_sheets.into_iter().chain(adopted_sheets) {
        if !chunk.is_empty() {
            out.push_str(chunk);
            if !chunk.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    out
}

/// Concatenates `(media_text, css)` sheets in cascade order (document sheets before
/// `adoptedStyleSheets`), evaluating both sheet-level `media_text` and nested `@media` rules
/// against the source viewport `matches_media` and emitting matching rules unconditionally.
#[must_use]
pub fn assemble_cascade_sheets<'a>(
    document_sheets: impl IntoIterator<Item = (&'a str, &'a str)>,
    adopted_sheets: impl IntoIterator<Item = (&'a str, &'a str)>,
    mut matches_media: impl FnMut(&str) -> bool,
) -> String {
    let mut out = String::new();
    for (media, css) in document_sheets.into_iter().chain(adopted_sheets) {
        if let Some(frozen) = freeze_sheet_for_viewport(media, css, &mut matches_media) {
            out.push_str(&frozen);
            if !frozen.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    out
}

#[inline]
fn canonical_neg_scroll(v: f32) -> f32 {
    if !v.is_finite() || v == 0.0 { 0.0 } else { -v }
}

/// Builds capture-root CSS applying padding, inherited typography/color, optional viewport
/// scroll translation (canonicalizing `-0.0` to `0.0`), and active document/adopted CSS rules
/// (omitting `background` so `CaptureOptions::background` is painted once on the canvas).
#[must_use]
pub fn build_capture_root_css(
    pad: f32,
    inherited_css: &str,
    scroll_x: f32,
    scroll_y: f32,
    document_styles: &str,
) -> String {
    let (tx, ty) = (canonical_neg_scroll(scroll_x), canonical_neg_scroll(scroll_y));
    let scroll_css = if tx != 0.0 || ty != 0.0 {
        format!("[{DATA_CAPTURE_ROOT_ATTR}=\"1\"]>*{{transform:translate({tx}px,{ty}px);}}")
    } else {
        String::new()
    };
    format!(
        "{document_styles}[{DATA_CAPTURE_ROOT_ATTR}=\"1\"]{{box-sizing:border-box;width:100%;height:100%;padding:{pad}px;{inherited_css}}}{scroll_css}"
    )
}

#[inline]
fn strip_ascii_prefix<'a>(haystack: &'a str, prefix: &str) -> Option<&'a str> {
    haystack
        .get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &haystack[prefix.len()..])
}

/// Strips `<script>`, redundant `<style>`, and `<link rel="...stylesheet...">` tags from
/// serialized XHTML so captured markup cannot execute scripts or re-apply ordinary `<style>` /
/// `<link>` rules AFTER `adoptedStyleSheets` in the cascade. XML comments and CDATA sections are
/// copied verbatim, opening tags end at the first unquoted `>`, self-closing `<script />` drops
/// only itself, and closing tags may carry whitespace (`</script >`). Unterminated excluded
/// elements are dropped through the end of the input.
#[must_use]
pub fn strip_capture_excluded_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(rel) = input[cursor..].find('<') {
        let pos = cursor + rel;
        out.push_str(&input[cursor..pos]);
        let rest = &input[pos..];
        if let Some(len) = verbatim_section_len(rest) {
            out.push_str(&input[pos..pos + len]);
            cursor = pos + len;
        } else if let Some(len) = excluded_element_len(rest) {
            cursor = pos + len;
        } else {
            out.push('<');
            cursor = pos + 1;
        }
    }
    out.push_str(&input[cursor..]);
    out
}

/// Length of an XML comment (`<!-- ... -->`) or CDATA section (`<![CDATA[ ... ]]>`) at the start
/// of `rest`, running to the end of the input when unterminated.
fn verbatim_section_len(rest: &str) -> Option<usize> {
    let (open_len, close) = if rest.starts_with("<!--") {
        (4, "-->")
    } else if strip_ascii_prefix(rest, "<![cdata[").is_some() {
        (9, "]]>")
    } else {
        return None;
    };
    let body = &rest[open_len..];
    Some(body.find(close).map_or(rest.len(), |end| open_len + end + close.len()))
}

fn is_tag_name_boundary(b: u8) -> bool {
    b.is_ascii_whitespace() || b == b'>' || b == b'/'
}

fn starts_with_tag(rest: &str, tag: &str) -> bool {
    rest.strip_prefix('<')
        .and_then(|r| strip_ascii_prefix(r, tag))
        .is_some_and(|r| r.bytes().next().is_none_or(is_tag_name_boundary))
}

/// `(length, self_closing)` of the opening tag at `rest[0] == b'<'`, ending at the first `>`
/// outside a quoted attribute value.
fn opening_tag_end(rest: &[u8]) -> Option<(usize, bool)> {
    let mut quote = None;
    for (i, &b) in rest.iter().enumerate().skip(1) {
        match (quote, b) {
            (Some(q), _) if b == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(b),
            (None, b'>') => return Some((i + 1, rest[i - 1] == b'/')),
            (None, _) => {}
        }
    }
    None
}

/// End offset just past the first `</tag\s*>` at or after `from`.
fn closing_tag_end(rest: &str, from: usize, tag: &str) -> Option<usize> {
    let mut search = from;
    while let Some(rel) = rest[search..].find("</") {
        let start = search + rel;
        if let Some(tail) = strip_ascii_prefix(&rest[start + 2..], tag) {
            let ws = tail.bytes().take_while(u8::is_ascii_whitespace).count();
            if tail.as_bytes().get(ws) == Some(&b'>') {
                return Some(start + 2 + tag.len() + ws + 1);
            }
        }
        search = start + 2;
    }
    None
}

/// Byte length of an excluded `<script>` / `<style>` element or stylesheet `<link>` starting at
/// `rest`, or `None` when the markup there is kept.
fn excluded_element_len(rest: &str) -> Option<usize> {
    let tag = ["script", "style", "link"].into_iter().find(|t| starts_with_tag(rest, t))?;
    let (open_len, self_closing) = opening_tag_end(rest.as_bytes()).unwrap_or((rest.len(), true));
    if tag == "link" {
        return link_has_stylesheet_rel(&rest[..open_len]).then_some(open_len);
    }
    if self_closing {
        return Some(open_len);
    }
    Some(closing_tag_end(rest, open_len, tag).unwrap_or(rest.len()))
}

fn link_has_stylesheet_rel(tag: &str) -> bool {
    let bytes = tag.as_bytes();
    let mut i = 5usize;
    while i + 3 < bytes.len() {
        if bytes[i..i + 3].eq_ignore_ascii_case(b"rel") && bytes[i - 1].is_ascii_whitespace() {
            let mut j = i + 3;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() { j += 1; }
            if j < bytes.len() && bytes[j] == b'=' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() { j += 1; }
                if j >= bytes.len() { return false; }
                let val = if bytes[j] == b'"' || bytes[j] == b'\'' {
                    let q = bytes[j];
                    let start = j + 1;
                    let end = tag[start..].find(q as char).map_or(bytes.len(), |k| start + k);
                    &tag[start..end]
                } else {
                    let start = j;
                    let end = tag[start..]
                        .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
                        .map_or(bytes.len(), |k| start + k);
                    &tag[start..end]
                };
                if val.split_whitespace().any(|tok| tok.eq_ignore_ascii_case("stylesheet")) {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

/// Builds a self-contained SVG `<foreignObject>` document wrapping sanitized XHTML markup inside
/// a single dedicated `[data-nv-capture-root="1"]` container so capture-root padding, scroll
/// offset, and inherited typography apply exactly once, with `<style>` wrapped in XML-safe CDATA.
///
/// Excluded subtrees use both `[data-nv-capture-exclude="1"]` + descendant `*` rules with
/// `visibility:hidden !important;opacity:0 !important;` so even an explicitly `visibility:visible`
/// descendant cannot paint while the excluded subtree preserves its layout footprint.
#[must_use]
pub fn build_foreign_object_svg(
    width: u32,
    height: u32,
    serialized_xhtml: &str,
    css_rules: &str,
) -> String {
    let (w, h) = (width.max(1), height.max(1));
    let safe_xhtml = strip_capture_excluded_tags(serialized_xhtml);
    let safe_css = css_rules.replace("]]>", "]]]]><![CDATA[>");
    let exclude_rule = format!(
        "[{DATA_CAPTURE_EXCLUDE_ATTR}=\"1\"],[{DATA_CAPTURE_EXCLUDE_ATTR}=\"1\"] *{{visibility:hidden !important;opacity:0 !important;}}"
    );
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\
         <foreignObject width=\"100%\" height=\"100%\">\
         <div xmlns=\"http://www.w3.org/1999/xhtml\" {DATA_CAPTURE_ROOT_ATTR}=\"1\">\
         <style><![CDATA[{exclude_rule}{safe_css}]]></style>\
         {safe_xhtml}\
         </div></foreignObject></svg>"
    )
}

#[cfg(test)]
mod tests {
    use nativeview_image::decode_base64;

    use super::*;
    use crate::capture::svg_to_origin_clean_data_url;

    #[test]
    fn web_foreign_object_preserves_cascade_xml_cdata_and_canonical_scroll() {
        let cascade = assemble_cascade_css(
            [".nv-card{border-radius:12px;&>.title{color:var(--nv-fg);}}@media (width < 600px){.nv-card{background:url(a?x=1&y=2);}}"],
            ["@layer nv-base{:root{--nv-fg:#0f172a;}}.x::after{content:\"</style>]]>\";}"],
        );
        let doc_pos = cascade.find(".nv-card{").expect("doc rule");
        let adopted_pos = cascade.find("@layer nv-base").expect("adopted palette");
        assert!(doc_pos < adopted_pos, "document sheets must precede adoptedStyleSheets");

        let root_css = build_capture_root_css(8.0, "color:rgb(15,23,42);font-size:14px;", 0.0, 24.0, &cascade);
        assert!(!root_css.contains("background:rgba") && root_css.contains("transform:translate(0px,-24px)"));
        assert!(!root_css.contains("-0px"), "signed zero must canonicalize: {root_css}");
        let neg_zero_y = build_capture_root_css(0.0, "", 12.0, -0.0, "");
        assert!(neg_zero_y.contains("transform:translate(-12px,0px)") && !neg_zero_y.contains("-0px"));

        let svg = build_foreign_object_svg(
            320, 180,
            "<div class=\"nv-card\">Hello</div><script>alert(1)</script><p>Safe</p>",
            &root_css,
        );
        assert!(!svg.contains("alert(1)") && svg.contains(DATA_CAPTURE_EXCLUDE_ATTR));
        assert!(svg.contains(DATA_CAPTURE_ROOT_ATTR) && svg.contains("Safe"));
        let style_start = svg.find("<style><![CDATA[").expect("cdata open");
        let style_end = svg.rfind("]]></style>").expect("cdata close");
        let style_inner = &svg[style_start + "<style>".len()..style_end + "]]>".len()];
        assert!(style_inner.contains("&>.title") && style_inner.contains("(width < 600px)"));
        assert!(style_inner.contains("</style>") && style_inner.contains("]]]]><![CDATA[>"));
        assert_eq!(style_inner.matches("<![CDATA[").count(), style_inner.matches("]]>").count());

        let url = svg_to_origin_clean_data_url(&svg);
        let b64 = url.strip_prefix("data:image/svg+xml;base64,").expect("prefix");
        let decoded = String::from_utf8(decode_base64(b64).expect("decode svg b64")).expect("utf8");
        assert_eq!(decoded, svg);
        assert!(decoded.contains("@layer nv-base{:root{--nv-fg:#0f172a;}}"));
    }

    #[test]
    fn freezes_sheet_and_nested_media_for_narrow_subtree_and_hides_visible_excluded_descendants() {
        // Exact unconditional `"not all"` is inactive, whereas `"not all and (color)"` (MQ4
        // `not (all and (color))`) must NOT be statically rejected by the shortcut.
        assert!(is_inactive_screen_media("not all"));
        assert!(is_inactive_screen_media("print"));
        assert!(!is_inactive_screen_media("not all and (color)"));
        assert!(!is_inactive_screen_media("not print"));

        // Source viewport is wide (1280px): `(min-width: 600px)` matches, `(max-width: 400px)` does not.
        let wide_viewport = |q: &str| {
            q.contains("min-width: 600px") || q == "not all and (color)"
        };
        let cascade = assemble_cascade_sheets(
            [
                ("all", ".nv-btn{color:red;}"),
                ("print", ".nv-btn{display:none;}"),
                ("screen and (min-width: 600px)", ".nv-btn{padding:24px;}"),
                ("not all and (color)", ".nv-mono{outline:1px solid black;}"),
            ],
            [(
                "",
                "@layer nv-s{@media (min-width: 600px){.nv-btn{color:green;}}\
                 @media (max-width: 400px){.nv-btn{color:orange;}}}",
            )],
            wide_viewport,
        );
        assert!(!cascade.contains("display:none"), "inactive print sheet must drop");
        assert!(!cascade.contains("color:orange"), "non-matching nested @media must drop");
        assert!(!cascade.contains("@media"), "matched queries must be unwrapped for 200px SVG viewport");
        assert!(cascade.contains(".nv-btn{padding:24px;}"));
        assert!(cascade.contains("@layer nv-s{.nv-btn{color:green;}}"));
        assert!(cascade.contains(".nv-mono{outline:1px solid black;}"));
        let red_pos = cascade.find(".nv-btn{color:red;}").expect("doc style");
        let green_pos = cascade.find(".nv-btn{color:green;}").expect("adopted override");
        assert!(red_pos < green_pos, "adoptedStyleSheets must win after ordinary <style>");

        // Capture a 200px subtree containing redundant `<style>`/`<link>` AND an excluded parent
        // with an explicitly `visibility:visible` descendant.
        let xhtml = "<head><style>.nv-btn{color:red;}</style>\
                     <link rel=\"stylesheet\" href=\"/legacy.css\" />\
                     <link rel=\"icon\" href=\"/fav.ico\" /></head>\
                     <body><div data-nv-capture-exclude=\"1\">\
                     <span style=\"visibility:visible !important\">Secret</span></div>\
                     <button class=\"nv-btn\">Go</button></body>";
        let svg = build_foreign_object_svg(200, 80, xhtml, &cascade);
        let url = svg_to_origin_clean_data_url(&svg);
        let decoded = String::from_utf8(
            decode_base64(url.strip_prefix("data:image/svg+xml;base64,").expect("prefix")).expect("b64"),
        ).expect("utf8");
        assert!(decoded.contains(
            "[data-nv-capture-exclude=\"1\"],[data-nv-capture-exclude=\"1\"] *{visibility:hidden !important;opacity:0 !important;}"
        ));
        assert!(!decoded.contains("display:none"), "excluded subtree must preserve layout footprint");
        let after_style = &decoded[decoded.rfind("]]></style>").expect("style end") + "]]></style>".len()..];
        assert!(!after_style.contains("<style") && !after_style.contains("legacy.css"));
        assert!(after_style.contains("fav.ico") && after_style.contains("<button class=\"nv-btn\">Go</button>"));
    }

    #[test]
    fn sanitizer_handles_self_closing_whitespace_close_comments_cdata_and_quoted_gt() {
        let strip = strip_capture_excluded_tags;
        // Self-closing `<script />` drops only itself, never the rest of the document.
        assert_eq!(strip("<p>a</p><script src=\"x.js\" /><p>keep</p>"), "<p>a</p><p>keep</p>");
        assert_eq!(strip("<SCRIPT/><b>x</b><style/>y"), "<b>x</b>y");
        // Closing tags with ASCII whitespace before `>` terminate the raw-text element.
        assert_eq!(strip("<script>alert(1)</script  ><p>after</p>"), "<p>after</p>");
        assert_eq!(strip("<style>.a{}</style\n\t><i>i</i>"), "<i>i</i>");
        // `</scripts>` is not a closing tag for `<script>`.
        assert_eq!(strip("<script>x</scripts>y</script>z"), "z");
        // Quoted attribute values containing `>` or `/>` do not end the opening tag.
        assert_eq!(strip("<script data-x=\"a>b/>\">bad()</script><p>ok</p>"), "<p>ok</p>");
        assert_eq!(strip("<link rel=\"stylesheet\" href='a>b.css'/><p>ok</p>"), "<p>ok</p>");
        assert_eq!(strip("<link rel=\"icon\" href=\"x>y\"/>"), "<link rel=\"icon\" href=\"x>y\"/>");
        // Comments and CDATA are copied verbatim (their contents never look like tags).
        let comment = "<!-- <script>c</script> --><p>x</p>";
        assert_eq!(strip(comment), comment);
        let cdata = "<svg><![CDATA[ <style>s</style> ]]></svg>";
        assert_eq!(strip(cdata), cdata);
        assert_eq!(strip("<!-- a --><script>b</script><!-- c -->"), "<!-- a --><!-- c -->");
        // Tag-name prefixes and unrelated elements stay; unterminated excluded elements drop to EOF.
        assert_eq!(strip("<scripted>s</scripted><styles/><linker/>"), "<scripted>s</scripted><styles/><linker/>");
        assert_eq!(strip("<p>t</p><script>evil()"), "<p>t</p>");
        assert_eq!(strip("<p>t</p><script"), "<p>t</p>");
        assert_eq!(strip("a < b <"), "a < b <");
        assert_eq!(strip("ünïcødé<script>x</script>✓"), "ünïcødé✓");
    }
}
