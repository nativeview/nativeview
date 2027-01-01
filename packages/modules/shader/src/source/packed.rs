//! Compressed form of a [`ShaderSource`]: the words of its flat resource, little endian, as one
//! zlib stream. The targets of a shader say the same thing in six languages, so together they
//! take less than a quarter of their size.

use nativeview_codec::raster::inflate_zlib_bounded;
use nativeview_store::FlatResource;

use super::{ShaderSource, ShaderSourceView};

impl ShaderSource {
    /// Inflates a source that `shader!` or `include_shader!` packed from `word_count` words.
    ///
    /// Returns `None` unless the stream is intact, has exactly that length, and holds a valid
    /// source.
    #[doc(hidden)]
    #[must_use]
    pub fn unpack(packed: &[u8], word_count: usize) -> Option<Self> {
        let byte_count = word_count.checked_mul(4)?;
        let bytes = inflate_zlib_bounded(packed, byte_count).ok()?;
        if bytes.len() != byte_count {
            return None;
        }
        let words: Vec<u32> =
            bytes.as_chunks::<4>().0.iter().map(|chunk| u32::from_le_bytes(*chunk)).collect();
        Self::validate(&words).then(|| ShaderSourceView(&words).to_owned())
    }
}

#[cfg(test)]
mod tests {
    use nativeview_codec::raster::deflate_zlib_fixed_lz77;

    use super::*;

    fn words(source: &ShaderSource) -> Vec<u32> {
        let mut words = Vec::new();
        assert!(source.write_words(&mut words));
        words
    }

    fn pack(words: &[u32]) -> Vec<u8> {
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        deflate_zlib_fixed_lz77(&bytes)
    }

    fn sksl() -> ShaderSource {
        ShaderSource::sksl("half4 main(float2 p) { return half4(1.0); } // \u{e4}\u{1f308}")
    }

    fn spirv_and_text() -> ShaderSource {
        sksl()
            .with_wgsl("@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }")
            .with_spirv(vec![0x0723_0203, 0x0001_0000, 0, 1, 0])
    }

    #[test]
    fn a_source_is_the_same_after_packing() {
        for source in [sksl(), spirv_and_text()] {
            let words = words(&source);
            assert_eq!(ShaderSource::unpack(&pack(&words), words.len()), Some(source));
        }
    }

    #[test]
    fn a_wrong_length_is_refused() {
        let words = words(&sksl());
        let packed = pack(&words);
        for count in [0, 1, words.len() - 1, words.len() + 1, usize::MAX] {
            assert_eq!(ShaderSource::unpack(&packed, count), None, "{count} words");
        }
    }

    #[test]
    fn a_damaged_stream_is_refused() {
        let words = words(&spirv_and_text());
        let packed = pack(&words);
        for end in [0, 1, 2, packed.len() / 2, packed.len() - 1] {
            assert_eq!(ShaderSource::unpack(&packed[..end], words.len()), None, "cut at {end}");
        }
        for at in 0..packed.len() {
            let mut damaged = packed.clone();
            damaged[at] ^= 0x10;
            assert_ne!(ShaderSource::unpack(&damaged, words.len()), Some(sksl()), "byte {at}");
        }
    }

    #[test]
    fn words_that_are_no_source_are_refused() {
        let mut words = words(&sksl());
        words[2] = 0;
        assert_eq!(ShaderSource::unpack(&pack(&words), words.len()), None);
        assert_eq!(ShaderSource::unpack(&pack(&[]), 0), None);
    }
}
