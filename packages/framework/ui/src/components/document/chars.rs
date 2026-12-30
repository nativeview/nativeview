//! Character classes that decide how wide text is and where it may break.

/// Returns `true` for East Asian Wide / Fullwidth ideographs, Kana, Hangul, CJK punctuation, and
/// pictographic Emoji that occupy ~1.0 em rather than narrow Latin advance widths.
#[inline]
pub(crate) fn is_wide_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x115F
            | 0x231A..=0x231B
            | 0x2329..=0x232A
            | 0x2600..=0x27BF
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    )
}

/// Whitespace a line may break at: all of it except the no-break spaces.
#[inline]
pub(crate) fn is_breaking_space(ch: char) -> bool {
    ch.is_whitespace() && !matches!(ch, '\u{A0}' | '\u{2007}' | '\u{202F}')
}

/// The `Default_Ignorable_Code_Point` property: format controls, joiners and variation selectors.
/// Without a glyph of its own, such a character prints nothing instead of a missing-glyph box.
#[inline]
pub(crate) fn is_default_ignorable(ch: char) -> bool {
    matches!(
        ch,
        '\u{AD}'
            | '\u{34F}'
            | '\u{61C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFF8}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// Canonical composition (NFC), for the letters of Western European languages: the ones
/// `WinAnsiEncoding` has.
pub(crate) fn compose(base: char, mark: char) -> Option<char> {
    let (bases, composed) = match mark {
        '\u{300}' => ("AEIOUaeiou", "ÀÈÌÒÙàèìòù"),
        '\u{301}' => ("AEIOUYaeiouy", "ÁÉÍÓÚÝáéíóúý"),
        '\u{302}' => ("AEIOUaeiou", "ÂÊÎÔÛâêîôû"),
        '\u{303}' => ("ANOano", "ÃÑÕãñõ"),
        '\u{308}' => ("AEIOUYaeiouy", "ÄËÏÖÜŸäëïöüÿ"),
        '\u{30A}' => ("Aa", "Åå"),
        '\u{30C}' => ("SZsz", "ŠŽšž"),
        '\u{327}' => ("Cc", "Çç"),
        _ => return None,
    };
    let at = bases.chars().position(|b| b == base)?;
    composed.chars().nth(at)
}

/// The characters of `text`, with an accent joined to its letter where `has` knows the joined one.
/// Fonts draw a separate accent beside the letter unless a shaper places it.
pub(crate) fn join_accents(text: &str, has: impl Fn(char) -> bool) -> impl Iterator<Item = char> {
    let mut chars = text.chars().peekable();
    std::iter::from_fn(move || {
        let base = chars.next()?;
        let joined = chars.peek().and_then(|&mark| compose(base, mark));
        let Some(joined) = joined.filter(|&ch| has(ch)) else {
            return Some(base);
        };
        chars.next();
        Some(joined)
    })
}
