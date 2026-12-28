//! Zero-dependency Cyan4973 `const fn xxh64` matching `nativeview-hash` bit-for-bit.

const PRIME1: u64 = 0x9E37_79B1_85EB_CA87;
const PRIME2: u64 = 0xC2B2_AE3D_27D4_EB4F;
const PRIME3: u64 = 0x1656_67B1_9E37_79F9;
const PRIME4: u64 = 0x85EB_CA77_C2B2_AE63;
const PRIME5: u64 = 0x27D4_EB2F_1656_67C5;

#[inline(always)]
const fn read_u64(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes([
        b[i],
        b[i + 1],
        b[i + 2],
        b[i + 3],
        b[i + 4],
        b[i + 5],
        b[i + 6],
        b[i + 7],
    ])
}

#[inline(always)]
const fn read_u32(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

#[inline(always)]
const fn round(acc: u64, lane: u64) -> u64 {
    acc.wrapping_add(lane.wrapping_mul(PRIME2))
        .rotate_left(31)
        .wrapping_mul(PRIME1)
}

#[inline(always)]
const fn merge_round(acc: u64, val: u64) -> u64 {
    (acc ^ round(0, val))
        .wrapping_mul(PRIME1)
        .wrapping_add(PRIME4)
}

#[inline(always)]
const fn converge(v: [u64; 4]) -> u64 {
    let h = v[0]
        .rotate_left(1)
        .wrapping_add(v[1].rotate_left(7))
        .wrapping_add(v[2].rotate_left(12))
        .wrapping_add(v[3].rotate_left(18));
    merge_round(
        merge_round(merge_round(merge_round(h, v[0]), v[1]), v[2]),
        v[3],
    )
}

#[inline(always)]
const fn stripe(mut v: [u64; 4], b: &[u8], i: usize) -> [u64; 4] {
    v[0] = round(v[0], read_u64(b, i));
    v[1] = round(v[1], read_u64(b, i + 8));
    v[2] = round(v[2], read_u64(b, i + 16));
    v[3] = round(v[3], read_u64(b, i + 24));
    v
}

#[inline(always)]
const fn finalize(mut h: u64, b: &[u8], mut i: usize, end: usize) -> u64 {
    while i + 8 <= end {
        h ^= round(0, read_u64(b, i));
        h = h.rotate_left(27).wrapping_mul(PRIME1).wrapping_add(PRIME4);
        i += 8;
    }
    if i + 4 <= end {
        h ^= (read_u32(b, i) as u64).wrapping_mul(PRIME1);
        h = h.rotate_left(23).wrapping_mul(PRIME2).wrapping_add(PRIME3);
        i += 4;
    }
    while i < end {
        h ^= (b[i] as u64).wrapping_mul(PRIME5);
        h = h.rotate_left(11).wrapping_mul(PRIME1);
        i += 1;
    }
    h ^= h >> 33;
    h = h.wrapping_mul(PRIME2);
    h ^= h >> 29;
    h = h.wrapping_mul(PRIME3);
    h ^ (h >> 32)
}

pub(super) struct Xxh64 {
    total_len: u64,
    seed: u64,
    lanes: [u64; 4],
    buf: [u8; 32],
    buf_len: usize,
}

impl Xxh64 {
    pub(super) const fn new(seed: u64) -> Self {
        Self {
            total_len: 0,
            seed,
            lanes: [
                seed.wrapping_add(PRIME1).wrapping_add(PRIME2),
                seed.wrapping_add(PRIME2),
                seed,
                seed.wrapping_sub(PRIME1),
            ],
            buf: [0; 32],
            buf_len: 0,
        }
    }

    pub(super) const fn update(&mut self, bytes: &[u8]) {
        self.total_len = self.total_len.wrapping_add(bytes.len() as u64);
        let mut i = 0;
        if self.buf_len > 0 {
            while self.buf_len < 32 && i < bytes.len() {
                self.buf[self.buf_len] = bytes[i];
                self.buf_len += 1;
                i += 1;
            }
            if self.buf_len < 32 {
                return;
            }
            self.lanes = stripe(self.lanes, &self.buf, 0);
            self.buf_len = 0;
        }
        while i + 32 <= bytes.len() {
            self.lanes = stripe(self.lanes, bytes, i);
            i += 32;
        }
        while i < bytes.len() {
            self.buf[self.buf_len] = bytes[i];
            self.buf_len += 1;
            i += 1;
        }
    }

    pub(super) const fn update_u16(&mut self, v: u16) {
        self.update(&v.to_le_bytes());
    }

    pub(super) const fn update_u32(&mut self, v: u32) {
        self.update(&v.to_le_bytes());
    }

    pub(super) const fn digest(&self) -> u64 {
        let h = if self.total_len >= 32 {
            converge(self.lanes)
        } else {
            self.seed.wrapping_add(PRIME5)
        };
        finalize(h.wrapping_add(self.total_len), &self.buf, 0, self.buf_len)
    }
}

/// One-shot Cyan4973 XXH64 over `bytes` with `seed` (exposed for cross-crate parity tests against
/// `nativeview-hash` while keeping `nativeview-view-syntax` zero-dependency).
#[doc(hidden)]
pub const fn xxh64_oneshot(bytes: &[u8], seed: u64) -> u64 {
    let mut h = Xxh64::new(seed);
    h.update(bytes);
    h.digest()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xxh64_matches_cyan4973_reference_vectors_and_streaming_chunks() {
        assert_eq!(xxh64_oneshot(b"", 0), 0xEF46_DB37_51D8_E999);
        assert_eq!(xxh64_oneshot(b"a", 0), 0xD24E_C4F1_A98C_6E5B);
        assert_eq!(xxh64_oneshot(b"abc", 0), 0x44BC_2CF5_AD77_0999);

        let seq = |n: usize| -> Vec<u8> { (0..n).map(|i| i as u8).collect() };
        assert_eq!(xxh64_oneshot(&seq(1), 0), 0xE934_A84A_DB05_2768);
        assert_eq!(xxh64_oneshot(&seq(4), 0), 0xFFCE_D860_4453_CC1E);
        assert_eq!(xxh64_oneshot(&seq(14), 0), 0x5CDA_8B69_BBFC_1D45);
        assert_eq!(xxh64_oneshot(&seq(31), 0), 0xC346_D2B5_9B4D_8EE1);
        assert_eq!(xxh64_oneshot(&seq(32), 0), 0xCBF5_9C51_16FF_32B4);
        assert_eq!(xxh64_oneshot(&seq(33), 0), 0x0C53_5D1A_CAFB_8EAD);
        assert_eq!(xxh64_oneshot(&seq(64), 0), 0xF7C6_7301_DB67_13F0);
        assert_eq!(xxh64_oneshot(&seq(222), 0), 0x88FF_0DAD_A4BF_A877);

        // Seeded Cyan4973 reference vectors (`seed = PRIME32_1` and `seed = PRIME64_1`).
        assert_eq!(xxh64_oneshot(b"", 0x9E37_79B1), 0xAC75_FDA2_929B_17EF);
        assert_eq!(xxh64_oneshot(b"abc", 0x9E37_79B1), 0x1318_DF30_094A_85FD);
        assert_eq!(xxh64_oneshot(b"abc", PRIME1), 0xA7CB_2AAC_405E_36C7);

        // Streaming multi-chunk updates across 32-byte stripe boundaries must match one-shot.
        let payload: Vec<u8> = (0..100usize).map(|i| (i * 31 + 7) as u8).collect();
        for &len in &[0usize, 1, 4, 15, 16, 31, 32, 33, 64, 100] {
            let slice = &payload[..len];
            for &seed in &[0u64, PRIME1] {
                let expected = xxh64_oneshot(slice, seed);
                for &chunk_size in &[1usize, 3, 7, 13, 31, 32, 33, 64] {
                    let mut hasher = Xxh64::new(seed);
                    for chunk in slice.chunks(chunk_size) {
                        hasher.update(chunk);
                    }
                    assert_eq!(
                        hasher.digest(),
                        expected,
                        "len={len} seed={seed:#x} chunk={chunk_size}"
                    );
                }
            }
        }
    }
}
