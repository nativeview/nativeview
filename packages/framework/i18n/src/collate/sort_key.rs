//! The order of a text, worked out once: [`sort_key`].

use crate::locale::LocaleId;

use super::{CaseFirst, CollationOptions, CollationSensitivity, Token, TokenIter};

/// Bytes that sort as the text does: comparing the keys of two texts gives the order of the texts.
///
/// A key takes about as long to make as a few calls of [`compare_localized`](super::compare_localized). It pays off
/// for a list that is sorted, and it is what an index needs: the order is the same on every platform, while the
/// collation of the system, which `compare_localized` asks, is only as consistent as that system.
///
/// ```rust
/// use nativeview_i18n::{CollationOptions, LocaleId, sort_key};
///
/// let options = CollationOptions::default().with_numeric(true);
/// let key = |text| sort_key(&LocaleId::default(), text, options);
/// assert!(key("Item 2") < key("item 10"));
/// assert!(key("Zebra") > key("\u{c4}rger"));
/// ```
#[must_use]
pub fn sort_key(locale: &LocaleId, text: &str, opts: CollationOptions) -> Vec<u8> {
    use CollationSensitivity::{Accent, Case, Variant};
    let tokens = || TokenIter::new(locale.language(), text, opts.ignore_punctuation, opts.numeric);
    let mut key = Vec::with_capacity(text.len() * 2 + 1);
    for token in tokens() {
        push(&mut key, token.primary + 1);
        if let Some(digits) = token.numeric {
            push(&mut key, digits.len() as u32);
            key.extend_from_slice(digits.as_bytes());
        }
    }
    // Texts that are equal so far have the same tokens, so what follows compares token by token.
    let mut end = key.len();
    let mut level = |weight: &dyn Fn(&Token<'_>) -> u32| {
        key.push(0);
        let mut level_end = key.len();
        for token in tokens() {
            let weight = weight(&token);
            push(&mut key, weight + 1);
            if weight > 0 {
                level_end = key.len();
                end = level_end;
            }
        }
        // Nothing sorts before the least weight, so the end of the key can stand for it.
        key.truncate(level_end);
    };
    if matches!(opts.sensitivity, Accent | Variant) {
        level(&|token| u32::from(token.accent));
    }
    if matches!(opts.sensitivity, Case | Variant) {
        let upper_first = opts.case_first == CaseFirst::Upper;
        level(&|token| u32::from(token.is_upper != upper_first));
    }
    if opts.numeric {
        let zeros = |token: &Token<'_>| token.num_len - token.numeric.map_or(0, str::len);
        level(&|token| zeros(token) as u32);
    }
    key.truncate(end);
    key
}

/// Writes a number above zero so that larger ones sort later, small ones in one byte, and none starts with a zero.
fn push(key: &mut Vec<u8>, number: u32) {
    match number {
        0..0x80 => key.push(number as u8),
        0x80..0x4000 => key.extend_from_slice(&(number as u16 | 0x8000).to_be_bytes()),
        _ => {
            key.push(0xff);
            key.extend_from_slice(&number.to_be_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sort_key;
    use crate::collate::{
        CaseFirst, CollationOptions, CollationSensitivity, builtin_compare_localized,
    };
    use crate::locale::LocaleId;

    const PARTS: [&str; 34] = [
        "a", "A", "\u{e4}", "\u{c4}", "a\u{308}", "a\u{302}\u{301}", "b", "z", "Z", "\u{e5}", "\u{f6}", "o", "\u{df}",
        "\u{1e9e}", "ss", "\u{f1}", "n", "\u{142}", "l", "I", "\u{131}", "\u{130}", "0", "00", "7", "10", "123456789012", " ",
        "-", "_", "\u{4e2d}", "\u{1f600}", "\u{3b1}", "\u{7f}",
    ];

    #[test]
    fn keys_sort_as_the_texts_do() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut below = |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as usize % bound
        };
        let mut texts: Vec<String> = PARTS.iter().map(|part| (*part).to_owned()).collect();
        texts.push(String::new());
        for _ in 0..160 {
            texts.push((0..=below(4)).map(|_| PARTS[below(PARTS.len())]).collect());
        }
        for locale in ["en-US", "de-DE", "sv-SE", "tr-TR", "pl-PL"] {
            let locale = LocaleId::parse(locale).unwrap();
            for sensitivity in [
                CollationSensitivity::Base,
                CollationSensitivity::Accent,
                CollationSensitivity::Case,
                CollationSensitivity::Variant,
            ] {
                for (numeric, ignore, first) in [
                    (false, false, CaseFirst::default()),
                    (true, false, CaseFirst::default()),
                    (true, true, CaseFirst::Upper),
                ] {
                    let options = CollationOptions::default()
                        .with_sensitivity(sensitivity)
                        .with_numeric(numeric)
                        .with_ignore_punctuation(ignore)
                        .with_case_first(first);
                    let keys: Vec<_> =
                        texts.iter().map(|text| sort_key(&locale, text, options)).collect();
                    for (a, a_key) in texts.iter().zip(&keys) {
                        for (b, b_key) in texts.iter().zip(&keys) {
                            let expected = builtin_compare_localized(&locale, a, b, options);
                            assert_eq!(a_key.cmp(b_key), expected, "{a:?} {b:?} {options:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn long_runs_of_zeros_and_digits_keep_their_order() {
        let mut texts = Vec::new();
        for length in [0, 1, 126, 127, 254, 255, 256, 511, 512, 16_382, 16_383, 16_384] {
            let zeros = "0".repeat(length);
            for end in ["1", "1 1", "1 01", "1 001 1"] {
                texts.push(format!("{zeros}{end}"));
            }
            texts.push("9".repeat(length));
            texts.push(format!("{} 01", "9".repeat(length)));
        }
        let locale = LocaleId::default();
        let options = CollationOptions::default().with_numeric(true);
        let keys: Vec<_> = texts.iter().map(|text| sort_key(&locale, text, options)).collect();
        for (a, a_key) in texts.iter().zip(&keys) {
            for (b, b_key) in texts.iter().zip(&keys) {
                let expected = builtin_compare_localized(&locale, a, b, options);
                let short = |text: &str| format!("{} ends {:?}", text.len(), &text[text.len().saturating_sub(8)..]);
                assert_eq!(a_key.cmp(b_key), expected, "{} and {}", short(a), short(b));
            }
        }
    }

    #[test]
    fn a_key_is_not_much_longer_than_its_text() {
        let options = CollationOptions::default().with_numeric(true);
        let text = "Quarterly report of the northern region";
        let key = sort_key(&LocaleId::default(), text, options);
        assert!(key.len() <= text.len() * 2 + 3, "{}", key.len());
    }
}
