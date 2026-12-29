//! Static character classification tables and UAX #14 / JIS X 4051 kinsoku-shori + Japanese /
//! Chinese phrase-boundary scoring helpers for [`super::cjk_break`].

/// Coarse script/punctuation class used for CJK phrase-boundary scoring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Kanji,
    Hiragana,
    Katakana,
    Hangul,
    OpeningPunct,
    ClosingPunct,
    ClausePunct,
    Space,
    LatinOrDigit,
    Other,
}

/// Returns `true` when `ch` is a Unicode variation selector (VS1–VS16, IVS VS17–VS256),
/// combining diacritical/kana voiced mark, or zero-width joiner/non-joiner that attaches to the
/// preceding base character.
#[inline]
pub(crate) const fn is_combining_or_variation_selector(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0300..=0x036F     // Combining Diacritical Marks
        | 0x1AB0..=0x1AFF   // Combining Diacritical Marks Extended
        | 0x1DC0..=0x1DFF   // Combining Diacritical Marks Supplement
        | 0x200C..=0x200D   // ZWNJ / ZWJ
        | 0x20D0..=0x20FF   // Combining Diacritical Marks for Symbols
        | 0x3099..=0x309A   // Combining Katakana-Hiragana Voiced / Semi-Voiced Sound Mark
        | 0xFE00..=0xFE0F   // Variation Selectors (VS1–VS16)
        | 0xFE20..=0xFE2F   // Combining Half Marks
        | 0xE0100..=0xE01EF // Variation Selectors Supplement (IVS)
    )
}

/// Resolves the base scalar of the grapheme cluster immediately preceding the end of `prefix`,
/// skipping trailing variation selectors and combining marks.
#[inline]
pub(crate) fn base_char_before(prefix: &str) -> Option<char> {
    let mut last = None;
    for ch in prefix.chars().rev() {
        if last.is_none() {
            last = Some(ch);
        }
        if !is_combining_or_variation_selector(ch) {
            return Some(ch);
        }
    }
    last
}

/// Returns `true` when `ch` is a CJK ideograph, Kana, Hangul, or fullwidth/CJK punctuation mark.
#[inline]
pub const fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x11FF   // Hangul Jamo
        | 0x2E80..=0x303F // CJK Radicals, Kangxi, Symbols & Punctuation
        | 0x3040..=0x30FF // Hiragana & Katakana
        | 0x3100..=0x312F // Bopomofo
        | 0x3190..=0x31FF // Kanbun & Katakana Phonetic Extensions
        | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
        | 0x4E00..=0x9FFF // CJK Unified Ideographs
        | 0xAC00..=0xD7AF // Hangul Syllables
        | 0xF900..=0xFAFF // CJK Compatibility Ideographs
        | 0xFE10..=0xFE1F // Vertical Forms
        | 0xFE30..=0xFE4F // CJK Compatibility Forms
        | 0xFF01..=0xFF60 // Fullwidth ASCII & Punctuation
        | 0xFF61..=0xFF9F // Halfwidth CJK Punctuation & Katakana
        | 0x20000..=0x2EE5F // CJK Unified Ideographs Extensions B–F
    )
}

/// Fast check whether `text` contains any CJK character (O(1) ASCII short-circuit).
#[inline]
pub fn contains_cjk(text: &str) -> bool {
    !text.is_ascii() && text.chars().any(is_cjk_char)
}

/// Returns `true` when `ch` is forbidden at the **start** of a line (JIS X 4051 gyōtō kinsoku /
/// UAX #14 CL, CP, EX, NS, IN): closing brackets, stops, commas, small kana, prolonged sound
/// marks, iteration marks, and postfix units.
#[inline]
pub const fn is_kinsoku_no_start(ch: char) -> bool {
    matches!(
        ch,
        // Closing brackets & quotes (JIS X 4051 cl-02 / UAX #14 CL, CP)
        '）' | '〕' | '］' | '｝' | '〉' | '》' | '」' | '』' | '】' | '｠' | '〙' | '〗'
        | '»' | '’' | '”' | ')' | ']' | '}'
        // Sentence/clause punctuation & middle dots (cl-03..cl-07)
        | '、' | '。' | '，' | '．' | '！' | '？' | '：' | '；' | '・'
        | ',' | '.' | '!' | '?' | ':' | ';'
        // Iteration marks & prolonged sound / dashes / ellipsis (cl-08..cl-10)
        | 'ヽ' | 'ヾ' | 'ゝ' | 'ゞ' | '々' | '〻'
        | 'ー' | '〜' | '～' | '‐' | '–' | '—' | '―' | '…' | '‥'
        // Small Hiragana & Katakana (拗音・促音, cl-11)
        | 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'っ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ' | 'ゕ' | 'ゖ'
        | 'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ' | 'ッ' | 'ャ' | 'ュ' | 'ョ' | 'ヮ' | 'ヵ' | 'ヶ'
        | '\u{31F0}'..='\u{31FF}'
        // Halfwidth CJK closing / small kana / voiced marks
        | '｡' | '｣' | '､' | '･' | 'ｰ' | 'ﾞ' | 'ﾟ' | '\u{FF67}'..='\u{FF6F}'
        // Postfix units / percent
        | '%' | '％' | '℃' | '℉' | '°' | '′' | '″'
    )
}

