//! HTML as it comes from a clipboard, cut into tags and text. It never fails: what is no tag is text,
//! what is not closed ends with the input.

/// A piece of HTML.
#[derive(Debug, PartialEq)]
pub(super) enum Token<'a> {
    Open {
        /// In lower case.
        name: String,
        attributes: Vec<(String, String)>,
        /// Whether nothing is inside: `<br>`, `<o:p/>`.
        empty: bool,
    },
    Close(String),
    /// With its entities still in it.
    Text(&'a str),
}

/// Elements that never have an end tag.
const VOID: [&str; 12] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "wbr",
];
/// Elements whose text is no text of the page.
const RAW: [&str; 6] = ["script", "style", "title", "xml", "noscript", "template"];

pub(super) struct Tokens<'a> {
    rest: &'a str,
}

/// The part a browser says was copied, without the page around it.
pub(super) fn copied(html: &str) -> &str {
    let from = html
        .find("<!--StartFragment")
        .and_then(|at| Some(at + html[at..].find("-->")? + 3))
        .unwrap_or(0);
    let to = html[from..].find("<!--EndFragment");
    &html[from..to.map_or(html.len(), |at| from + at)]
}

/// The footnotes, endnotes, and comments that Word lists behind what was copied.
pub(super) fn notes(html: &str) -> &str {
    let Some(end) = html.find("<!--EndFragment") else {
        return "";
    };
    let rest = &html[end..];
    let lists = ["footnote-list", "endnote-list", "comment-list"];
    let lists = lists.map(|list| rest.find(&format!("mso-element:{list}")));
    let first = lists.into_iter().flatten().min();
    let start = first.and_then(|at| rest[..at].rfind('<'));
    start.map_or("", |start| &rest[start..])
}

impl<'a> Tokens<'a> {
    pub(super) fn new(html: &'a str) -> Self {
        Self { rest: html }
    }

    /// Skips to behind `end`, or to the end of the input.
    fn skip_past(&mut self, end: &str) {
        self.rest = self
            .rest
            .find(end)
            .map_or("", |at| &self.rest[at + end.len()..]);
    }

    fn skip_raw(&mut self, name: &str) {
        let mut at = 0;
        while let Some(found) = self.rest[at..].find("</") {
            at += found + 2;
            let is_end = self.rest.as_bytes()[at..]
                .get(..name.len())
                .is_some_and(|tag| tag.eq_ignore_ascii_case(name.as_bytes()));
            if is_end {
                self.rest = &self.rest[at..];
                return self.skip_past(">");
            }
        }
        self.rest = "";
    }

    fn open(&mut self) -> Token<'a> {
        let end = |c: char| c.is_whitespace() || c == '>' || c == '/';
        let name = lower(self.take_until(end));
        let mut attributes = Vec::new();
        let mut closed = false;
        loop {
            self.rest = self.rest.trim_start();
            match self.rest.chars().next() {
                None => break,
                Some('>') => {
                    self.rest = &self.rest[1..];
                    break;
                }
                Some('/') => {
                    closed = true;
                    self.rest = &self.rest[1..];
                    continue;
                }
                Some(_) => closed = false,
            }
            let key = lower(self.take_until(|c| end(c) || c == '='));
            self.rest = self.rest.trim_start();
            let value = match self.rest.strip_prefix('=') {
                Some(rest) => {
                    self.rest = rest.trim_start();
                    self.value()
                }
                None => String::new(),
            };
            if key.is_empty() {
                // A stray "=": what follows was its value.
                continue;
            }
            attributes.push((key, value));
        }
        let empty = closed || VOID.contains(&name.as_str());
        if !empty && RAW.contains(&name.as_str()) {
            self.skip_raw(&name);
            return Token::Text("");
        }
        Token::Open {
            name,
            attributes,
            empty,
        }
    }

    fn value(&mut self) -> String {
        let quote = self.rest.chars().next().filter(|c| matches!(c, '"' | '\''));
        let raw = match quote {
            Some(quote) => {
                self.rest = &self.rest[1..];
                let value = self.take_until(|c| c == quote);
                self.rest = self.rest.get(1..).unwrap_or("");
                value
            }
            None => self.take_until(|c| c.is_whitespace() || c == '>'),
        };
        unescape(raw)
    }

    fn take_until(&mut self, end: impl Fn(char) -> bool) -> &'a str {
        let at = self.rest.find(end).unwrap_or(self.rest.len());
        let (taken, rest) = self.rest.split_at(at);
        self.rest = rest;
        taken
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            if self.rest.is_empty() {
                return None;
            }
            let Some(tag) = self.rest.strip_prefix('<') else {
                let at = self.rest.find('<').unwrap_or(self.rest.len());
                let (text, rest) = self.rest.split_at(at);
                self.rest = rest;
                return Some(Token::Text(text));
            };
            if let Some(comment) = tag.strip_prefix("!--") {
                self.rest = comment;
                self.skip_past("-->");
            } else if tag.starts_with(['!', '?']) {
                // Word writes `<![if !supportLists]>` around what older programs should show.
                self.skip_past(">");
            } else if let Some(end) = tag.strip_prefix('/') {
                self.rest = end;
                let name = self.take_until(|c| c == '>' || c.is_whitespace());
                self.skip_past(">");
                return Some(Token::Close(lower(name)));
            } else if tag.starts_with(|c: char| c.is_ascii_alphabetic()) {
                self.rest = tag;
                return Some(self.open());
            } else {
                self.rest = tag;
                return Some(Token::Text("<"));
            }
        }
    }
}

