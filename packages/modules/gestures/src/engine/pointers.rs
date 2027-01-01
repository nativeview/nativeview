//! The engine's own contact table: positions and down points of up to
//! [`MAX_ACTIVE_POINTERS`] pressed contacts, addressed by bit index (instance pointer masks).

use nativeview_abi::TimestampUs;
use nativeview_engine::ext::gesture::PointerSample;
use nativeview_engine::tracker::{MAX_ACTIVE_POINTERS, PointerKey, PointerType};

use super::notice::Deciders;
use crate::events::{TouchPoint, TouchSnapshot};

/// Mask bit of a trackpad pinch stream (no contact).
pub(crate) const TRACKPAD_MAGNIFY: u16 = 1 << 14;
/// Mask bit of a trackpad rotation stream (no contact).
pub(crate) const TRACKPAD_ROTATE: u16 = 1 << 15;
/// Mask of the trackpad streams.
pub(crate) const TRACKPAD_BITS: u16 = TRACKPAD_MAGNIFY | TRACKPAD_ROTATE;
/// Mask of real contacts.
pub(crate) const POINTER_BITS: u16 = (1 << MAX_ACTIVE_POINTERS) - 1;

const _: () = assert!(MAX_ACTIVE_POINTERS <= 14);

/// One pressed contact.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Contact {
    pub(crate) key: PointerKey,
    pub(crate) pos: [f32; 2],
    pub(crate) down: [f32; 2],
    pub(crate) down_ts: TimestampUs,
    /// W3C button of the down.
    pub(crate) button: u8,
    /// The host's primary contact.
    pub(crate) primary: bool,
    /// The host took the contact (a core scroll / menu won): no recognizer may use it.
    pub(crate) stolen: bool,
    /// Who has the first say about it.
    pub(crate) deciders: Deciders,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PointerTable {
    contacts: [Option<Contact>; MAX_ACTIVE_POINTERS],
}

impl PointerTable {
    pub(crate) fn index_of(&self, key: PointerKey) -> Option<usize> {
        self.contacts
            .iter()
            .position(|c| c.is_some_and(|c| c.key == key))
    }

    /// Records a down; `None` when the table is full.
    pub(crate) fn insert(&mut self, s: &PointerSample) -> Option<usize> {
        let i = self.contacts.iter().position(Option::is_none)?;
        let at = [s.x, s.y];
        self.contacts[i] = Some(Contact {
            key: s.key,
            pos: at,
            down: at,
            down_ts: s.timestamp,
            button: s.button,
            primary: s.primary,
            stolen: false,
            deciders: Deciders::default(),
        });
        Some(i)
    }

    #[inline]
    pub(crate) fn get(&self, i: usize) -> Option<&Contact> {
        self.contacts.get(i)?.as_ref()
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, i: usize) -> Option<&mut Contact> {
        self.contacts.get_mut(i)?.as_mut()
    }

    #[inline]
    pub(crate) fn remove(&mut self, i: usize) {
        self.contacts[i] = None;
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.contacts = [None; MAX_ACTIVE_POINTERS];
    }

    /// The contacts of `mask`.
    pub(crate) fn iter(&self, mask: u16) -> impl Iterator<Item = (usize, &Contact)> + '_ {
        self.contacts
            .iter()
            .enumerate()
            .filter_map(move |(i, c)| c.as_ref().filter(|_| mask & (1 << i) != 0).map(|c| (i, c)))
    }

    /// Centroid of the contacts of `mask` (`None` without any).
    pub(crate) fn centroid(&self, mask: u16) -> Option<[f32; 2]> {
        let (mut sx, mut sy, mut n) = (0.0f32, 0.0f32, 0u32);
        for (_, c) in self.iter(mask) {
            sx += c.pos[0];
            sy += c.pos[1];
            n += 1;
        }
        if n == 0 { None } else { Some([sx / n as f32, sy / n as f32]) }
    }

    /// The device of the first contact of `mask` (touch without any).
    pub(crate) fn kind_of(&self, mask: u16) -> PointerType {
        self.iter(mask)
            .next()
            .map_or(PointerType::Touch, |(_, c)| c.key.kind)
    }

    pub(crate) fn snapshot(&self, mask: u16) -> TouchSnapshot {
        let mut s = TouchSnapshot::default();
        for (_, c) in self.iter(mask) {
            s.push(TouchPoint {
                key: c.key,
                x: c.pos[0],
                y: c.pos[1],
            });
        }
        s
    }
}

/// Contacts in `mask`.
#[inline]
pub(crate) const fn count(mask: u16) -> u8 {
    (mask & POINTER_BITS).count_ones() as u8
}