/// Returns `true` when `ch` is forbidden at the **end** of a line (JIS X 4051 gyōmatsu kinsoku /
/// UAX #14 OP): opening brackets, opening quotes, and prefix currency/postal signs.
#[inline]
pub const fn is_kinsoku_no_end(ch: char) -> bool {
    matches!(
        ch,
        '（' | '〔' | '［' | '｛' | '〈' | '《' | '「' | '『' | '【' | '｟' | '〘' | '〖'
        | '«' | '‘' | '“' | '(' | '[' | '{' | '｢'
        | '￥' | '＄' | '＃' | '〒' | '№'
    )
}

/// Returns `true` when `prev` and `next` form an inseparable pair (JIS X 4051 cl-08, e.g. `……`, `——`).
#[inline]
pub const fn is_inseparable_pair(prev: char, next: char) -> bool {
    matches!(
        (prev, next),
        ('—', '—') | ('―', '―') | ('…', '…') | ('‥', '‥')
    )
}

#[inline]
const fn is_non_breaking_space(ch: char) -> bool {
    matches!(ch, '\u{00A0}' | '\u{202F}' | '\u{2007}' | '\u{FEFF}')
}

#[inline]
const fn is_soft_space(ch: char) -> bool {
    (ch == ' ' || ch == '\t' || ch == '\u{3000}') && !is_non_breaking_space(ch)
}

#[inline]
const fn is_clause_punct(ch: char) -> bool {
    matches!(ch, '。' | '、' | '！' | '？' | '，' | '；' | '：' | '.' | ',' | '!' | '?' | ';' | ':')
}

#[inline]
const fn is_closing_bracket(ch: char) -> bool {
    matches!(
        ch,
        '）' | '〕' | '］' | '｝' | '〉' | '》' | '」' | '』' | '】' | '｠' | '〙' | '〗'
        | '»' | '’' | '”' | ')' | ']' | '}' | '｣'
    )
}

#[inline]
const fn is_opening_bracket(ch: char) -> bool {
    matches!(
        ch,
        '（' | '〔' | '［' | '｛' | '〈' | '《' | '「' | '『' | '【' | '｟' | '〘' | '〖'
        | '«' | '‘' | '“' | '(' | '[' | '{' | '｢'
    )
}

#[inline]
const fn is_ja_particle_after(ch: char) -> bool {
    matches!(
        ch,
        'は' | 'が' | 'を' | 'に' | 'で' | 'と' | 'の' | 'へ' | 'も' | 'や'
        | 'か' | 'ね' | 'よ' | 'な' | 'て' | 'ば' | 'わ' | 'り' | 'る' | 'た' | 'だ'
    )
}

#[inline]
const fn is_zh_break_after(ch: char) -> bool {
    matches!(
        ch,
        '的' | '了' | '着' | '过' | '吗' | '呢' | '吧' | '啊'
        | '和' | '与' | '及' | '或' | '而' | '但' | '并'
        | '在' | '是' | '为' | '把' | '被' | '给' | '从' | '向' | '到' | '将' | '以'
    )
}

#[inline]
const fn is_zh_break_before(ch: char) -> bool {
    matches!(
        ch,
        '和' | '与' | '或' | '但' | '并' | '在' | '是' | '为' | '把' | '被'
        | '给' | '从' | '向' | '到' | '将' | '以' | '也' | '都' | '就' | '很' | '更' | '最'
    )
}

#[inline]
fn classify_char(ch: char) -> CharClass {
    if is_soft_space(ch) {
        return CharClass::Space;
    }
    if is_opening_bracket(ch) {
        return CharClass::OpeningPunct;
    }
    if is_closing_bracket(ch) {
        return CharClass::ClosingPunct;
    }
    if is_clause_punct(ch) {
        return CharClass::ClausePunct;
    }
    match ch as u32 {
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2EE5F | 0x3005 => {
            CharClass::Kanji
        }
        0x3040..=0x309F => CharClass::Hiragana,
        0x30A0..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => CharClass::Katakana,
        0xAC00..=0xD7AF | 0x1100..=0x11FF => CharClass::Hangul,
        _ if ch.is_alphanumeric() => CharClass::LatinOrDigit,
        _ => CharClass::Other,
    }
}

