//! Little-endian values at a byte offset, for formats read by position (tables of contents, file
//! trailers, relocated constants). A format read front to back uses [`ByteReader`](crate::ByteReader).

macro_rules! read_at {
    ($($name:ident: $ty:ident),+) => {$(
        #[doc = concat!("The little-endian `", stringify!($ty), "` at byte `at` of `bytes`, or `None` when it does not fit.")]
        #[inline]
        #[must_use]
        pub const fn $name(bytes: &[u8], at: usize) -> Option<$ty> {
            let Some((_, tail)) = bytes.split_at_checked(at) else { return None };
            match tail.first_chunk() {
                Some(raw) => Some($ty::from_le_bytes(*raw)),
                None => None,
            }
        }
    )+};
}

read_at!(read_u16_at: u16, read_u32_at: u32, read_u64_at: u64);

/// Decodes a non-empty byte slice of whole little-endian `u32` words, or `None` for any other length.
#[must_use]
pub fn words_from_le_bytes(bytes: &[u8]) -> Option<Vec<u32>> {
    let (words, rest) = bytes.as_chunks::<4>();
    if words.is_empty() || !rest.is_empty() {
        return None;
    }
    Some(words.iter().map(|word| u32::from_le_bytes(*word)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_at_an_offset_are_bounds_checked() {
        let bytes: [u8; 9] = [1, 2, 3, 4, 5, 6, 7, 8, 9];
        assert_eq!(read_u16_at(&bytes, 0), Some(0x0201));
        assert_eq!(read_u16_at(&bytes, 7), Some(0x0908));
        assert_eq!(read_u16_at(&bytes, 8), None);
        assert_eq!(read_u32_at(&bytes, 5), Some(0x0908_0706));
        assert_eq!(read_u32_at(&bytes, 6), None);
        assert_eq!(read_u64_at(&bytes, 1), Some(0x0908_0706_0504_0302));
        assert_eq!(read_u64_at(&bytes, 2), None);
        for at in [9, 10, usize::MAX - 1, usize::MAX] {
            assert_eq!(read_u16_at(&bytes, at), None, "{at}");
            assert_eq!(read_u64_at(&bytes, at), None, "{at}");
        }
        assert_eq!(read_u32_at(&[], 0), None);
    }

    #[test]
    fn words_need_a_non_empty_multiple_of_four() {
        assert_eq!(words_from_le_bytes(&[1, 0, 0, 0, 0, 0, 0, 2]), Some(vec![1, 0x0200_0000]));
        for len in [0, 1, 3, 5, 7] {
            assert_eq!(words_from_le_bytes(&vec![0; len]), None, "{len}");
        }
    }
}
