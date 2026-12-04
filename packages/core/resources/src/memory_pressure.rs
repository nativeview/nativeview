//! Unified, zero-allocation, deadlock-free OS memory-pressure dispatch hub
//! ([`MemoryPressureHub`]) and capability extension point ([`MemoryTrimParticipant`]).
//!
//! Caches and capability modules register either strong ([`MemoryPressureHub::register`],
//! [`MemoryPressureHub::register_scoped`]) or weak ([`MemoryPressureHub::register_weak`])
//! participants. When a host receives an OS memory-pressure warning or transitions to background,
//! [`MemoryPressureHub::notify`] chunks through participants using a fixed stack buffer, releases
//! its internal mutex strictly before invoking [`MemoryTrimParticipant::trim_memory`], and prunes
//! expired weak entries in place with zero steady-state heap allocations.

use std::fmt;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use nativeview_abi::{MemoryPressureLevel, NvMemoryTrimReport};
use nativeview_store::next_nonzero_u64;

static NEXT_PARTICIPANT_ID: AtomicU64 = AtomicU64::new(1);

/// Fixed stack batch size used by [`MemoryPressureHub::notify`] to snapshot participants without
/// heap allocation.
const NOTIFY_CHUNK_SIZE: usize = 32;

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
    entries: Mutex<Vec<(ParticipantId, ParticipantRef)>>,
    count: AtomicUsize,
}

impl fmt::Debug for MemoryPressureHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryPressureHub")
            .field("len", &self.len())
            .finish()
    }
}

impl MemoryPressureHub {
    /// Creates a new isolated [`MemoryPressureHub`] with pre-warmed storage and primed mutex.
    pub fn new() -> Arc<Self> {
        let entries = Mutex::new(Vec::with_capacity(16));
        // Eagerly prime OS mutex storage so steady-state `notify()` calls allocate zero bytes.
        drop(entries.lock());
        Arc::new(Self {
            entries,
            count: AtomicUsize::new(0),
        })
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
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let id = ParticipantId(next_nonzero_u64(&NEXT_PARTICIPANT_ID));
        if entries.last().is_some_and(|(last, _)| *last >= id) {
            let pos = entries.partition_point(|(existing, _)| *existing < id);
            entries.insert(pos, (id, pref));
        } else {
            entries.push((id, pref));
        }
        self.count.store(entries.len(), Ordering::Release);
        id
    }

    /// Unregisters a participant by `id`, returning `true` if it was present.
    ///
    /// Drops any removed strong `Arc` strictly outside the hub lock to prevent re-entrant
    /// deadlocks if a participant's `Drop` interacts with the hub.
    pub fn unregister(&self, id: ParticipantId) -> bool {
        let removed = {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            let Ok(idx) = entries.binary_search_by_key(&id, |(existing, _)| *existing) else {
                return false;
            };
            let (_, pref) = entries.remove(idx);
            self.count.store(entries.len(), Ordering::Release);
            pref
        };
        drop(removed);
        true
    }

    /// Returns the number of currently tracked entries (including unpruned expired weak entries).
    #[inline]
    pub fn len(&self) -> usize {
        self.count.load(Ordering::Acquire)
    }

    /// Returns `true` when no participants are registered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Broadcasts `level` to all live registered participants with zero heap allocations and no
    /// locks held during [`MemoryTrimParticipant::trim_memory`].
    pub fn notify(&self, level: MemoryPressureLevel) -> MemoryTrimReport {
        if self.count.load(Ordering::Acquire) == 0 {
            return MemoryTrimReport::default();
        }

        let mut after_id: u64 = 0;
        let mut cutoff_id: Option<u64> = None;
        let mut saw_dead = false;
        let mut report = MemoryTrimReport::default();

        loop {
            let mut batch: [Option<Arc<dyn MemoryTrimParticipant>>; NOTIFY_CHUNK_SIZE] =
                [const { None }; NOTIFY_CHUNK_SIZE];
            let mut filled = 0usize;
            let mut has_more = false;

            {
                let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
                let max_id = match cutoff_id {
                    Some(id) => id,
                    None => {
                        let Some((last_id, _)) = entries.last() else {
                            self.count.store(0, Ordering::Release);
                            return report;
                        };
                        let id = last_id.get();
                        cutoff_id = Some(id);
                        id
                    }
                };
                let start = entries.partition_point(|(id, _)| id.get() <= after_id);
                let mut idx = start;
                while idx < entries.len() {
                    let (id, pref) = &entries[idx];
                    if id.get() > max_id {
                        break;
                    }
                    if filled == NOTIFY_CHUNK_SIZE {
                        has_more = true;
                        break;
                    }
                    after_id = id.get();
                    if let Some(arc) = pref.upgrade() {
                        batch[filled] = Some(arc);
                        filled += 1;
                    } else {
                        saw_dead = true;
                    }
                    idx += 1;
                }
            }

            // Invoke and drop every participant Arc strictly outside the hub lock.
            for slot in batch.iter_mut().take(filled) {
                if let Some(participant) = slot.take() {
                    let outcome = participant.trim_memory(level);
                    report.participants_notified = report.participants_notified.saturating_add(1);
                    report.bytes_freed = report.bytes_freed.saturating_add(outcome.bytes_freed);
                    report.entries_evicted = report
                        .entries_evicted
                        .saturating_add(outcome.entries_evicted);
                    drop(participant);
                }
            }

            if !has_more {
                break;
            }
        }

        if saw_dead {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            entries.retain(|(_, pref)| pref.is_alive());
            self.count.store(entries.len(), Ordering::Release);
        }

        report
    }
}
