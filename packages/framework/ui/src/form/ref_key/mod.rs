//! Canonical field identity ([`FieldRef`]), stable array row IDs ([`ArrayRowId`]), single-use
//! validation tokens ([`FieldValidationToken`]), injectable wall-clock ([`FormClock`]), explicit
//! array snapshots ([`DraftArraySnapshot`]), and `FormController` ref/async/max-length methods.

mod ops;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::rc::Rc;

use nativeview_primitives::craft::is_secret_field_key;

use crate::form::schema::FormSchema;
use crate::form::value::{DraftValue, format_array_field_path, parse_array_path};

/// Default draft TTL (7 days in milliseconds).
pub const DEFAULT_FORM_DRAFT_TTL_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// Stable, monotonically allocated identifier for one row inside a dynamic field array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArrayRowId(pub u64);

/// Canonical identity for any field in [`FormController`]: either a flat/nested scalar path or a
/// dynamic array row cell addressed by its stable [`ArrayRowId`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FieldRef {
    /// Flat or nested scalar field path (e.g. `"email"`, `"address.city"`).
    Scalar(String),
    /// Dynamic field array cell addressed by stable [`ArrayRowId`].
    ArrayCell {
        /// Array name/prefix (e.g. `"items"` or `"orders.items"`).
        array: String,
        /// Stable row identifier.
        row_id: ArrayRowId,
        /// Subfield path within the row (e.g. `"sku"`, `"address.city"`, or `""`).
        subfield: String,
    },
}

impl FieldRef {
    /// Constructs a scalar [`FieldRef`].
    #[inline]
    pub fn scalar(path: impl Into<String>) -> Self {
        Self::Scalar(path.into())
    }

    /// Constructs an array-cell [`FieldRef`].
    #[inline]
    pub fn array_cell(
        array: impl Into<String>,
        row_id: ArrayRowId,
        subfield: impl Into<String>,
    ) -> Self {
        Self::ArrayCell {
            array: array.into(),
            row_id,
            subfield: subfield.into(),
        }
    }

    /// Formats a display/positional path when `row_index` is known (for array cells) or returns
    /// the scalar path directly.
    #[must_use]
    pub fn format_with_index(&self, row_index: Option<usize>) -> Option<String> {
        match self {
            Self::Scalar(s) => Some(s.clone()),
            Self::ArrayCell {
                array, subfield, ..
            } => row_index.map(|i| format_array_field_path(array, i, subfield)),
        }
    }

    /// Stable target key used for [`crate::parts::FocusScrollController`] registration so moving
    /// an array row keeps focus & scroll bound to the exact row instance.
    #[must_use]
    pub fn focus_target_key(&self) -> String {
        match self {
            Self::Scalar(s) => format!("s:{s}"),
            Self::ArrayCell {
                array,
                row_id,
                subfield,
            } => {
                format!("a:{array}#{}:{}", row_id.0, subfield)
            }
        }
    }
}

/// Non-reusable validation token tying an in-flight async validation to a canonical [`FieldRef`],
/// a monotonic controller-issued `validation_id`, and a field `generation`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FieldValidationToken {
    /// Canonical scalar or stable-row-ID array cell being validated.
    pub target: FieldRef,
    /// Monotonic controller-issued validation ID (never reused across resets/replacements).
    pub validation_id: u64,
    /// Field value generation captured when validation began.
    pub generation: u64,
}

/// Injectable wall-clock closure returning epoch milliseconds (`Option<u64>` when unavailable).
pub type FormClock = Rc<dyn Fn() -> Option<u64>>;

/// Multi-tenant draft scope isolating persisted drafts by `(user, org, form)`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DraftScope {
    /// Authenticated user identifier (or `"anonymous"`).
    pub user: String,
    /// Organization / workspace / tenant identifier.
    pub org: String,
    /// Logical form identifier (e.g. `"checkout"`, `"profile-settings"`).
    pub form: String,
}

impl DraftScope {
    /// Creates a multi-tenant [`DraftScope`] for `(user, org, form)`.
    pub fn new(user: impl Into<String>, org: impl Into<String>, form: impl Into<String>) -> Self {
        Self {
            user: user.into(),
            org: org.into(),
            form: form.into(),
        }
    }
    /// Returns the canonical collision-free length-prefixed storage key for this tenant scope.
    #[must_use]
    pub fn storage_key(&self) -> String {
        format!(
            "u{}:{}|o{}:{}|f{}:{}",
            self.user.len(),
            self.user,
            self.org.len(),
            self.org,
            self.form.len(),
            self.form
        )
    }
}

