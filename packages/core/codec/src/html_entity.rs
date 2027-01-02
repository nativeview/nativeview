//! HTML character references (`&auml;`, `&#228;`, `&#xE4;`), the one table every reader of HTML or
//! Markdown in the engine uses.

/// Common HTML named character references, sorted by name.
const NAMED: &[(&str, char)] = &[
    ("Aacute", 'Á'),
    ("Agrave", 'À'),
    ("Auml", 'Ä'),
    ("Ccedil", 'Ç'),
    ("Dagger", '‡'),
    ("Delta", 'Δ'),
    ("Eacute", 'É'),
    ("Egrave", 'È'),
    ("Iacute", 'Í'),
    ("Ntilde", 'Ñ'),
    ("Oacute", 'Ó'),
    ("Omega", 'Ω'),
    ("Ouml", 'Ö'),
    ("Prime", '″'),
    ("Sigma", 'Σ'),
    ("Uacute", 'Ú'),
    ("Uuml", 'Ü'),
    ("aacute", 'á'),
    ("acirc", 'â'),
    ("acute", '´'),
    ("aelig", 'æ'),
    ("agrave", 'à'),
    ("alpha", 'α'),
    ("amp", '&'),
    ("and", '∧'),
    ("ang", '∠'),
    ("apos", '\''),
    ("approx", '≈'),
    ("aring", 'å'),
    ("asymp", '≈'),
    ("auml", 'ä'),
    ("bdquo", '„'),
    ("beta", 'β'),
    ("brvbar", '¦'),
    ("bull", '•'),
    ("cap", '∩'),
    ("ccedil", 'ç'),
    ("cedil", '¸'),
    ("cent", '¢'),
    ("check", '✓'),
    ("clubs", '♣'),
    ("colon", ':'),
    ("cong", '≅'),
    ("copy", '©'),
    ("cross", '✗'),
    ("cup", '∪'),
    ("curren", '¤'),
    ("dagger", '†'),
    ("darr", '↓'),
    ("deg", '°'),
    ("delta", 'δ'),
    ("diams", '♦'),
    ("divide", '÷'),
    ("eacute", 'é'),
    ("ecirc", 'ê'),
    ("egrave", 'è'),
    ("emsp", '\u{2003}'),
    ("ensp", '\u{2002}'),
    ("epsilon", 'ε'),
    ("equiv", '≡'),
    ("euro", '€'),
    ("excl", '!'),
    ("frac12", '½'),
    ("frac14", '¼'),
    ("frac34", '¾'),
    ("gamma", 'γ'),
    ("ge", '≥'),
    ("gt", '>'),
    ("hArr", '⇔'),
    ("harr", '↔'),
    ("hearts", '♥'),
    ("hellip", '…'),
    ("iacute", 'í'),
    ("icirc", 'î'),
    ("iexcl", '¡'),
    ("infin", '∞'),
    ("int", '∫'),
    ("iquest", '¿'),
    ("lArr", '⇐'),
    ("lambda", 'λ'),
    ("laquo", '«'),
    ("larr", '←'),
    ("lbrace", '{'),
    ("lbrack", '['),
    ("ldquo", '“'),
    ("le", '≤'),
    ("lowast", '∗'),
    ("lpar", '('),
    ("lsaquo", '‹'),
    ("lsquo", '‘'),
    ("lt", '<'),
    ("macr", '¯'),
    ("mdash", '—'),
    ("micro", 'µ'),
    ("middot", '·'),
    ("minus", '−'),
    ("mu", 'μ'),
    ("nbsp", '\u{00A0}'),
    ("ndash", '–'),
    ("ne", '≠'),
    ("not", '¬'),
    ("nsub", '⊄'),
    ("ntilde", 'ñ'),
    ("num", '#'),
    ("oacute", 'ó'),
    ("ocirc", 'ô'),
    ("oline", '‾'),
    ("omega", 'ω'),
    ("oplus", '⊕'),
    ("or", '∨'),
    ("ordf", 'ª'),
    ("ordm", 'º'),
    ("oslash", 'ø'),
    ("otimes", '⊗'),
    ("ouml", 'ö'),
    ("para", '¶'),
    ("percnt", '%'),
    ("permil", '‰'),
    ("perp", '⊥'),
    ("pi", 'π'),
    ("plusmn", '±'),
    ("pound", '£'),
    ("prime", '′'),
    ("prop", '∝'),
    ("quest", '?'),
    ("quot", '"'),
    ("rArr", '⇒'),
    ("radic", '√'),
    ("raquo", '»'),
    ("rarr", '→'),
    ("rbrace", '}'),
    ("rbrack", ']'),
    ("rdquo", '”'),
    ("reg", '®'),
    ("rpar", ')'),
    ("rsaquo", '›'),
    ("rsquo", '’'),
    ("sbquo", '‚'),
    ("sdot", '⋅'),
    ("sect", '§'),
    ("semi", ';'),
    ("shy", '\u{00AD}'),
    ("sigma", 'σ'),
    ("sim", '∼'),
    ("sol", '/'),
    ("spades", '♠'),
    ("sub", '⊂'),
    ("sube", '⊆'),
    ("sup", '⊃'),
    ("sup1", '¹'),
    ("sup2", '²'),
    ("sup3", '³'),
    ("supe", '⊇'),
    ("szlig", 'ß'),
    ("there4", '∴'),
    ("thinsp", '\u{2009}'),
    ("times", '×'),
    ("trade", '™'),
    ("uacute", 'ú'),
    ("uarr", '↑'),
    ("ugrave", 'ù'),
    ("uuml", 'ü'),
    ("vert", '|'),
    ("yen", '¥'),
    ("zwj", '\u{200D}'),
    ("zwnj", '\u{200C}'),
];

