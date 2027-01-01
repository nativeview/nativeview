//! Pure, deterministic toast queue state machine (`ToastPriority`, `ToastRecord`, `ToastQueue`,
//! `DEFAULT_TOAST_DURATION_MS`) supporting bounded eviction, keyed string IDs with in-place
//! updates (`loading` -> `success`/`error`), pause-on-hover, and deterministic `tick(dt_ms)`.

/// Default auto-dismiss duration for transient toasts (4 seconds).
pub const DEFAULT_TOAST_DURATION_MS: u64 = 4_000;

/// The least time a toast still shows after its timer was held (1 second), or its whole duration
/// when that is shorter.
pub const RESUME_MIN_MS: u64 = 1_000;

/// Live-region announcement priority for a toast notification.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ToastPriority {
    /// Announced politely when idle (`aria-live="polite"`, `role="status"`).
    #[default]
    Polite = 0,
    /// Announced immediately (`aria-live="assertive"`, `role="alert"`).
    Assertive = 1,
}

impl ToastPriority {
    /// Returns the canonical WAI-ARIA `aria-live` string (`"polite"` or `"assertive"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Polite => "polite",
            Self::Assertive => "assertive",
        }
    }
}

/// One queued toast notification record, optionally carrying a caller-supplied string `key`
/// (for idempotent in-place updates) and arbitrary metadata `M`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastRecord<M = ()> {
    /// Unique monotonic toast identifier within its [`ToastQueue`].
    pub id: u64,
    /// Monotonic revision bumped on every push, keyed replacement, or in-place update so stale
    /// async promises and expired undo handles cannot overwrite or dismiss a newer toast.
    pub revision: u64,
    /// Optional caller-assigned string key for deduplication and in-place updates.
    pub key: Option<String>,
    /// Primary toast title.
    pub title: String,
    /// Optional body description.
    pub description: Option<String>,
    /// ARIA live-region priority.
    pub priority: ToastPriority,
    /// Configured auto-dismiss duration in milliseconds, or `None` if sticky.
    pub duration_ms: Option<u64>,
    /// Elapsed display time accumulated via [`ToastQueue::tick`].
    pub elapsed_ms: u64,
    /// Arbitrary caller metadata attached to this toast (defaults to `()`).
    pub meta: M,
}

/// Pure, deterministic toast queue state machine supporting bounded eviction, keyed string IDs
/// with in-place updates, manual dismiss, clear, pause-on-hover, and `duration_ms` auto-dismiss.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastQueue<M = ()> {
    next_id: u64,
    next_revision: u64,
    max_visible: usize,
    paused: bool,
    items: Vec<ToastRecord<M>>,
}

impl<M> Default for ToastQueue<M> {
    fn default() -> Self {
        Self::new(5)
    }
}

impl<M> ToastQueue<M> {
    /// Creates an empty toast queue retaining at most `max_visible` active toasts (clamped to `>= 1`).
    #[must_use]
    pub fn new(max_visible: usize) -> Self {
        Self {
            next_id: 1,
            next_revision: 1,
            max_visible: max_visible.max(1),
            paused: false,
            items: Vec::new(),
        }
    }

    #[inline]
    fn alloc_revision(&mut self) -> u64 {
        let rev = self.next_revision;
        self.next_revision = self.next_revision.saturating_add(1);
        rev
    }

    /// Returns `true` when at least one active toast has a finite `duration_ms`.
    #[inline]
    pub fn has_timed_items(&self) -> bool {
        self.items.iter().any(|it| it.duration_ms.is_some())
    }

    /// Returns active toasts in insertion order.
    #[inline]
    pub fn items(&self) -> &[ToastRecord<M>] {
        &self.items
    }

    /// Returns the number of active toasts.
    #[inline]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` when no toasts are active.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Returns `true` when auto-dismiss timers are currently paused.
    #[inline]
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Pauses or resumes auto-dismiss timers. A toast that had almost run out when it was paused
    /// does not vanish at once: it still shows for [`RESUME_MIN_MS`].
    pub fn set_paused(&mut self, paused: bool) {
        if self.paused && !paused {
            for item in &mut self.items {
                if let Some(limit) = item.duration_ms {
                    item.elapsed_ms = item.elapsed_ms.min(limit.saturating_sub(RESUME_MIN_MS));
                }
            }
        }
        self.paused = paused;
    }

    /// Looks up an active toast by its string `key`.
    #[inline]
    pub fn find_by_key(&self, key: &str) -> Option<&ToastRecord<M>> {
        self.items.iter().find(|t| t.key.as_deref() == Some(key))
    }

