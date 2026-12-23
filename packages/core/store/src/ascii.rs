//! Fixed-capacity stack string for allocation-free formatting.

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
        // SAFETY: `self.buf[..self.len]` is only ever populated by `Write::write_str`, which
        // copies prefixes of valid `&str`s ending on char boundaries, and `truncate` only shrinks
        // `self.len` to a char boundary.
        unsafe { core::str::from_utf8_unchecked(&self.buf[..self.len]) }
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