/// The character a reference names. `body` is the part between `&` and `;`.
///
/// As in HTML, a number that is no character gives U+FFFD.
///
/// ```rust
/// use nativeview_codec::html_entity::named_or_numeric;
///
/// assert_eq!(named_or_numeric("frac12"), Some('½'));
/// assert_eq!(named_or_numeric("#xE4"), Some('ä'));
/// assert_eq!(named_or_numeric("nothing"), None);
/// ```
pub fn named_or_numeric(body: &str) -> Option<char> {
    let Some(number) = body.strip_prefix('#') else {
        let index = NAMED.binary_search_by_key(&body, |&(name, _)| name).ok()?;
        return Some(NAMED[index].1);
    };
    let (digits, radix, longest) = match number.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, 16, 6),
        None => (number, 10, 7),
    };
    if !(1..=longest).contains(&digits.len()) || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let code = u32::from_str_radix(digits, radix).ok()?;
    Some(char::from_u32(code).filter(|&c| c != '\0').unwrap_or(char::REPLACEMENT_CHARACTER))
}

/// Decodes the reference at the start of `text`: its character and its length in bytes, with the
/// `&` and the `;`.
///
/// ```rust
/// use nativeview_codec::html_entity::decode;
///
/// assert_eq!(decode("&euro; 5"), Some(('€', 6)));
/// assert_eq!(decode("& 5;"), None);
/// ```
pub fn decode(text: &str) -> Option<(char, usize)> {
    let rest = text.strip_prefix('&')?;
    // The longest name of HTML has 31 letters.
    let end = rest.bytes().take(35).position(|b| b == b';')?;
    Some((named_or_numeric(&rest[..end])?, end + 2))
}

fn write_escaped_inner(out: &mut String, text: &str, escape_apos: bool) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' if escape_apos => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
}

/// Appends `text` to `out` with HTML special characters (`&`, `<`, `>`, `"`) escaped.
#[inline]
pub fn write_escaped(out: &mut String, text: &str) {
    write_escaped_inner(out, text, false);
}

/// Appends `text` to `out` with XML special characters (`&`, `<`, `>`, `"`, `'`) escaped.
#[inline]
pub fn write_xml_escaped(out: &mut String, text: &str) {
    write_escaped_inner(out, text, true);
}

/// `text` with HTML special characters escaped, ready for an attribute or for text content.
#[must_use]
pub fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    write_escaped(&mut out, text);
    out
}

/// `text` with XML special characters escaped.
#[must_use]
pub fn xml_escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    write_xml_escaped(&mut out, text);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_are_sorted_so_every_one_is_found() {
        for pair in NAMED.windows(2) {
            assert!(pair[0].0 < pair[1].0, "{:?} >= {:?}", pair[0].0, pair[1].0);
        }
        for &(name, char) in NAMED {
            assert_eq!(decode(&format!("&{name};")), Some((char, name.len() + 2)));
        }
    }

    #[test]
    fn numbers_are_characters_or_the_replacement() {
        assert_eq!(decode("&#228;x"), Some(('ä', 6)));
        assert_eq!(decode("&#X1f600;"), Some(('😀', 9)));
        for none in ["&#0;", "&#xD800;", "&#x110000;", "&#9999999;"] {
            assert_eq!(decode(none).map(|(char, _)| char), Some('\u{FFFD}'), "{none}");
        }
        for text in ["&#;", "&#x;", "&#x1234567;", "&#12345678;", "&#+1;", "&#1a;"] {
            assert_eq!(decode(text), None, "{text}");
        }
    }

    #[test]
    fn text_that_only_looks_like_a_reference_is_left_alone() {
        for text in ["", "&", "&;", "&amp", "x&amp;", "&Amp;", "& amp;", "&ääääääääääääääääääääääääääääää;", "&ä;"] {
            assert_eq!(decode(text), None, "{text}");
        }
    }
}
