//! Text inside XML and HTML.

/// Appends `text` to `out` as the content of an element or of an attribute in double quotes.
///
/// ```rust
/// let mut out = String::new();
/// nativeview_codec::markup::push_escaped("a < b & \"c\"", &mut out);
/// assert_eq!(out, "a &lt; b &amp; &quot;c&quot;");
/// ```
pub fn push_escaped(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}
