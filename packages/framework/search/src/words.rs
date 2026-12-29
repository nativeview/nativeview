//! What counts as a word, and how it is written for comparing.

use std::ops::Range;

/// A word of a text: folded for comparing, with the place it stands at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// Lower case and without accents, see [`fold`].
    pub folded: String,
    /// Bytes of the text it was read from.
    pub range: Range<usize>,
}

/// The words of `text`: runs of letters and digits. `5a` is one word, `1547/19` are two.
pub fn words(text: &str) -> impl Iterator<Item = Word> + '_ {
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        let (start, first) = chars.by_ref().find(|(_, c)| c.is_alphanumeric())?;
        let mut folded = String::new();
        push_folded(first, &mut folded);
        let mut end = start + first.len_utf8();
        while let Some(&(at, c)) = chars.peek() {
            if !(c.is_alphanumeric() || is_mark(c)) {
                break;
            }
            push_folded(c, &mut folded);
            end = at + c.len_utf8();
            chars.next();
        }
        Some(Word {
            folded,
            range: start..end,
        })
    })
}

/// `text` in lower case, without accents, umlauts written out: `Straße` is `strasse`, `Édith` is `edith`.
#[must_use]
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    text.chars().for_each(|c| push_folded(c, &mut out));
    out
}

/// Visits every folded word of `text` reusing caller-owned `buf` (zero heap allocation once warm).
pub(crate) fn for_each_folded_word(text: &str, buf: &mut String, mut f: impl FnMut(&str, bool)) {
    let mut chars = text.char_indices().peekable();
    while let Some((_, first)) = chars.by_ref().find(|(_, c)| c.is_alphanumeric()) {
        buf.clear();
        push_folded(first, buf);
        let mut end = 0;
        let mut has_end = false;
        while let Some(&(at, c)) = chars.peek() {
            if !(c.is_alphanumeric() || is_mark(c)) {
                break;
            }
            push_folded(c, buf);
            end = at + c.len_utf8();
            has_end = true;
            chars.next();
        }
        let open = chars.peek().is_none() && (has_end && end == text.len() || !has_end);
        f(buf.as_str(), open);
    }
}

/// An accent written as a character of its own (`e` and U+0301).
pub(crate) const fn is_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}')
}

fn push_folded(c: char, out: &mut String) {
    if c.is_ascii() {
        out.push(c.to_ascii_lowercase());
        return;
    }
    // `u` and a diaeresis of its own is `ü`.
    if c == '\u{308}' && out.ends_with(['a', 'o', 'u']) {
        out.push('e');
    }
    if is_mark(c) {
        return;
    }
    for lower in c.to_lowercase() {
        let plain = match lower {
            'ä' | 'æ' => "ae",
            'ö' | 'œ' | 'ø' => "oe",
            'ü' => "ue",
            'ß' => "ss",
            'þ' => "th",
            'à'..='å' | 'ā' | 'ă' | 'ą' => "a",
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
            'ð' | 'ď' | 'đ' => "d",
            'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
            'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
            'ķ' => "k",
            'ĺ' | 'ļ' | 'ľ' | 'ł' => "l",
            'ñ' | 'ń' | 'ņ' | 'ň' => "n",
            'ò'..='õ' | 'ō' | 'ŏ' | 'ő' => "o",
            'ŕ' | 'ŗ' | 'ř' => "r",
            'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
            'ţ' | 'ť' | 'ț' => "t",
            'ù'..='û' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
            'ý' | 'ÿ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            other => {
                if !is_mark(other) {
                    out.push(other);
                }
                continue;
            }
        };
        out.push_str(plain);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_compared_without_case_and_accents() {
        for (text, folded) in [
            ("Straße", "strasse"),
            ("ÜBERMUT", "uebermut"),
            ("u\u{308}ber", "ueber"),
            ("Émile", "emile"),
            ("e\u{301}te\u{301}", "ete"),
            ("Łódź", "lodz"),
            ("İstanbul", "istanbul"),
            ("Ελλάδα 42", "ελλάδα 42"),
            ("", ""),
        ] {
            assert_eq!(fold(text), folded, "{text}");
        }
    }

    #[test]
    fn words_know_where_they_stand() {
        let text = "§ 5a, König/Söhne (1547/19) – 🎈e\u{301}!";
        let found: Vec<(String, &str)> = words(text).map(|w| (w.folded, &text[w.range])).collect();
        let wanted = [
            ("5a", "5a"),
            ("koenig", "König"),
            ("soehne", "Söhne"),
            ("1547", "1547"),
            ("19", "19"),
            ("e", "e\u{301}"),
        ];
        assert_eq!(found, wanted.map(|(f, t)| (f.to_owned(), t)));
        assert_eq!(words(" …§ – ").count(), 0);
    }
}
