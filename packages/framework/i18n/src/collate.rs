//! Zero-allocation, strictly antisymmetric & transitive locale-aware string collation
//! (`Intl.Collator` semantics: sensitivity levels, natural numeric sorting, punctuation
//! ignoring, case-first ordering, NFD combining marks, and locale tailorings).

use std::cmp::Ordering;

use crate::backend::{I18nBackend, NativeI18nBackend};
use crate::locale::LocaleId;

/// Collation sensitivity matching ECMAScript `Intl.Collator` `sensitivity`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CollationSensitivity {
    /// Only base letters differ (`a == á == A`, `a != b`).
    Base = 0,
    /// Base letters and accents differ; case is ignored (`a != á`, `a == A`).
    Accent = 1,
    /// Base letters and case differ; accents are ignored (`a == á`, `a != A`).
    Case = 2,
    /// Base letters, accents, and case all differ (default, matching `Intl.Collator`).
    #[default]
    Variant = 3,
}

impl CollationSensitivity {
    /// Returns the `Intl.Collator` `sensitivity` option string.
    #[inline]
    pub const fn as_intl_str(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Accent => "accent",
            Self::Case => "case",
            Self::Variant => "variant",
        }
    }
}

/// Ordering between uppercase and lowercase letters when base + accent match.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CaseFirst {
    /// Locale default (lowercase before uppercase in most CLDR locales).
    #[default]
    Default = 0,
    /// Uppercase sorts before lowercase (`"A" < "a"`).
    Upper = 1,
    /// Lowercase sorts before uppercase (`"a" < "A"`).
    Lower = 2,
}

impl CaseFirst {
    /// Returns the `Intl.Collator` `caseFirst` option string.
    #[inline]
    pub const fn as_intl_str(self) -> &'static str {
        match self {
            Self::Default => "false",
            Self::Upper => "upper",
            Self::Lower => "lower",
        }
    }
}

mod sort_key;

pub use sort_key::sort_key;

/// Options controlling locale-aware string comparison (`Intl.Collator`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CollationOptions {
    /// Which Unicode levels (base, accent, case) distinguish strings.
    pub sensitivity: CollationSensitivity,
    /// When `true`, embedded ASCII digit runs compare numerically (`"item2" < "item10"`).
    pub numeric: bool,
    /// When `true`, punctuation and whitespace are skipped at primary comparison levels.
    pub ignore_punctuation: bool,
    /// Explicit uppercase vs lowercase tie-break preference.
    pub case_first: CaseFirst,
}

impl CollationOptions {
    /// Sets [`CollationSensitivity`].
    #[inline]
    pub const fn with_sensitivity(mut self, sensitivity: CollationSensitivity) -> Self {
        self.sensitivity = sensitivity;
        self
    }

    /// Enables or disables natural numeric comparison (`"item2" < "item10"`).
    #[inline]
    pub const fn with_numeric(mut self, numeric: bool) -> Self {
        self.numeric = numeric;
        self
    }

    /// Enables or disables punctuation skipping.
    #[inline]
    pub const fn with_ignore_punctuation(mut self, ignore: bool) -> Self {
        self.ignore_punctuation = ignore;
        self
    }

    /// Sets [`CaseFirst`] ordering.
    #[inline]
    pub const fn with_case_first(mut self, case_first: CaseFirst) -> Self {
        self.case_first = case_first;
        self
    }
}

/// Compares `a` and `b` according to `locale` and `opts` via [`NativeI18nBackend`].
#[inline]
pub fn compare_localized(
    locale: &LocaleId,
    a: &str,
    b: &str,
    opts: CollationOptions,
) -> Ordering {
    NativeI18nBackend.compare_localized(locale, a, b, opts)
}

/// Sorts `items` in-place according to `locale` and `opts` via [`NativeI18nBackend`].
pub fn sort_localized<T: AsRef<str>>(
    locale: &LocaleId,
    items: &mut [T],
    opts: CollationOptions,
) {
    items.sort_by(|a, b| compare_localized(locale, a.as_ref(), b.as_ref(), opts));
}

