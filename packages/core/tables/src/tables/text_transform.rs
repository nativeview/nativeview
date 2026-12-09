//! CSS `text-transform` enum and zero-allocation UTF-8 text transformation helpers.

use std::borrow::Cow;

use nativeview_store::WordEnum;

/// Text case transformation (CSS `text-transform`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum TextTransform {
    /// Leave text casing unchanged (`text-transform: none`).
    #[default]
    None = 0,
    /// Convert all characters to uppercase (`text-transform: uppercase`).
    Uppercase = 1,
    /// Convert all characters to lowercase (`text-transform: lowercase`).
    Lowercase = 2,
    /// Uppercase the first alphanumeric character of each word (`text-transform: capitalize`).
    Capitalize = 3,
}

impl TextTransform {
    /// Appends `input` transformed according to `self` into `out` without intermediate `String`
    /// allocations.
    pub fn write_transformed(self, input: &str, out: &mut Vec<u8>) {
        match self {
            Self::None => out.extend_from_slice(input.as_bytes()),
            Self::Uppercase => {
                let mut buf = [0u8; 4];
                out.reserve(input.len());
                for ch in input.chars() {
                    for u in ch.to_uppercase() {
                        out.extend_from_slice(u.encode_utf8(&mut buf).as_bytes());
                    }
                }
            }
            Self::Lowercase => {
                let mut buf = [0u8; 4];
                out.reserve(input.len());
                for ch in input.chars() {
                    for l in ch.to_lowercase() {
                        out.extend_from_slice(l.encode_utf8(&mut buf).as_bytes());
                    }
                }
            }
            Self::Capitalize => {
                let mut buf = [0u8; 4];
                out.reserve(input.len());
                let mut at_word_start = true;
                for ch in input.chars() {
                    if ch.is_alphanumeric() {
                        if at_word_start {
                            for u in ch.to_uppercase() {
                                out.extend_from_slice(u.encode_utf8(&mut buf).as_bytes());
                            }
                            at_word_start = false;
                        } else {
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                    } else {
                        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        // Keep word-medial apostrophes (e.g. `don't`) inside the current word.
                        if ch != '\'' && ch != '\u{2019}' {
                            at_word_start = true;
                        }
                    }
                }
            }
        }
    }

    /// Returns `input` transformed according to `self`, borrowing without allocating for [`Self::None`].
    #[inline]
    pub fn apply_cow(self, input: &str) -> Cow<'_, str> {
        if matches!(self, Self::None) || input.is_empty() {
            return Cow::Borrowed(input);
        }
        let mut bytes = Vec::with_capacity(input.len());
        self.write_transformed(input, &mut bytes);
        // SAFETY: `write_transformed` only appends valid UTF-8 slices (`encode_utf8` / `input.as_bytes()`).
        Cow::Owned(String::from_utf8(bytes).expect("TextTransform emits valid UTF-8"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_transform_cases_and_zero_alloc_none() {
        assert!(matches!(TextTransform::None.apply_cow("hello"), Cow::Borrowed("hello")));
        assert_eq!(TextTransform::Uppercase.apply_cow("Hello, straße!"), "HELLO, STRASSE!");
        assert_eq!(TextTransform::Lowercase.apply_cow("HELLO ÜBER"), "hello über");
        assert_eq!(TextTransform::Capitalize.apply_cow("hello world"), "Hello World");
        assert_eq!(TextTransform::Capitalize.apply_cow("hello-world don't 'quoted'"), "Hello-World Don't 'Quoted'");
        assert_eq!(TextTransform::Capitalize.apply_cow("café au lait"), "Café Au Lait");
        assert_eq!(TextTransform::Capitalize.apply_cow("123abc foo"), "123abc Foo");
    }
}
