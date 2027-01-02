//! The CSS `font-display` strategies, for every writer of an `@font-face` rule.

use core::fmt;

/// CSS `font-display` strategy of an `@font-face` rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontDisplay {
    /// The browser decides.
    Auto,
    /// Hides the text for a short time, then swaps the font in whenever it arrives.
    Block,
    /// Shows a fallback at once and swaps the font in whenever it arrives.
    Swap,
    /// Shows a fallback at once and swaps the font in only if it arrives soon.
    Fallback,
    /// Uses the font only if it is there right away.
    Optional,
}

impl FontDisplay {
    /// Every strategy, in the order of the CSS specification.
    pub const ALL: [Self; 5] = [Self::Auto, Self::Block, Self::Swap, Self::Fallback, Self::Optional];

    /// Parses a CSS keyword (ASCII case-insensitive, surrounding whitespace ignored).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        Self::ALL
            .into_iter()
            .find(|d| trimmed.eq_ignore_ascii_case(d.as_str()))
            .ok_or_else(|| {
                let known = Self::ALL.map(Self::as_str).join(", ");
                format!("invalid font-display '{trimmed}' (expected one of: {known})")
            })
    }

    /// The CSS keyword.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Block => "block",
            Self::Swap => "swap",
            Self::Fallback => "fallback",
            Self::Optional => "optional",
        }
    }
}

impl fmt::Display for FontDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::FontDisplay;

    #[test]
    fn every_keyword_reads_back_and_others_name_the_known_ones() {
        for d in FontDisplay::ALL {
            assert_eq!(FontDisplay::parse(d.as_str()), Ok(d));
            assert_eq!(FontDisplay::parse(&format!(" {} ", d.as_str().to_uppercase())), Ok(d));
        }
        assert_eq!(
            FontDisplay::parse("never").unwrap_err(),
            "invalid font-display 'never' (expected one of: auto, block, swap, fallback, optional)"
        );
        assert!(FontDisplay::parse("").is_err());
    }
}