/// Zero-allocation, strictly total-ordered multi-level UCA + locale-tailored collation
/// (`de`, `sv`, `fi`, `es`, `pl`, `tr`, `az`, NFD combining marks, natural numeric sorting).
pub(crate) fn builtin_compare_localized(
    locale: &LocaleId,
    a: &str,
    b: &str,
    opts: CollationOptions,
) -> Ordering {
    let lang = locale.language();

    // Level 1: Primary (base letter / numeric value).
    let primary = compare_streams(
        TokenIter::new(lang, a, opts.ignore_punctuation, opts.numeric),
        TokenIter::new(lang, b, opts.ignore_punctuation, opts.numeric),
        compare_primary,
    );
    if primary != Ordering::Equal {
        return primary;
    }

    // Level 2: Secondary (diacritics / accents) for Accent & Variant sensitivity.
    if matches!(
        opts.sensitivity,
        CollationSensitivity::Accent | CollationSensitivity::Variant
    ) {
        let secondary = compare_streams(
            TokenIter::new(lang, a, opts.ignore_punctuation, opts.numeric),
            TokenIter::new(lang, b, opts.ignore_punctuation, opts.numeric),
            |x, y| x.accent.cmp(&y.accent),
        );
        if secondary != Ordering::Equal {
            return secondary;
        }
    }

    // Level 3: Tertiary (case) for Case & Variant sensitivity.
    if matches!(
        opts.sensitivity,
        CollationSensitivity::Case | CollationSensitivity::Variant
    ) {
        let upper_first = matches!(opts.case_first, CaseFirst::Upper);
        let tertiary = compare_streams(
            TokenIter::new(lang, a, opts.ignore_punctuation, opts.numeric),
            TokenIter::new(lang, b, opts.ignore_punctuation, opts.numeric),
            |x, y| {
                if upper_first {
                    y.is_upper.cmp(&x.is_upper)
                } else {
                    x.is_upper.cmp(&y.is_upper)
                }
            },
        );
        if tertiary != Ordering::Equal {
            return tertiary;
        }
    }

    // Level 4: Numeric leading-zero tie-break (shorter raw digit run first).
    if opts.numeric {
        let num_len = compare_streams(
            TokenIter::new(lang, a, opts.ignore_punctuation, opts.numeric),
            TokenIter::new(lang, b, opts.ignore_punctuation, opts.numeric),
            |x, y| x.num_len.cmp(&y.num_len),
        );
        if num_len != Ordering::Equal {
            return num_len;
        }
    }

    Ordering::Equal
}

#[derive(Debug, Clone, Copy)]
struct Token<'a> {
    /// Primary sort key (`NUMERIC_PRIMARY` for numeric runs; letters start at `0x1000`).
    primary: u32,
    /// Borrowed significant ASCII digits slice when this token is a numeric chunk (0-alloc).
    numeric: Option<&'a str>,
    num_len: usize,
    accent: u8,
    is_upper: bool,
}

const NUMERIC_PRIMARY: u32 = 0x0030;

/// Strictly antisymmetric and transitive primary comparison:
/// all tokens compare on `primary` first (`NUMERIC_PRIMARY == 0x0030` vs character primary),
/// and two numeric tokens (which share `primary == NUMERIC_PRIMARY`) compare numerically by
/// `(trimmed_len, trimmed_digits)`.
#[inline]
fn compare_primary(a: &Token<'_>, b: &Token<'_>) -> Ordering {
    match (a.numeric, b.numeric) {
        (Some(na), Some(nb)) => na.len().cmp(&nb.len()).then_with(|| na.cmp(nb)),
        _ => a.primary.cmp(&b.primary),
    }
}

#[inline]
fn compare_streams<'a>(
    mut ia: TokenIter<'a>,
    mut ib: TokenIter<'a>,
    cmp: impl Fn(&Token<'a>, &Token<'a>) -> Ordering,
) -> Ordering {
    loop {
        match (ia.next(), ib.next()) {
            (Some(x), Some(y)) => {
                let ord = cmp(&x, &y);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (None, None) => return Ordering::Equal,
        }
    }
}

struct TokenIter<'a> {
    lang: &'a str,
    rest: &'a str,
    ignore_punct: bool,
    numeric: bool,
    pending: Option<Token<'a>>,
}