/// Hardening policy applied when persisting and loading form drafts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftPolicy {
    /// Optional time-to-live in milliseconds (`None` disables TTL expiry).
    pub ttl_ms: Option<u64>,
    /// Automatically strip sensitive keys (`password`, `token`, `otp`, `secret`, `cvv`, etc.).
    pub strip_secrets: bool,
    /// Extra application-specific field names, indexed paths, or wildcard paths to strip.
    pub extra_redacted_keys: Vec<String>,
}

impl Default for DraftPolicy {
    fn default() -> Self {
        Self {
            ttl_ms: Some(DEFAULT_FORM_DRAFT_TTL_MS),
            strip_secrets: true,
            extra_redacted_keys: Vec::new(),
        }
    }
}

impl DraftPolicy {
    /// Configures the draft TTL in milliseconds (`None` disables expiry).
    #[inline]
    pub fn with_ttl_ms(mut self, ttl_ms: Option<u64>) -> Self {
        self.ttl_ms = ttl_ms;
        self
    }
    /// Sets whether secret keys are automatically stripped before saving.
    #[inline]
    pub const fn with_strip_secrets(mut self, strip_secrets: bool) -> Self {
        self.strip_secrets = strip_secrets;
        self
    }
    /// Adds an extra key/path (flat, indexed, or wildcard) to strip before saving drafts.
    pub fn with_redacted_key(mut self, key: impl Into<String>) -> Self {
        self.extra_redacted_keys.push(key.into());
        self
    }
    /// Returns `true` when `key` must be omitted from persisted drafts under this policy.
    pub fn should_strip_key(&self, key: &str) -> bool {
        (self.strip_secrets && is_secret_field_key(key))
            || self
                .extra_redacted_keys
                .iter()
                .any(|k| k.eq_ignore_ascii_case(key))
    }
}

/// Canonical per-cell redaction predicate reusing caller `scratch` (zero heap allocs per cell,
/// including exact AND wildcard schema sensitivity lookup).
pub(crate) fn should_redact_array_cell(
    policy: &DraftPolicy,
    schema: Option<&FormSchema>,
    arr_name: &str,
    idx: usize,
    sub: &str,
    scratch: &mut String,
) -> bool {
    if !sub.is_empty() && policy.should_strip_key(sub) {
        return true;
    }
    scratch.clear();
    let _ = if sub.is_empty() {
        write!(scratch, "{arr_name}[{idx}]")
    } else {
        write!(scratch, "{arr_name}[{idx}].{sub}")
    };
    if policy.should_strip_key(scratch) || schema.is_some_and(|s| s.is_sensitive_exact(scratch)) {
        return true;
    }
    scratch.clear();
    let _ = if sub.is_empty() {
        scratch.push_str(arr_name);
        Ok(())
    } else {
        write!(scratch, "{arr_name}.{sub}")
    };
    if policy.should_strip_key(scratch) {
        return true;
    }
    scratch.clear();
    let _ = if sub.is_empty() {
        write!(scratch, "{arr_name}[]")
    } else {
        write!(scratch, "{arr_name}[].{sub}")
    };
    policy.should_strip_key(scratch) || schema.is_some_and(|s| s.is_sensitive_exact(scratch))
}

/// Canonical per-path redaction predicate applied identically on BOTH save and restore (0 alloc).
/// Paths with chained or nested indices (`items[0].tags[2]`, `grid[1][2]`) are additionally
/// matched in their all-wildcard form (`items[].tags[]`, `grid[][]`).
pub(crate) fn should_redact_field(
    policy: &DraftPolicy,
    schema: Option<&FormSchema>,
    path: &str,
    scratch: &mut String,
) -> bool {
    if policy.should_strip_key(path)
        || schema.is_some_and(|s| s.is_sensitive_in_scratch(path, scratch))
    {
        return true;
    }
    if let Some((arr, idx, sub)) = parse_array_path(path)
        && should_redact_array_cell(policy, schema, arr, idx, sub, scratch)
    {
        return true;
    }
    write_wildcard_path(path, scratch)
        && (policy.should_strip_key(scratch)
            || schema.is_some_and(|s| s.is_sensitive_exact(scratch)))
}

/// Writes `path` with every `[index]` replaced by `[]` into `scratch`; returns `true` when at
/// least one index was rewritten.
fn write_wildcard_path(path: &str, scratch: &mut String) -> bool {
    scratch.clear();
    let (mut rest, mut rewrote) = (path, false);
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']') else {
            break;
        };
        scratch.push_str(&rest[..open]);
        scratch.push_str("[]");
        rewrote = true;
        rest = &rest[open + close + 1..];
    }
    scratch.push_str(rest);
    rewrote
}

