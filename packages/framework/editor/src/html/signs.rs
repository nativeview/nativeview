//! Signs that a program writes as other letters: fonts of signs, small raised letters, and numbers
//! of lists.

/// A font whose letters are signs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Signs {
    Symbol,
    Wingdings,
}

/// What the letters of a font show: a letter, then its sign.
const SYMBOL: &str = "AΑBΒCΧDΔEΕFΦGΓHΗIΙJϑKΚLΛMΜNΝOΟPΠQΘRΡSΣTΤUΥVςWΩXΞYΨZΖ\
    aαbβcχdδeεfφgγhηiιjϕkκlλmμnνoοpπqθrρsσtτuυvϖwωxξyψzζ\
    £≤³≥¹≠»≈´×¸÷¥∞®→¬←«↔Þ⇒Û⇔Ü⇐·•Î∈Ö√å∑¶∂ò∫¢′Ç∩È∪Æ∅";
const WINGDINGS: &str = "J☺K😐L☹l●n■o□q❑u◆v❖§▪¨◻Ø➢ß←à→á↑â↓ç←è➔ï⇦ð⇨ó⇔û✗ü✓ý☒þ☑(☎*✉F☞";

const DIGITS: &str = "0123456789+-−=() ";
const RAISED: &str = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁻⁼⁽⁾ ";
const LOWERED: &str = "₀₁₂₃₄₅₆₇₈₉₊₋₋₌₍₎ ";

impl Signs {
    /// The font a `font-family` begins with.
    pub(super) fn of(family: &str) -> Option<Self> {
        let first = family.split(',').next().unwrap_or_default();
        let first = first.trim().trim_matches(['"', '\'']);
        if first.eq_ignore_ascii_case("symbol") {
            Some(Self::Symbol)
        } else if first.eq_ignore_ascii_case("wingdings") {
            Some(Self::Wingdings)
        } else {
            None
        }
    }

    /// What a letter shows. `is_sign` says that a plain letter is meant as a sign too, not only one
    /// from the range that these fonts have for themselves.
    pub(super) fn show(self, letter: char, is_sign: bool) -> char {
        let own = matches!(letter, '\u{f020}'..='\u{f0ff}');
        if !own && !is_sign {
            return letter;
        }
        let code = u32::from(letter) - if own { 0xf000 } else { 0 };
        let plain = char::from_u32(code).unwrap_or(letter);
        let signs = match self {
            Self::Symbol => SYMBOL,
            Self::Wingdings => WINGDINGS,
        };
        let mut pairs = signs.chars();
        while let Some((from, to)) = pairs.next().zip(pairs.next()) {
            if from == plain {
                return to;
            }
        }
        letter
    }
}

/// Raised or lowered numbers as letters of their own: without them "10²" would read "102". `None` if
/// one of the letters has no such form.
pub(super) fn small(text: &str, raised: bool) -> Option<String> {
    let forms = if raised { RAISED } else { LOWERED };
    let small = |c: char| {
        let at = DIGITS.chars().position(|digit| digit == c)?;
        forms.chars().nth(at)
    };
    text.chars().map(small).collect()
}

/// How the items of a list are numbered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Numbers {
    Decimal,
    Alpha { upper: bool },
    Roman { upper: bool },
}

impl Numbers {
    /// From `type="a"` or `list-style-type: lower-alpha`. `None`: something else.
    pub(super) fn of(name: &str) -> Option<Self> {
        Some(match name {
            "1" | "decimal" => Self::Decimal,
            "a" | "lower-alpha" | "lower-latin" => Self::Alpha { upper: false },
            "A" | "upper-alpha" | "upper-latin" => Self::Alpha { upper: true },
            "i" | "lower-roman" => Self::Roman { upper: false },
            "I" | "upper-roman" => Self::Roman { upper: true },
            _ => return None,
        })
    }

    /// What stands in front of item `number`: "3.", "c.", "iii.".
    pub(super) fn marker(self, number: u32) -> String {
        let (text, upper) = match self {
            Self::Alpha { upper } if number > 0 => (alpha(number), upper),
            Self::Roman { upper } if (1..4000).contains(&number) => (roman(number), upper),
            _ => (number.to_string(), false),
        };
        format!("{}.", if upper { text.to_uppercase() } else { text })
    }
}

fn alpha(mut number: u32) -> String {
    let mut letters = Vec::new();
    while number > 0 {
        number -= 1;
        letters.push(char::from(b'a' + (number % 26) as u8));
        number /= 26;
    }
    letters.iter().rev().collect()
}

fn roman(mut number: u32) -> String {
    const STEPS: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for (value, letters) in STEPS {
        while number >= value {
            out.push_str(letters);
            number -= value;
        }
    }
    out
}

/// Whether the marker of an item counts or names it: "1.", "a)", "1.2". A bullet is one sign, in
/// some fonts a small letter.
pub(super) fn is_number(marker: &str) -> bool {
    let mut letters = marker.chars();
    match (letters.next(), letters.next()) {
        (Some(only), None) => only.is_ascii_digit() || only.is_ascii_uppercase(),
        _ => marker.contains(char::is_alphanumeric),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_lists_write_them() {
        let upper = false;
        let shown = |numbers: Numbers| [1, 4, 26, 27, 703].map(|n| numbers.marker(n));
        assert_eq!(
            shown(Numbers::Alpha { upper }),
            ["a.", "d.", "z.", "aa.", "aaa."]
        );
        assert_eq!(
            shown(Numbers::Roman { upper }),
            ["i.", "iv.", "xxvi.", "xxvii.", "dcciii."]
        );
        assert_eq!(Numbers::Roman { upper: true }.marker(1994), "MCMXCIV.");
        // Where the letters end, browsers count on in digits.
        assert_eq!(Numbers::Alpha { upper }.marker(0), "0.");
        assert_eq!(Numbers::Roman { upper }.marker(4000), "4000.");
    }

    #[test]
    fn every_letter_of_a_font_has_one_sign() {
        for signs in [SYMBOL, WINGDINGS] {
            let letters: Vec<char> = signs.chars().step_by(2).collect();
            assert_eq!(signs.chars().count(), letters.len() * 2);
            for (ix, letter) in letters.iter().enumerate() {
                assert!(!letters[..ix].contains(letter), "{letter}");
            }
        }
        assert_eq!(DIGITS.chars().count(), RAISED.chars().count());
        assert_eq!(DIGITS.chars().count(), LOWERED.chars().count());
    }

    #[test]
    fn bullets_are_no_numbers() {
        for bullet in ["·", "o", "§", "•", "–", "Ø", "ü", "v", ""] {
            assert!(!is_number(bullet), "{bullet}");
        }
        for number in ["1", "1.", "A", "a)", "(iv)", "§ 1", "1.2.3", "Part A"] {
            assert!(is_number(number), "{number}");
        }
    }
}