impl<'a> TokenIter<'a> {
    #[inline]
    fn new(lang: &'a str, s: &'a str, ignore_punct: bool, numeric: bool) -> Self {
        Self {
            lang,
            rest: s,
            ignore_punct,
            numeric,
            pending: None,
        }
    }
}

impl<'a> Iterator for TokenIter<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(tok) = self.pending.take() {
            return Some(tok);
        }

        loop {
            let mut chars = self.rest.chars();
            let ch = chars.next()?;
            let after_ch = chars.as_str();

            if self.ignore_punct && (ch.is_ascii_punctuation() || ch.is_whitespace()) {
                self.rest = after_ch;
                continue;
            }

            if self.numeric && ch.is_ascii_digit() {
                let mut end = ch.len_utf8();
                for next in after_ch.chars() {
                    if next.is_ascii_digit() {
                        end += next.len_utf8();
                    } else {
                        break;
                    }
                }
                let raw = &self.rest[..end];
                self.rest = &self.rest[end..];
                let trimmed = raw.trim_start_matches('0');
                let sig = if trimmed.is_empty() { "0" } else { trimmed };
                return Some(Token {
                    primary: NUMERIC_PRIMARY,
                    numeric: Some(sig),
                    num_len: raw.len(),
                    accent: 0,
                    is_upper: false,
                });
            }

            self.rest = after_ch;

            // German `ß` / `ẞ` expands to two `'s'` tokens with secondary accent weight.
            if ch == 'ß' || ch == 'ẞ' {
                let is_upper = ch == 'ẞ';
                let s_tok = Token {
                    primary: base_weight('s'),
                    numeric: None,
                    num_len: 0,
                    accent: 10,
                    is_upper,
                };
                self.pending = Some(s_tok);
                return Some(s_tok);
            }

            // Fold ALL trailing NFD combining diacritics (`U+0300..=U+036F`) onto this base
            // character so stacked marks (e.g. Vietnamese `a\u{0302}\u{0301}`) are preserved.
            let mut nfd_accent: u8 = 0;
            let mut effective_ch = ch;
            let mut extra_marks: u8 = 0;
            while let Some(next_ch) = self.rest.chars().next() {
                if ('\u{0300}'..='\u{036F}').contains(&next_ch) {
                    if let Some(recomposed) = recompose_basic(effective_ch, next_ch) {
                        effective_ch = recomposed;
                    } else {
                        let w = combining_accent_weight(next_ch);
                        nfd_accent = nfd_accent.saturating_mul(10).saturating_add(w);
                        extra_marks = extra_marks.saturating_add(1);
                    }
                    self.rest = &self.rest[next_ch.len_utf8()..];
                } else {
                    break;
                }
            }

            let (primary, base_accent, is_upper) = decompose_latin(self.lang, effective_ch);
            let accent = if extra_marks > 0 {
                base_accent.saturating_mul(10).saturating_add(nfd_accent)
            } else if effective_ch != ch || base_accent != 0 {
                base_accent
            } else {
                nfd_accent
            };

            return Some(Token {
                primary,
                numeric: None,
                num_len: 0,
                accent,
                is_upper,
            });
        }
    }
}

#[inline]
const fn combining_accent_weight(ch: char) -> u8 {
    match ch {
        '\u{0300}' => 1, // grave
        '\u{0301}' => 2, // acute
        '\u{0302}' => 3, // circumflex
        '\u{0303}' => 4, // tilde
        '\u{0308}' => 5, // diaeresis
        '\u{030A}' => 6, // ring above
        '\u{0328}' => 7, // ogonek
        '\u{0307}' => 8, // dot above
        '\u{0327}' => 1, // cedilla
        '\u{030C}' => 1, // caron
        _ => 9,
    }
}