/// Explicit persisted structure of one dynamic array in a binary `NV_FORM_DRAFT_V02` envelope,
/// preserving exact stable [`ArrayRowId`]s, row count, row order, and empty rows across reload
/// and live cross-tab sync.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DraftArraySnapshot {
    /// Stable row identifiers aligned 1:1 with `rows` (empty if constructed without explicit IDs).
    pub row_ids: Vec<ArrayRowId>,
    /// Ordered rows; each row maps subfield name -> typed [`DraftValue`].
    pub rows: Vec<BTreeMap<String, DraftValue>>,
}

/// Event broadcast when a form draft changes or is cleared in another tab or controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftSyncEvent {
    /// Draft under `key` was updated by `writer_id` to `revision`.
    Updated {
        /// Canonical draft storage key.
        key: String,
        /// Monotonic draft revision.
        revision: u64,
        /// Unique tab/controller writer identity.
        writer_id: u64,
    },
    /// Draft under `key` was cleared by `writer_id` at `revision`.
    Cleared {
        /// Canonical draft storage key.
        key: String,
        /// Monotonic draft revision of the clear.
        revision: u64,
        /// Unique tab/controller writer identity.
        writer_id: u64,
    },
}

impl DraftSyncEvent {
    /// Returns the draft key associated with this sync event.
    #[inline]
    pub fn key(&self) -> &str {
        match self {
            Self::Updated { key, .. } | Self::Cleared { key, .. } => key.as_str(),
        }
    }
    /// Returns the revision stamped on this sync event.
    #[inline]
    pub const fn revision(&self) -> u64 {
        match self {
            Self::Updated { revision, .. } | Self::Cleared { revision, .. } => *revision,
        }
    }
    /// Returns the writer ID that emitted this event.
    #[inline]
    pub const fn writer_id(&self) -> u64 {
        match self {
            Self::Updated { writer_id, .. } | Self::Cleared { writer_id, .. } => *writer_id,
        }
    }
    /// Deterministic rank `(revision, writer_id)` matching draft metadata rank.
    #[inline]
    pub const fn rank(&self) -> (u64, u64) {
        (self.revision(), self.writer_id())
    }
}

type SyncListener = Rc<dyn Fn(&DraftSyncEvent)>;

/// Lightweight cross-tab / cross-controller draft synchronization hub preserving monotonic rank.
#[derive(Clone, Default)]
pub struct FormDraftSyncHub {
    inner: Rc<RefCell<SyncHubInner>>,
}

#[derive(Default)]
struct SyncHubInner {
    next_id: u64,
    listeners: BTreeMap<u64, SyncListener>,
    last_events: BTreeMap<String, DraftSyncEvent>,
}

/// Subscription handle automatically unsubscribing from [`FormDraftSyncHub`] on drop.
pub struct DraftSyncSubscription {
    hub: FormDraftSyncHub,
    id: u64,
}

impl Drop for DraftSyncSubscription {
    fn drop(&mut self) {
        self.hub.inner.borrow_mut().listeners.remove(&self.id);
    }
}

impl FormDraftSyncHub {
    /// Creates a new isolated cross-tab sync hub.
    pub fn new() -> Self {
        Self::default()
    }

    /// Subscribes `listener` to draft sync events, returning an RAII [`DraftSyncSubscription`].
    pub fn subscribe<F: Fn(&DraftSyncEvent) + 'static>(
        &self,
        listener: F,
    ) -> DraftSyncSubscription {
        let mut inner = self.inner.borrow_mut();
        let id = inner.next_id.wrapping_add(1).max(1);
        inner.next_id = id;
        inner.listeners.insert(id, Rc::new(listener));
        DraftSyncSubscription {
            hub: self.clone(),
            id,
        }
    }

    /// Publishes `event` to all registered subscribers, keeping `last_events` monotonic by rank.
    pub fn publish(&self, event: DraftSyncEvent) {
        let callbacks: Vec<SyncListener> = {
            let mut inner = self.inner.borrow_mut();
            if inner
                .last_events
                .get(event.key())
                .is_none_or(|prev| event.rank() >= prev.rank())
            {
                inner
                    .last_events
                    .insert(event.key().to_owned(), event.clone());
            }
            inner.listeners.values().cloned().collect()
        };
        for cb in callbacks {
            cb(&event);
        }
    }

    /// Returns the highest-ranked event published for `key`, if any.
    pub fn latest_event(&self, key: &str) -> Option<DraftSyncEvent> {
        self.inner.borrow().last_events.get(key).cloned()
    }
}
