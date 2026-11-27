//! Deterministic seeded fuzzing: `tokenize -> RsxIndex::build -> classify` never panics on
//! arbitrary UTF-8, truncated or adversarial `rsx!` input.

use super::super::cache::Baseline;
use super::super::fixture::synthetic_rsx_source;
use super::super::lexer::{Lex, tokenize};
use super::super::parser::RsxIndex;

/// `xorshift64*`: dependency-free and reproducible.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }

    /// A char boundary of `s`.
    fn boundary(&mut self, s: &str) -> usize {
        let mut at = self.below(s.len() + 1);
        while !s.is_char_boundary(at) {
            at -= 1;
        }
        at
    }
}

const FRAGMENTS: &[&str] = &[
    "rsx!",
    "{",
    "}",
    "(",
    ")",
    "[",
    "]",
    "view",
    "text",
    "Card",
    "ui::view",
    "test_id",
    ":",
    "::",
    ",",
    ";",
    "\"a\"",
    "\"{x}\"",
    "\"\"",
    "r#\"q\"#",
    "r#",
    "'",
    "'a",
    "'ä",
    "'α",
    "'—",
    "'✓",
    "ä",
    "α",
    "✓",
    "—",
    "é",
    "8.0",
    "-",
    "+",
    "0xfe",
    "1e",
    "1e-",
    "/*",
    "*/",
    "//",
    "\n",
    " ",
    "\t",
    "if",
    "else",
    "for",
    "in",
    "let",
    "=",
    "==",
    "match",
    "=>",
    "padding",
    "opacity",
    "style",
    "\\",
    "\"",
    "b'",
    "b\"",
    "c\"",
    "'\\",
    "\\x",
    "\\u{",
    "#",
    "!",
    "&&",
    "..=",
    "1_000u8",
    "\u{00A0}",
    "\u{FEFF}",
    "𝔘",
    "\"\\xé0\"",
    "\"\\q\"",
];

fn exercise(old: &str, new: &str) {
    if let Ok(tokens) = tokenize(old) {
        let lex = Lex::new(old, &tokens);
        let index = RsxIndex::build(lex);
        assert!(index.spans.windows(2).all(|w| w[0].end <= w[1].start));
    }
    let mut baseline = Baseline::new(old.to_owned());
    let _ = baseline.classify("fuzz.rs", new, 1);
    let _ = baseline.diff("fuzz.rs", new, 2);
    let _ = baseline.diff("fuzz.rs", old, 3);
}

#[test]
fn random_fragment_soup_never_panics() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..4_000 {
        let soup = |rng: &mut Rng| {
            let n = rng.below(48);
            (0..n).map(|_| rng.pick(FRAGMENTS)).collect::<String>()
        };
        let (a, b) = (soup(&mut rng), soup(&mut rng));
        exercise(&a, &b);
        exercise(&a, &a);
    }
}

#[test]
fn truncated_and_mutated_real_rsx_never_panics() {
    let base = synthetic_rsx_source(120);
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    for _ in 0..1_500 {
        let mut mutated = base.clone();
        for _ in 0..1 + rng.below(3) {
            match rng.below(3) {
                0 => mutated.truncate(rng.boundary(&mutated)),
                1 => {
                    let at = rng.boundary(&mutated);
                    mutated.insert_str(at, rng.pick(FRAGMENTS));
                }
                _ => {
                    let start = rng.boundary(&mutated);
                    let end = start + rng.boundary(&mutated[start..]).min(64);
                    let end = (start..=end)
                        .rev()
                        .find(|&e| mutated.is_char_boundary(e))
                        .unwrap_or(start);
                    mutated.replace_range(start..end, "");
                }
            }
        }
        exercise(&base, &mutated);
        exercise(&mutated, &base);
    }
}
