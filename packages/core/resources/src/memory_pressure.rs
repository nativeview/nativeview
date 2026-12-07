//! Unified, zero-allocation, deadlock-free OS memory-pressure dispatch hub
//! ([`MemoryPressureHub`]) and capability extension point ([`MemoryTrimParticipant`]).
//!
//! Caches and capability modules register either strong ([`MemoryPressureHub::register`],
//! [`MemoryPressureHub::register_scoped`]) or weak ([`MemoryPressureHub::register_weak`])
//! participants. When a host receives an OS memory-pressure warning or transitions to background,
//! [`MemoryPressureHub::notify`] iterates a copy-on-write snapshot of the participants with no
//! lock held while [`MemoryTrimParticipant::trim_memory`] runs, and prunes expired weak entries,
//! with zero steady-state heap allocations.

use std::fmt;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, OnceLock, Weak};

use nativeview_abi::{MemoryPressureLevel, NvMemoryTrimReport};
use nativeview_store::next_nonzero_u64;

use crate::chain::CowList;

static NEXT_PARTICIPANT_ID: AtomicU64 = AtomicU64::new(1);

/// Monotonic non-zero identifier for a registered [`MemoryTrimParticipant`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ParticipantId(u64);

impl ParticipantId {
    /// Returns the non-zero numeric identifier.
    #[inline]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Telemetry returned by a single [`MemoryTrimParticipant::trim_memory`] invocation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryTrimOutcome {
    /// Approximate bytes reclaimed by this participant.
    pub bytes_freed: usize,
    /// Number of cache entries evicted by this participant.
    pub entries_evicted: usize,
}

/// Aggregate telemetry returned by [`MemoryPressureHub::notify`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryTrimReport {
    /// Number of live participants notified during this broadcast.
    pub participants_notified: usize,
    /// Saturating total bytes reclaimed across all notified participants.
    pub bytes_freed: usize,
    /// Saturating total cache entries evicted across all notified participants.
    pub entries_evicted: usize,
}

impl MemoryTrimReport {
    /// Converts this report into its fixed-layout C ABI representation ([`NvMemoryTrimReport`]).
    #[inline]
    pub const fn to_abi(self) -> NvMemoryTrimReport {
        let participants_notified = if self.participants_notified > u32::MAX as usize {
            u32::MAX
        } else {
            self.participants_notified as u32
        };
        NvMemoryTrimReport {
            participants_notified,
            _pad: 0,
            bytes_freed: self.bytes_freed as u64,
            entries_evicted: self.entries_evicted as u64,
        }
    }
}

/// Capability-agnostic extension point implemented by thread-safe caches and subsystems that
/// respond to OS memory-pressure notifications.
///
/// `!Send` GPU presenters (such as Skia `GaneshPresenter` / `SkiaRendererCaches`) MUST NOT be
/// wrapped in this trait; they continue to trim on their owner thread in strict drop order
/// (`[INV:gpu-context-loss-drop-order]`).
pub trait MemoryTrimParticipant: Send + Sync {
    /// Stable diagnostic name for this participant (e.g. `"image-cache"`, `"svg-cache"`).
    fn name(&self) -> &'static str;

    /// Trims resident memory according to `level` and returns reclaimed bytes and evicted entries.
    fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome;
}

#[derive(Clone)]
enum ParticipantRef {
    Strong(Arc<dyn MemoryTrimParticipant>),
    Weak(Weak<dyn MemoryTrimParticipant>),
}

impl ParticipantRef {
    #[inline]
    fn upgrade(&self) -> Option<Arc<dyn MemoryTrimParticipant>> {
        match self {
            Self::Strong(arc) => Some(Arc::clone(arc)),
            Self::Weak(weak) => weak.upgrade(),
        }
    }

    #[inline]
    fn is_alive(&self) -> bool {
        match self {
            Self::Strong(_) => true,
            Self::Weak(weak) => weak.strong_count() > 0,
        }
    }
}

/// RAII guard returned by [`MemoryPressureHub::register_scoped`] that automatically unregisters
/// its participant on [`Drop`] unless disarmed with [`Self::into_id`].
#[must_use = "dropping MemoryTrimRegistration immediately unregisters the participant"]
pub struct MemoryTrimRegistration {
    hub: Option<Weak<MemoryPressureHub>>,
    id: ParticipantId,
}