#[inline]
fn recompose_basic(base: char, comb: char) -> Option<char> {
    match (base, comb) {
        ('a', '\u{0300}') => Some('à'),
        ('A', '\u{0300}') => Some('À'),
        ('a', '\u{0301}') => Some('á'),
        ('A', '\u{0301}') => Some('Á'),
        ('a', '\u{0302}') => Some('â'),
        ('A', '\u{0302}') => Some('Â'),
        ('a', '\u{0303}') => Some('ã'),
        ('A', '\u{0303}') => Some('Ã'),
        ('a', '\u{0308}') => Some('ä'),
        ('A', '\u{0308}') => Some('Ä'),
        ('a', '\u{030A}') => Some('å'),
        ('A', '\u{030A}') => Some('Å'),
        ('a', '\u{0328}') => Some('ą'),
        ('A', '\u{0328}') => Some('Ą'),
        ('c', '\u{0301}') => Some('ć'),
        ('C', '\u{0301}') => Some('Ć'),
        ('c', '\u{0327}') => Some('ç'),
        ('C', '\u{0327}') => Some('Ç'),
        ('e', '\u{0300}') => Some('è'),
        ('E', '\u{0300}') => Some('È'),
        ('e', '\u{0301}') => Some('é'),
        ('E', '\u{0301}') => Some('É'),
        ('e', '\u{0302}') => Some('ê'),
        ('E', '\u{0302}') => Some('Ê'),
        ('e', '\u{0308}') => Some('ë'),
        ('E', '\u{0308}') => Some('Ë'),
        ('e', '\u{0328}') => Some('ę'),
        ('E', '\u{0328}') => Some('Ę'),
        ('g', '\u{0306}') => Some('ğ'),
        ('G', '\u{0306}') => Some('Ğ'),
        ('I', '\u{0307}') => Some('İ'),
        ('n', '\u{0301}') => Some('ń'),
        ('N', '\u{0301}') => Some('Ń'),
        ('n', '\u{0303}') => Some('ñ'),
        ('N', '\u{0303}') => Some('Ñ'),
        ('o', '\u{0301}') => Some('ó'),
        ('O', '\u{0301}') => Some('Ó'),
        ('o', '\u{0308}') => Some('ö'),
        ('O', '\u{0308}') => Some('Ö'),
        ('s', '\u{0301}') => Some('ś'),
        ('S', '\u{0301}') => Some('Ś'),
        ('s', '\u{0327}') => Some('ş'),
        ('S', '\u{0327}') => Some('Ş'),
        ('u', '\u{0308}') => Some('ü'),
        ('U', '\u{0308}') => Some('Ü'),
        ('z', '\u{0301}') => Some('ź'),
        ('Z', '\u{0301}') => Some('Ź'),
        ('z', '\u{0307}') => Some('ż'),
        ('Z', '\u{0307}') => Some('Ż'),
        _ => None,
    }
}

/// Primary base weight for ASCII lowercase letters (letters occupy `0x1000..`, strictly
/// above ASCII digits `0x0030` and punctuation, with stride 16 for locale tailorings).
#[inline]
const fn base_weight(lower_ascii: char) -> u32 {
    if lower_ascii.is_ascii_lowercase() {
        0x1000 + ((lower_ascii as u8 - b'a') as u32) * 16
    } else if lower_ascii.is_ascii_digit() {
        NUMERIC_PRIMARY
    } else {
        lower_ascii as u32
    }
}