/// Returns `true` when a soft line break is legally permitted between `prev` and `next` under
/// UAX #14 / JIS X 4051 kinsoku-shori rules (while keeping contiguous Latin/ASCII words intact).
#[inline]
pub fn can_break_between(prev: char, next: char) -> bool {
    if is_combining_or_variation_selector(next)
        || is_kinsoku_no_end(prev)
        || is_kinsoku_no_start(next)
        || is_inseparable_pair(prev, next)
        || is_non_breaking_space(prev)
        || is_non_breaking_space(next)
    {
        return false;
    }
    if is_soft_space(prev) || prev.is_whitespace() {
        return true;
    }
    if !is_cjk_char(prev) && !is_cjk_char(next) {
        // Keep contiguous Latin/ASCII words and numbers intact; allow breaks after hyphen/slash.
        return matches!(prev, '-' | '/');
    }
    true
}

/// Scores a candidate soft line break at UTF-8 `byte_idx` inside `text`.
///
/// Resolves `prev` to the base scalar of the preceding grapheme cluster (skipping trailing
/// variation selectors and combining marks). Returns `None` when breaking at `byte_idx` is
/// invalid or prohibited by kinsoku-shori / Latin word integrity; otherwise a penalty in `0..=100`.
pub fn cjk_break_penalty(text: &str, byte_idx: usize) -> Option<u16> {
    if byte_idx == 0 || byte_idx >= text.len() || !text.is_char_boundary(byte_idx) {
        return None;
    }
    let prev = base_char_before(&text[..byte_idx])?;
    let next = text[byte_idx..].chars().next()?;
    if !can_break_between(prev, next) {
        return None;
    }

    let pc = classify_char(prev);
    let nc = classify_char(next);

    if pc == CharClass::Space || prev.is_whitespace() {
        return Some(0);
    }
    if pc == CharClass::ClausePunct {
        return Some(2);
    }
    if pc == CharClass::ClosingPunct {
        return Some(5);
    }
    if nc == CharClass::OpeningPunct {
        return Some(8);
    }

    let score = match (pc, nc) {
        (CharClass::Hiragana, CharClass::Kanji | CharClass::Katakana | CharClass::LatinOrDigit) => {
            if is_ja_particle_after(prev) { 10 } else { 14 }
        }
        (CharClass::Kanji, CharClass::Hiragana) => 76,
        (CharClass::Katakana, CharClass::Hiragana) => {
            if is_ja_particle_after(next) { 68 } else { 32 }
        }
        (CharClass::LatinOrDigit, CharClass::Hiragana) => {
            if is_ja_particle_after(next) { 66 } else { 24 }
        }
        (CharClass::LatinOrDigit, CharClass::Kanji | CharClass::Katakana | CharClass::Hangul)
        | (CharClass::Kanji | CharClass::Katakana | CharClass::Hangul, CharClass::LatinOrDigit) => 15,
        (CharClass::Katakana, CharClass::Kanji) => 18,
        (CharClass::Kanji, CharClass::Katakana) => 22,
        (CharClass::Katakana, CharClass::Katakana) => 85,
        (CharClass::Hiragana, CharClass::Hiragana) => {
            if is_ja_particle_after(prev) { 42 } else { 72 }
        }
        (CharClass::Kanji, CharClass::Kanji) => {
            if is_zh_break_after(prev) {
                14
            } else if is_zh_break_before(next) {
                20
            } else {
                kanji_compound_penalty(text, byte_idx)
            }
        }
        (CharClass::Hangul, CharClass::Hangul) => 60,
        _ if matches!(prev, '-' | '/') => 12,
        _ => 30,
    };
    Some(score)
}

/// Prefers 2-character compound boundaries over 1-character orphan splits inside pure-kanji runs.
fn kanji_compound_penalty(text: &str, byte_idx: usize) -> u16 {
    let mut before = 0usize;
    for ch in text[..byte_idx].chars().rev() {
        if is_combining_or_variation_selector(ch) {
            continue;
        }
        if classify_char(ch) == CharClass::Kanji {
            before += 1;
            if before >= 6 { break; }
        } else {
            break;
        }
    }
    let mut after = 0usize;
    for ch in text[byte_idx..].chars() {
        if is_combining_or_variation_selector(ch) {
            continue;
        }
        if classify_char(ch) == CharClass::Kanji {
            after += 1;
            if after >= 6 { break; }
        } else {
            break;
        }
    }
    if before == 1 || after == 1 {
        70
    } else if before.is_multiple_of(2) {
        52
    } else {
        64
    }
}
