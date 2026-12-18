//! [`BufferAgeRing`]: per-frame values of the last [`DAMAGE_HISTORY_LEN`] presented frames,
//! addressed by swapchain `buffer_age`.

use crate::damage::DAMAGE_HISTORY_LEN;

/// Fixed ring of the values recorded for the most recent [`DAMAGE_HISTORY_LEN`] frames, where
/// age `1` is the latest frame (the swapchain `buffer_age` convention; `0` means "unknown").
#[derive(Debug, Clone, Copy)]
pub struct BufferAgeRing<T: Copy> {
    ring: [T; DAMAGE_HISTORY_LEN],
    head: u8,
    count: u8,
}

impl<T: Copy + Default> Default for BufferAgeRing<T> {
    #[inline]
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: Copy> BufferAgeRing<T> {
    /// An empty ring whose unused slots hold `fill`.
    #[inline]
    pub const fn new(fill: T) -> Self {
        Self { ring: [fill; DAMAGE_HISTORY_LEN], head: 0, count: 0 }
    }

    /// Forgets every recorded frame.
    #[inline]
    pub fn clear(&mut self) {
        self.head = 0;
        self.count = 0;
    }

    /// Records the value of a newly presented frame, evicting the oldest once full.
    #[inline]
    pub fn push(&mut self, value: T) {
        if self.count == 0 {
            self.head = 0;
            self.count = 1;
        } else {
            self.head = (self.head + 1) % (DAMAGE_HISTORY_LEN as u8);
            self.count = (self.count + 1).min(DAMAGE_HISTORY_LEN as u8);
        }
        self.ring[usize::from(self.head)] = value;
    }

    /// Number of recorded frames (`0..=DAMAGE_HISTORY_LEN`).
    #[inline]
    pub const fn len(&self) -> u8 {
        self.count
    }

    /// `true` before the first [`Self::push`] (or after [`Self::clear`]).
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The value recorded `age` frames ago (`1` = latest); `None` for `0` or beyond [`Self::len`].
    #[inline]
    pub fn at_age(&self, age: u8) -> Option<T> {
        if age == 0 || age > self.count {
            return None;
        }
        let idx = (self.head + DAMAGE_HISTORY_LEN as u8 + 1 - age) % (DAMAGE_HISTORY_LEN as u8);
        Some(self.ring[usize::from(idx)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_count_back_from_the_latest_and_evict_the_oldest() {
        let mut ring = BufferAgeRing::new(0u32);
        assert!(ring.is_empty());
        assert_eq!(ring.at_age(1), None);
        for v in 1..=6 {
            ring.push(v);
        }
        assert_eq!(ring.len(), DAMAGE_HISTORY_LEN as u8);
        let recent: Vec<_> = (0..=5).map(|age| ring.at_age(age)).collect();
        assert_eq!(recent, [None, Some(6), Some(5), Some(4), Some(3), None]);
        ring.clear();
        assert_eq!((ring.len(), ring.at_age(1)), (0, None));
        ring.push(9);
        assert_eq!((ring.at_age(1), ring.at_age(2)), (Some(9), None));
    }
}