    /// Enqueues a toast with explicit `duration_ms` and caller metadata `meta`, returning its ID.
    /// Evicts oldest entries beyond `max_visible`.
    pub fn push_record(
        &mut self,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> u64 {
        self.push_keyed_record(None, title, description, priority, duration_ms, meta)
    }

    /// Upserts a toast with optional string `key`: when an active toast already carries `key`,
    /// updates it **in-place** (preserving its numeric `id` and slot order, bumping `revision`,
    /// resetting `elapsed_ms`) and returns `(id, revision, removed_or_replaced_records)`.
    pub fn push_keyed_record_with_removed(
        &mut self,
        key: Option<String>,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> (u64, u64, Vec<ToastRecord<M>>) {
        let key = key.filter(|k| !k.is_empty());
        let rev = self.alloc_revision();
        let mut removed = Vec::new();
        if let Some(ref k) = key
            && let Some(pos) = self
                .items
                .iter()
                .position(|t| t.key.as_deref() == Some(k.as_str()))
        {
            let existing_id = self.items[pos].id;
            let replacement = ToastRecord {
                id: existing_id,
                revision: rev,
                key,
                title: title.into(),
                description,
                priority,
                duration_ms,
                elapsed_ms: 0,
                meta,
            };
            let prev = std::mem::replace(&mut self.items[pos], replacement);
            removed.push(prev);
            return (existing_id, rev, removed);
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.items.push(ToastRecord {
            id,
            revision: rev,
            key,
            title: title.into(),
            description,
            priority,
            duration_ms,
            elapsed_ms: 0,
            meta,
        });
        while self.items.len() > self.max_visible {
            removed.push(self.items.remove(0));
        }
        (id, rev, removed)
    }

    /// Upserts a toast with optional string `key`, returning its numeric ID.
    pub fn push_keyed_record(
        &mut self,
        key: Option<String>,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> u64 {
        self.push_keyed_record_with_removed(key, title, description, priority, duration_ms, meta)
            .0
    }

    /// Updates an active toast by numeric `id` (optionally requiring `expected_rev` to match)
    /// in-place, returning `Some((new_revision, previous_record))` if matched.
    #[allow(clippy::too_many_arguments)]
    pub fn update_record_checked(
        &mut self,
        id: u64,
        expected_rev: Option<u64>,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> Option<(u64, ToastRecord<M>)> {
        let pos = self
            .items
            .iter()
            .position(|t| t.id == id && expected_rev.is_none_or(|r| t.revision == r))?;
        let rev = self.alloc_revision();
        let existing_key = self.items[pos].key.clone();
        let replacement = ToastRecord {
            id,
            revision: rev,
            key: existing_key,
            title: title.into(),
            description,
            priority,
            duration_ms,
            elapsed_ms: 0,
            meta,
        };
        let prev = std::mem::replace(&mut self.items[pos], replacement);
        Some((rev, prev))
    }

    /// Updates an active toast by numeric `id` in-place (resetting `elapsed_ms = 0`); returns
    /// `true` if found and updated.
    pub fn update_record(
        &mut self,
        id: u64,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> bool {
        self.update_record_checked(id, None, title, description, priority, duration_ms, meta)
            .is_some()
    }

    /// Updates an active toast matching string `key` in-place, returning
    /// `Some((id, new_revision, previous_record))` if found.
    pub fn update_by_key_checked(
        &mut self,
        key: &str,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> Option<(u64, u64, ToastRecord<M>)> {
        let pos = self
            .items
            .iter()
            .position(|t| t.key.as_deref() == Some(key))?;
        let id = self.items[pos].id;
        let (rev, prev) =
            self.update_record_checked(id, None, title, description, priority, duration_ms, meta)?;
        Some((id, rev, prev))
    }

    /// Updates an active toast matching string `key` in-place (resetting `elapsed_ms = 0`);
    /// returns its numeric ID if found.
    pub fn update_by_key(
        &mut self,
        key: &str,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> Option<u64> {
        self.update_by_key_checked(key, title, description, priority, duration_ms, meta)
            .map(|(id, _, _)| id)
    }

    /// Dismisses the toast matching `id` (and optional `expected_rev`), returning the removed
    /// record if present.
    pub fn dismiss_record(&mut self, id: u64, expected_rev: Option<u64>) -> Option<ToastRecord<M>> {
        let pos = self
            .items
            .iter()
            .position(|t| t.id == id && expected_rev.is_none_or(|r| t.revision == r))?;
        Some(self.items.remove(pos))
    }

    /// Dismisses the toast with `id`, returning `true` if removed.
    pub fn dismiss(&mut self, id: u64) -> bool {
        self.dismiss_record(id, None).is_some()
    }

    /// Dismisses the toast with string `key`, returning the removed record if present.
    pub fn dismiss_by_key_record(&mut self, key: &str) -> Option<ToastRecord<M>> {
        let pos = self
            .items
            .iter()
            .position(|t| t.key.as_deref() == Some(key))?;
        Some(self.items.remove(pos))
    }

    /// Dismisses the toast with string `key`, returning `true` if removed.
    pub fn dismiss_by_key(&mut self, key: &str) -> bool {
        self.dismiss_by_key_record(key).is_some()
    }

    /// Clears all queued toasts and returns the removed records in queue order.
    pub fn clear_records(&mut self) -> Vec<ToastRecord<M>> {
        std::mem::take(&mut self.items)
    }

    /// Clears all queued toasts.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Advances elapsed display time by `dt_ms` and returns all expired [`ToastRecord`]s.
    /// While [`Self::is_paused`] is `true`, timers do not advance and nothing expires.
    pub fn tick_records(&mut self, dt_ms: u64) -> Vec<ToastRecord<M>> {
        if self.paused {
            return Vec::new();
        }
        let mut expired = Vec::new();
        let mut i = 0;
        while i < self.items.len() {
            let item = &mut self.items[i];
            item.elapsed_ms = item.elapsed_ms.saturating_add(dt_ms);
            if let Some(limit) = item.duration_ms
                && item.elapsed_ms >= limit
            {
                expired.push(self.items.remove(i));
            } else {
                i += 1;
            }
        }
        expired
    }

    /// Advances elapsed display time by `dt_ms` and removes expired toasts, returning dismissed
    /// IDs. While [`Self::is_paused`] is `true`, timers do not advance and nothing expires.
    pub fn tick(&mut self, dt_ms: u64) -> Vec<u64> {
        self.tick_records(dt_ms).into_iter().map(|r| r.id).collect()
    }
}

impl ToastQueue<()> {
    /// Enqueues a headless toast with `duration_ms` (`None` for sticky) and returns its ID.
    pub fn push(
        &mut self,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
    ) -> u64 {
        self.push_record(title, description, priority, duration_ms, ())
    }
}
