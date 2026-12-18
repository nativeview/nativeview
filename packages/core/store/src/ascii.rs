//! Small string helpers: ASCII prefix matching for URI/scheme parsers and a fixed-capacity
//! stack string for allocation-free formatting.

/// Strips an ASCII case-insensitive `prefix` (URI scheme, MIME type) from `s`.
#[inline]
pub fn strip_prefix_ascii_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

/// Fixed-capacity UTF-8 string on the stack for allocation-free `write!` formatting. Output past
/// `N` bytes is dropped at a char boundary, so the contents always stay valid UTF-8.
#[derive(Debug, Clone, Copy)]
pub struct StackStr<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> Default for StackStr<N> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> StackStr<N> {
    /// An empty string.
    #[inline]
    pub const fn new() -> Self {
        Self { buf: [0; N], len: 0 }
    }

    /// The written text.
    #[inline]
    pub fn as_str(&self) -> &str {
        // Only whole chars of `&str`s are ever copied in.
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or_default()
    }

    /// Shortens the text to `len` bytes when `len` is a char boundary.
    #[inline]
    pub fn truncate(&mut self, len: usize) {
        if self.as_str().is_char_boundary(len) {
            self.len = len;
        }
    }
}

impl<const N: usize> core::fmt::Write for StackStr<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let mut take = s.len().min(N - self.len);
        while !s.is_char_boundary(take) {
            take -= 1;
        }
        self.buf[self.len..self.len + take].copy_from_slice(&s.as_bytes()[..take]);
        self.len += take;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::StackStr;
    use core::fmt::Write as _;

    #[test]
    fn stack_str_truncates_at_char_boundaries() {
        let mut s = StackStr::<5>::new();
        write!(s, "ab{}", 'é').unwrap();
        assert_eq!(s.as_str(), "abé");
        write!(s, "é").unwrap();
        assert_eq!(s.as_str(), "abé");
        write!(s, "z!").unwrap();
        assert_eq!(s.as_str(), "abéz");
        s.truncate(3);
        assert_eq!(s.as_str(), "abéz");
        s.truncate(2);
        assert_eq!(s.as_str(), "ab");
        s.truncate(9);
        assert_eq!(s.as_str(), "ab");
    }
}
