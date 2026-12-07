//! HTML5 character reference decoder, backslash unescaper, and CommonMark link-label normalizer.

/// Sorted table of common HTML5 named character references (kept sorted for binary search).
const NAMED_ENTITIES: &[(&str, char)] = &[
    ("Auml", 'Ä'),
    ("Dagger", '‡'),
    ("Delta", 'Δ'),
    ("Eacute", 'É'),
    ("Omega", 'Ω'),
    ("Ouml", 'Ö'),
    ("Prime", '″'),
    ("Sigma", 'Σ'),
    ("Uuml", 'Ü'),
    ("acute", '´'),
    ("agrave", 'à'),
    ("alpha", 'α'),
    ("amp", '&'),
    ("and", '∧'),
    ("ang", '∠'),
    ("apos", '\''),
    ("approx", '≈'),
    ("asymp", '≈'),
    ("auml", 'ä'),
    ("beta", 'β'),
    ("brvbar", '¦'),
    ("bull", '•'),
    ("cap", '∩'),
    ("ccedil", 'ç'),
    ("cedil", '¸'),
    ("cent", '¢'),
    ("check", '✓'),
    ("cong", '≅'),
    ("copy", '©'),
    ("cross", '✗'),
    ("cup", '∪'),
    ("curren", '¤'),
    ("dagger", '†'),
    ("darr", '↓'),
    ("deg", '°'),
    ("delta", 'δ'),
    ("divide", '÷'),
    ("eacute", 'é'),
    ("egrave", 'è'),
    ("emsp", '\u{2003}'),
    ("ensp", '\u{2002}'),
    ("epsilon", 'ε'),
    ("equiv", '≡'),
    ("euro", '€'),
    ("frac12", '½'),
    ("frac14", '¼'),
    ("frac34", '¾'),
    ("gamma", 'γ'),
    ("ge", '≥'),
    ("gt", '>'),
    ("hArr", '⇔'),
    ("harr", '↔'),
    ("hellip", '…'),
    ("iexcl", '¡'),
    ("infin", '∞'),
    ("int", '∫'),
    ("iquest", '¿'),
    ("lArr", '⇐'),
    ("lambda", 'λ'),
    ("laquo", '«'),
    ("larr", '←'),
    ("ldquo", '“'),
    ("le", '≤'),
    ("lowast", '∗'),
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
    ("oline", '‾'),
    ("omega", 'ω'),
    ("oplus", '⊕'),
    ("or", '∨'),
    ("ordf", 'ª'),
    ("ordm", 'º'),
    ("otimes", '⊗'),
    ("ouml", 'ö'),
    ("para", '¶'),
    ("permil", '‰'),
    ("perp", '⊥'),
    ("pi", 'π'),
    ("plusmn", '±'),
    ("pound", '£'),
    ("prime", '′'),
    ("prop", '∝'),
    ("quot", '"'),
    ("rArr", '⇒'),
    ("radic", '√'),
    ("raquo", '»'),
    ("rarr", '→'),
    ("rdquo", '”'),
    ("reg", '®'),
    ("rsaquo", '›'),
    ("rsquo", '’'),
    ("sdot", '⋅'),
    ("sect", '§'),
    ("shy", '\u{00AD}'),
    ("sigma", 'σ'),
    ("sim", '∼'),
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
    ("uarr", '↑'),
    ("uuml", 'ü'),
    ("yen", '¥'),
    ("zwj", '\u{200D}'),
    ("zwnj", '\u{200C}'),
];

/// Decode a CommonMark HTML character reference (`&name;`, `&#123;`, `&#x1F600;`) at byte 0 of `rest`.
///
/// Returns `(decoded_char, consumed_bytes)` on a valid reference, or `None` otherwise.
pub(crate) fn decode_html_entity(rest: &str) -> Option<(char, usize)> {
    let bytes = rest.as_bytes();
    if bytes.first() != Some(&b'&') {
        return None;
    }
    let semi = bytes[1..bytes.len().min(36)]
        .iter()
        .position(|&b| b == b';')?;
    let body = &rest[1..1 + semi];
    let consumed = semi + 2;

    if let Some(num) = body.strip_prefix('#') {
        if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
            if !(1..=6).contains(&hex.len()) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let cp = u32::from_str_radix(hex, 16).ok()?;
            let ch = if cp == 0 {
                '\u{FFFD}'
            } else {
                char::from_u32(cp).unwrap_or('\u{FFFD}')
            };
            return Some((ch, consumed));
        }
        if !(1..=7).contains(&num.len()) || !num.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let cp = num.parse::<u32>().ok()?;
        let ch = if cp == 0 {
            '\u{FFFD}'
        } else {
            char::from_u32(cp).unwrap_or('\u{FFFD}')
        };
        return Some((ch, consumed));
    }

    if body.len() < 2 || !body.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let idx = NAMED_ENTITIES.binary_search_by_key(&body, |&(k, _)| k).ok()?;
    Some((NAMED_ENTITIES[idx].1, consumed))
}

/// Decode backslash ASCII-punctuation escapes and HTML character references in link destinations
/// and titles (per CommonMark §6.1 / §6.2).
pub(crate) fn unescape_and_decode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_punctuation() {
            out.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }
        if bytes[i] == b'&'
            && let Some((ch, consumed)) = decode_html_entity(&input[i..])
        {
            out.push(ch);
            i += consumed;
            continue;
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Normalize a CommonMark link reference label (§4.7): trim, collapse internal Unicode whitespace
/// to a single ASCII space, and Unicode case-fold.
pub(crate) fn normalize_link_label(raw: &str) -> String {
    let trimmed = raw.trim();
    let mut out = String::with_capacity(trimmed.len());
    let mut prev_ws = false;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            prev_ws = false;
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_entities_table_is_strictly_sorted() {
        for pair in NAMED_ENTITIES.windows(2) {
            assert!(
                pair[0].0 < pair[1].0,
                "NAMED_ENTITIES out of order: {:?} >= {:?}",
                pair[0].0,
                pair[1].0
            );
        }
    }
}