impl MemoryTrimRegistration {
    /// Returns the registered [`ParticipantId`].
    #[inline]
    pub const fn id(&self) -> ParticipantId {
        self.id
    }

    /// Disarms automatic unregistration on drop and returns the underlying [`ParticipantId`].
    #[inline]
    pub fn into_id(mut self) -> ParticipantId {
        self.hub = None;
        self.id
    }
}

impl Drop for MemoryTrimRegistration {
    fn drop(&mut self) {
        if let Some(hub) = self.hub.take().and_then(|weak| weak.upgrade()) {
            hub.unregister(self.id);
        }
    }
}

impl fmt::Debug for MemoryTrimRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryTrimRegistration")
            .field("id", &self.id)
            .field("armed", &self.hub.is_some())
            .finish()
    }
}

/// Thread-safe, zero-allocation broadcast hub coordinating [`MemoryTrimParticipant`]s.
pub struct MemoryPressureHub {
    entries: CowList<(ParticipantId, ParticipantRef)>,
}

impl fmt::Debug for MemoryPressureHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryPressureHub").field("len", &self.len()).finish()
    }
}

impl MemoryPressureHub {
    /// Creates a new isolated [`MemoryPressureHub`].
    pub fn new() -> Arc<Self> {
        Arc::new(Self { entries: CowList::new([]) })
    }

    /// Returns the process-wide shared [`MemoryPressureHub`].
    pub fn global() -> &'static Arc<Self> {
        static GLOBAL: OnceLock<Arc<MemoryPressureHub>> = OnceLock::new();
        GLOBAL.get_or_init(Self::new)
    }

    /// Registers a strong [`MemoryTrimParticipant`] and returns its [`ParticipantId`].
    pub fn register(&self, participant: Arc<dyn MemoryTrimParticipant>) -> ParticipantId {
        self.insert_entry(ParticipantRef::Strong(participant))
    }

    /// Registers a strong [`MemoryTrimParticipant`] tied to the returned RAII guard.
    pub fn register_scoped(
        self: &Arc<Self>,
        participant: Arc<dyn MemoryTrimParticipant>,
    ) -> MemoryTrimRegistration {
        let id = self.register(participant);
        MemoryTrimRegistration {
            hub: Some(Arc::downgrade(self)),
            id,
        }
    }

    /// Registers a weak [`MemoryTrimParticipant`] (pruned automatically once dropped).
    pub fn register_weak(&self, participant: Weak<dyn MemoryTrimParticipant>) -> ParticipantId {
        self.insert_entry(ParticipantRef::Weak(participant))
    }

    fn insert_entry(&self, pref: ParticipantRef) -> ParticipantId {
        let id = ParticipantId(next_nonzero_u64(&NEXT_PARTICIPANT_ID));
        self.entries.update(|entries| entries.push((id, pref)));
        id
    }

    /// Unregisters a participant by `id`, returning `true` if it was present. A removed strong
    /// participant is dropped after the hub lock is released (and after any in-progress
    /// [`Self::notify`] finished with it), so its `Drop` may use the hub.
    pub fn unregister(&self, id: ParticipantId) -> bool {
        self.entries.update(|entries| {
            let before = entries.len();
            entries.retain(|(existing, _)| *existing != id);
            entries.len() != before
        })
    }

    /// Number of tracked entries (including not yet pruned expired weak entries).
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no participants are currently tracked.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Broadcasts `level` to every live participant registered when the call starts, with zero
    /// heap allocations and no lock held while [`MemoryTrimParticipant::trim_memory`] runs
    /// (participants may register or unregister re-entrantly). Expired weak entries are pruned.
    pub fn notify(&self, level: MemoryPressureLevel) -> MemoryTrimReport {
        let mut report = MemoryTrimReport::default();
        let mut saw_dead = false;
        for (_, pref) in self.entries.snapshot().iter() {
            let Some(participant) = pref.upgrade() else {
                saw_dead = true;
                continue;
            };
            let outcome = participant.trim_memory(level);
            report.participants_notified = report.participants_notified.saturating_add(1);
            report.bytes_freed = report.bytes_freed.saturating_add(outcome.bytes_freed);
            report.entries_evicted = report.entries_evicted.saturating_add(outcome.entries_evicted);
        }
        if saw_dead {
            self.entries.update(|entries| entries.retain(|(_, pref)| pref.is_alive()));
        }
        report
    }
}
