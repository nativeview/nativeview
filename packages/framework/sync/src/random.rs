//! Random numbers for ids nobody may draw twice.
//!
//! A [`PeerId`] says who wrote what, and the epoch of a room tells its starts apart. This crate has no
//! source of its own: whoever creates a client or a room passes one, like the clock. An app that
//! forgets it does not compile, and a source that fails is an error right there. Nothing goes on
//! with a guessed or repeated number.

use core::sync::atomic::{AtomicU64, Ordering};

use nativeview_crdt::PeerId;

use crate::error::SyncError;

/// A source of random numbers nobody can guess.
///
/// `SystemSyncRandom` asks the operating system, and `BrowserSyncRandom` of `nativeview-sync-web` the
/// browser.
pub trait SyncRandom {
    /// Draws a number, or fails with [`SyncError::NoRandom`].
    fn next_u64(&self) -> Result<u64, SyncError>;
}

/// Random numbers of the operating system.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemSyncRandom;

#[cfg(not(target_arch = "wasm32"))]
impl SyncRandom for SystemSyncRandom {
    fn next_u64(&self) -> Result<u64, SyncError> {
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes).map_err(|_| SyncError::NoRandom)?;
        Ok(u64::from_le_bytes(bytes))
    }
}

/// The same numbers for the same seed, for tests. Two clients of one room created from equal seeds
/// would share an id.
#[derive(Debug)]
pub struct ManualSyncRandom(AtomicU64);

impl ManualSyncRandom {
    /// Creates a source that begins at `seed`.
    #[inline]
    pub const fn new(seed: u64) -> Self {
        Self(AtomicU64::new(seed))
    }
}

impl SyncRandom for ManualSyncRandom {
    fn next_u64(&self) -> Result<u64, SyncError> {
        // SplitMix64.
        const STEP: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut x = self.0.fetch_add(STEP, Ordering::Relaxed).wrapping_add(STEP);
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        Ok(x ^ (x >> 31))
    }
}

/// How often a number that cannot be used is drawn again. Few are reserved, so a source that needs
/// more is broken.
const MAX_DRAWS: usize = 16;

/// Draws an id for a new local state, outside the ids a server uses for itself.
pub(crate) fn random_peer_id(random: &dyn SyncRandom) -> Result<PeerId, SyncError> {
    for _ in 0..MAX_DRAWS {
        let id = PeerId::new(random.next_u64()?);
        if id != PeerId::SEED && !crate::room::is_reserved_server_peer(id) {
            return Ok(id);
        }
    }
    Err(SyncError::NoRandom)
}

/// Draws the epoch of a room that starts. `0` stands for none.
pub(crate) fn random_epoch(random: &dyn SyncRandom) -> Result<u32, SyncError> {
    for _ in 0..MAX_DRAWS {
        let epoch = random.next_u64()? as u32;
        if epoch != 0 {
            return Ok(epoch);
        }
    }
    Err(SyncError::NoRandom)
}