fn decompose_latin(lang: &str, ch: char) -> (u32, u8, bool) {
    // Turkish/Azerbaijani dotted vs dotless I (`I`/`ı` < `i`/`İ`).
    if matches!(lang, "tr" | "az") {
        match ch {
            'ı' => return (base_weight('i') - 4, 0, false),
            'I' => return (base_weight('i') - 4, 0, true),
            'i' => return (base_weight('i'), 0, false),
            'İ' => return (base_weight('i'), 0, true),
            'ç' => return (base_weight('c') + 8, 0, false),
            'Ç' => return (base_weight('c') + 8, 0, true),
            'ğ' => return (base_weight('g') + 8, 0, false),
            'Ğ' => return (base_weight('g') + 8, 0, true),
            'ö' => return (base_weight('o') + 8, 0, false),
            'Ö' => return (base_weight('o') + 8, 0, true),
            'ş' => return (base_weight('s') + 8, 0, false),
            'Ş' => return (base_weight('s') + 8, 0, true),
            'ü' => return (base_weight('u') + 8, 0, false),
            'Ü' => return (base_weight('u') + 8, 0, true),
            _ => {}
        }
    }

    let is_upper = ch.is_uppercase();
    let lower = ch.to_lowercase().next().unwrap_or(ch);

    if matches!(lang, "sv" | "fi") {
        match lower {
            'å' => return (0x1000 + 26 * 16, 0, is_upper),
            'ä' => return (0x1000 + 27 * 16, 0, is_upper),
            'ö' => return (0x1000 + 28 * 16, 0, is_upper),
            _ => {}
        }
    }
    if lang == "es" && lower == 'ñ' {
        return (base_weight('n') + 8, 0, is_upper);
    }
    if lang == "pl" {
        match lower {
            'ą' => return (base_weight('a') + 8, 0, is_upper),
            'ć' => return (base_weight('c') + 8, 0, is_upper),
            'ę' => return (base_weight('e') + 8, 0, is_upper),
            'ł' => return (base_weight('l') + 8, 0, is_upper),
            'ń' => return (base_weight('n') + 8, 0, is_upper),
            'ó' => return (base_weight('o') + 8, 0, is_upper),
            'ś' => return (base_weight('s') + 8, 0, is_upper),
            'ź' => return (base_weight('z') + 4, 0, is_upper),
            'ż' => return (base_weight('z') + 8, 0, is_upper),
            _ => {}
        }
    }

    if lower.is_ascii_lowercase() {
        return (base_weight(lower), 0, is_upper);
    }

    let mapped: Option<(char, u8)> = match lower {
        'à' => Some(('a', 1)),
        'á' => Some(('a', 2)),
        'â' => Some(('a', 3)),
        'ã' => Some(('a', 4)),
        'ä' => Some(('a', 5)),
        'å' => Some(('a', 6)),
        'ą' => Some(('a', 7)),
        'ç' | 'ć' | 'č' => Some(('c', 1)),
        'ď' | 'đ' => Some(('d', 1)),
        'è' => Some(('e', 1)),
        'é' => Some(('e', 2)),
        'ê' => Some(('e', 3)),
        'ë' => Some(('e', 4)),
        'ę' | 'ě' => Some(('e', 5)),
        'ğ' => Some(('g', 1)),
        'ì' => Some(('i', 1)),
        'í' => Some(('i', 2)),
        'î' => Some(('i', 3)),
        'ï' => Some(('i', 4)),
        'ı' => Some(('i', 5)),
        'ł' => Some(('l', 1)),
        'ñ' | 'ń' | 'ň' => Some(('n', 1)),
        'ò' => Some(('o', 1)),
        'ó' => Some(('o', 2)),
        'ô' => Some(('o', 3)),
        'õ' => Some(('o', 4)),
        'ö' => Some(('o', 5)),
        'ø' => Some(('o', 6)),
        'ř' => Some(('r', 1)),
        'ś' | 'š' | 'ş' => Some(('s', 1)),
        'ť' => Some(('t', 1)),
        'ù' => Some(('u', 1)),
        'ú' => Some(('u', 2)),
        'û' => Some(('u', 3)),
        'ü' => Some(('u', 4)),
        'ů' => Some(('u', 5)),
        'ý' | 'ÿ' => Some(('y', 1)),
        'ź' | 'ż' | 'ž' => Some(('z', 1)),
        _ => None,
    };

    if let Some((base_ch, acc)) = mapped {
        (base_weight(base_ch), acc, is_upper)
    } else if lower.is_ascii_digit() {
        (u32::from(lower), 0, false)
    } else {
        (0x2000 + u32::from(lower), 0, is_upper)
    }
}
