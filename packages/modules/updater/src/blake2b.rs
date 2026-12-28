//! Compact zero-dependency RFC 7693 BLAKE2b-512 implementation used for Minisign `ED`
//! prehashed signature verification.

const IV: [u64; 8] = [
    0x6a09_e667_f3bc_c908,
    0xbb67_ae85_84ca_a73b,
    0x3c6e_f372_fe94_f82b,
    0xa54f_f53a_5f1d_36f1,
    0x510e_527f_ade6_82d1,
    0x9b05_688c_2b3e_6c1f,
    0x1f83_d9ab_fb41_bd6b,
    0x5be0_cd19_137e_2179,
];

const SIGMA: [[usize; 16]; 12] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
];

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct BlockBufLen(usize);

/// Streaming RFC 7693 unkeyed BLAKE2b-512 hasher.
#[derive(Clone)]
pub struct Blake2b512 {
    h: [u64; 8],
    t: u128,
    buf: [u8; 128],
    buf_len: BlockBufLen,
}

impl Default for Blake2b512 {
    fn default() -> Self {
        Self::new()
    }
}

impl Blake2b512 {
    /// Creates a new unkeyed BLAKE2b-512 hasher (64-byte output).
    #[must_use]
    pub fn new() -> Self {
        let mut h = IV;
        // Parameter block word 0: digest_length=64 (0x40), key_length=0, fanout=1, depth=1.
        h[0] ^= 0x0101_0000 ^ 64;
        Self {
            h,
            t: 0,
            buf: [0u8; 128],
            buf_len: BlockBufLen(0),
        }
    }

    /// Absorbs `data` into the hasher.
    pub fn update(&mut self, mut data: &[u8]) {
        if self.buf_len.0 > 0 && self.buf_len.0 + data.len() > 128 {
            let take = 128 - self.buf_len.0;
            self.buf[self.buf_len.0..128].copy_from_slice(&data[..take]);
            self.t = self.t.wrapping_add(128);
            let block = self.buf;
            self.compress(&block, false);
            self.buf_len = BlockBufLen(0);
            data = &data[take..];
        }
        while data.len() > 128 {
            let mut block = [0u8; 128];
            block.copy_from_slice(&data[..128]);
            self.t = self.t.wrapping_add(128);
            self.compress(&block, false);
            data = &data[128..];
        }
        if !data.is_empty() {
            self.buf[self.buf_len.0..self.buf_len.0 + data.len()].copy_from_slice(data);
            self.buf_len.0 += data.len();
        }
    }

    /// Finalizes the hash and returns the 64-byte BLAKE2b-512 digest.
    #[must_use]
    pub fn finalize(mut self) -> [u8; 64] {
        self.t = self.t.wrapping_add(self.buf_len.0 as u128);
        self.buf[self.buf_len.0..128].fill(0);
        let block = self.buf;
        self.compress(&block, true);
        let mut out = [0u8; 64];
        for (i, word) in self.h.iter().enumerate() {
            out[i * 8..(i + 1) * 8].copy_from_slice(&word.to_le_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 128], last: bool) {
        let mut m = [0u64; 16];
        for (i, slot) in m.iter_mut().enumerate() {
            let off = i * 8;
            *slot = u64::from_le_bytes([
                block[off],
                block[off + 1],
                block[off + 2],
                block[off + 3],
                block[off + 4],
                block[off + 5],
                block[off + 6],
                block[off + 7],
            ]);
        }

        let mut v = [0u64; 16];
        v[0..8].copy_from_slice(&self.h);
        v[8..16].copy_from_slice(&IV);
        v[12] ^= self.t as u64;
        v[13] ^= (self.t >> 64) as u64;
        if last {
            v[14] = !v[14];
        }

        for s in &SIGMA {
            g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
            g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
            g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
            g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
            g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
            g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
            g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
            g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
        }

        for i in 0..8 {
            self.h[i] ^= v[i] ^ v[i + 8];
        }
    }
}

#[inline]
fn g(v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
    v[d] = (v[d] ^ v[a]).rotate_right(32);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(24);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(63);
}

/// Computes the 64-byte RFC 7693 BLAKE2b-512 digest of `data`.
#[must_use]
pub fn blake2b_512(data: &[u8]) -> [u8; 64] {
    let mut h = Blake2b512::new();
    h.update(data);
    h.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_hash::hex_lower;

    #[test]
    fn rfc7693_blake2b_512_test_vectors() {
        // RFC 7693 Appendix A / official BLAKE2b-512 vectors.
        assert_eq!(
            hex_lower(&blake2b_512(b"")),
            "786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419\
             d25e1031afee585313896444934eb04b903a685b1448b755d56f701afe9be2ce"
        );
        assert_eq!(
            hex_lower(&blake2b_512(b"abc")),
            "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d1\
             7d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923"
        );
        // Multi-block streaming equivalence.
        let big: Vec<u8> = (0..500u32).map(|i| (i.wrapping_mul(37) & 0xFF) as u8).collect();
        let one_shot = blake2b_512(&big);
        let mut streamed = Blake2b512::new();
        for chunk in big.chunks(19) {
            streamed.update(chunk);
        }
        assert_eq!(one_shot, streamed.finalize());
    }
}