/// The names that word processors and browsers write. They send other letters as they are.
const NAMED: [(&str, &str); 59] = [
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", "\u{a0}"),
    ("shy", "\u{ad}"),
    ("ndash", "–"),
    ("mdash", "—"),
    ("hellip", "…"),
    ("bull", "•"),
    ("middot", "·"),
    ("laquo", "«"),
    ("raquo", "»"),
    ("lsquo", "‘"),
    ("rsquo", "’"),
    ("sbquo", "‚"),
    ("ldquo", "“"),
    ("rdquo", "”"),
    ("bdquo", "„"),
    ("sect", "§"),
    ("euro", "€"),
    ("copy", "©"),
    ("reg", "®"),
    ("trade", "™"),
    ("deg", "°"),
    ("auml", "ä"),
    ("ouml", "ö"),
    ("uuml", "ü"),
    ("Auml", "Ä"),
    ("Ouml", "Ö"),
    ("Uuml", "Ü"),
    ("szlig", "ß"),
    ("eacute", "é"),
    ("Eacute", "É"),
    ("egrave", "è"),
    ("ecirc", "ê"),
    ("agrave", "à"),
    ("aacute", "á"),
    ("acirc", "â"),
    ("aring", "å"),
    ("ccedil", "ç"),
    ("iacute", "í"),
    ("icirc", "î"),
    ("ntilde", "ñ"),
    ("oacute", "ó"),
    ("ocirc", "ô"),
    ("oslash", "ø"),
    ("uacute", "ú"),
    ("ugrave", "ù"),
    ("aelig", "æ"),
    ("frac12", "½"),
    ("times", "×"),
    ("para", "¶"),
    ("ensp", "\u{2002}"),
    ("emsp", "\u{2003}"),
    ("thinsp", "\u{2009}"),
    ("zwnj", "\u{200c}"),
    ("zwj", "\u{200d}"),
];
fn entity(name: &str) -> Option<String> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code)
            .filter(|&c| c != '\0')
            .map(String::from);
    }
    let (_, text) = NAMED.iter().find(|(known, _)| *known == name)?;
    Some((*text).to_owned())
}

/// Text with its entities replaced. What is none stays as it is.
pub(super) fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest[1..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '#'));
        let end = end.map_or(rest.len(), |end| end + 1);
        match entity(&rest[1..end]) {
            Some(text) => {
                out.push_str(&text);
                rest = rest[end..].strip_prefix(';').unwrap_or(&rest[end..]);
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `text` in lower case, as HTML and CSS compare names.
#[expect(clippy::disallowed_methods, reason = "runs once per paste, not per frame")]
pub(super) fn lower(text: &str) -> String {
    text.to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_html_is_read_to_its_end() {
        for html in [
            "<",
            "</",
            "<!",
            "<!--",
            "<p",
            "<p a",
            "<p a=",
            "<p a='",
            "<p =x>",
            "<style>x",
            "<style>x</",
            "&",
            "&#",
            "&#x;",
            "&#xD800;",
            "a < b & c",
            "<p/ x>",
            "ä<ä>ö",
            "<SCRIPT>a</script",
            "<style>ü</stylé",
        ] {
            let _ = Tokens::new(html).count();
            let _ = unescape(html);
            let _ = copied(html);
        }
        let texts: Vec<_> = Tokens::new("a < b").collect();
        assert_eq!(
            texts,
            [Token::Text("a "), Token::Text("<"), Token::Text(" b")]
        );
    }

    #[test]
    fn entities_are_the_letters_they_name() {
        assert_eq!(
            unescape("&auml;&Uuml;&szlig;&eacute;&sect;&nbsp;1 &#8222;x&#x201C;"),
            "äÜßé§\u{a0}1 „x“"
        );
        assert_eq!(unescape("AT&T &unknown; R&D"), "AT&T &unknown; R&D");
    }

    #[test]
    fn only_what_was_copied_counts() {
        let html = "<html><body>\n<!--StartFragment--><b>x</b><!--EndFragment-->\n</body>";
        assert_eq!(copied(html), "<b>x</b>");
        assert_eq!(copied("<b>x</b>"), "<b>x</b>");
    }
}
