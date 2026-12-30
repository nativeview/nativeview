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
    word_ranges(text).map(|range| Word {
        folded: fold(&text[range.clone()]),
        range,
    })
}

pub(crate) const MAX_QUERY_WORDS: usize = 256;

/// Bound both normalization storage and per-token vocabulary scans. Reject the
/// whole query so an omitted final term cannot broaden an AND search.
pub(crate) fn query_in_budget(query: &str) -> bool {
    const MAX_BYTES: usize = 64 * 1024;
    query.len() <= MAX_BYTES
        && (query.len() <= MAX_QUERY_WORDS * 2 || word_ranges(query).nth(MAX_QUERY_WORDS).is_none())
}

/// Common unspaced Han and kana runs need substring matching even for a single character.
pub(crate) fn unspaced(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff66}'..='\u{ff9f}'
        | '\u{20000}'..='\u{2ffff}' | '\u{30000}'..='\u{323af}')
}

pub(crate) fn word_ranges(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        // Some combining marks (e.g. U+0345) are themselves Alphabetic in Unicode.
        let (start, _) = chars
            .by_ref()
            .find(|&(_, c)| c.is_alphanumeric() && !is_mark(c))?;
        while chars
            .next_if(|&(_, c)| c.is_alphanumeric() || is_mark(c))
            .is_some()
        {}
        Some(start..chars.peek().map_or(text.len(), |&(at, _)| at))
    })
}

/// `text` in lower case, without accents, umlauts written out: `Straße` is `strasse`, `Édith` is `edith`.
#[must_use]
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    fold_into(text, &mut out);
    out
}

pub(crate) fn fold_into(text: &str, buf: &mut String) {
    buf.clear();
    text.chars().for_each(|c| push_folded(c, buf));
}

/// Project folded bytes back onto whole base characters and their combining marks.
/// Replaying the same fold preserves context (e.g. a diaeresis after 'u' contributes an 'e').
pub(crate) fn original_part(text: &str, part: &Range<usize>, buf: &mut String) -> Range<usize> {
    buf.clear();
    let mut start = 0;
    for (at, c) in text.char_indices() {
        if !is_mark(c) {
            if buf.len() >= part.end {
                return start..at;
            }
            if buf.len() <= part.start {
                start = at;
            }
        }
        push_folded(c, buf);
    }
    start..text.len()
}

const fn is_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}'
        | '\u{20d0}'..='\u{20ff}' | '\u{3099}' | '\u{309a}' | '\u{fe00}'..='\u{fe0f}' | '\u{fe20}'..='\u{fe2f}'
        | '\u{e0100}'..='\u{e01ef}')
}

// Dakuten/handakuten change the letter. Preserve the distinction from unvoiced kana.
fn voiced(base: char, mark: char) -> Option<char> {
    let offset = match (base, mark) {
        ('は' | 'ひ' | 'ふ' | 'へ' | 'ほ' | 'ハ' | 'ヒ' | 'フ' | 'ヘ' | 'ホ', '\u{309a}') => {
            2
        }
        (_, '\u{309a}') => return None,
        ('う', _) => return Some('ゔ'),
        ('ウ', _) => return Some('ヴ'),
        ('ワ'..='ヲ', _) => u32::from('ヷ') - u32::from('ワ'),
        (
            'か' | 'き' | 'く' | 'け' | 'こ' | 'さ' | 'し' | 'す' | 'せ' | 'そ' | 'た' | 'ち'
            | 'つ' | 'て' | 'と' | 'は' | 'ひ' | 'ふ' | 'へ' | 'ほ' | 'ゝ' | 'カ' | 'キ' | 'ク'
            | 'ケ' | 'コ' | 'サ' | 'シ' | 'ス' | 'セ' | 'ソ' | 'タ' | 'チ' | 'ツ' | 'テ' | 'ト'
            | 'ハ' | 'ヒ' | 'フ' | 'ヘ' | 'ホ' | 'ヽ',
            _,
        ) => 1,
        _ => return None,
    };
    char::from_u32(u32::from(base) + offset)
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
    if matches!(c, '\u{3099}' | '\u{309a}')
        && let Some(kana) = out.chars().next_back().and_then(|base| voiced(base, c))
    {
        out.pop();
        out.push(kana);
    }
    if is_mark(c) {
        return;
    }
    for lower in c.to_lowercase() {
        let plain = match lower {
            'ä' | 'æ' => "ae",
            'ö' | 'œ' | 'ø' => "oe",
            'ü' => "ue",
            'ς' => "σ",
            'ά' => "α",
            'έ' => "ε",
            'ή' => "η",
            'ί' | 'ϊ' | 'ΐ' => "ι",
            'ό' => "ο",
            'ύ' | 'ϋ' | 'ΰ' => "υ",
            'ώ' => "ω",
            'ß' => "ss",
            'ﬀ' => "ff",
            'ﬁ' => "fi",
            'ﬂ' => "fl",
            'ﬃ' => "ffi",
            'ﬄ' => "ffl",
            'ﬅ' | 'ﬆ' => "st",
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
            ("Ελλάδα 42", "ελλαδα 42"),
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
