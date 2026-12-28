//! Reusable [`UndoToastBridge`] for destructive actions: prefers non-blocking toast-based undo
//! recovery over disruptive confirmation modals, with guaranteed **exactly-once** settlement
//! between `on_undo` and optional deferred `on_commit` across EVERY removal path (expiry, dismiss,
//! swipe, capacity eviction, keyed replacement, and clear).
//!
//! Callbacks live in a dedicated per-operation child scope under the [`ToastProvider`]'s scope
//! (so unmounting the originating deleted list row never disposes Undo or deferred commit) and
//! that child scope is disposed immediately on settlement so long-lived sessions never leak.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{
    Callback, ReactiveError, ScopeId, create_child_scope, dispose_scope, in_scope, is_scope_alive,
    on_cleanup,
};

use super::{ToastController, ToastOptions, ToastVariant};

/// Default recovery window for destructive undo toasts (5 seconds).
pub const DEFAULT_UNDO_TOAST_DURATION_MS: u64 = 5_000;

/// Resolution state of one undoable destructive action managed by [`UndoToastBridge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoToastState {
    /// Toast is live and waiting for either user undo or final commit.
    Pending,
    /// User pressed Undo; the destructive edit was reverted and `on_commit` will never fire.
    Undone,
    /// Recovery window elapsed or toast left the queue; `on_commit` ran once.
    Committed,
    /// Toast could not be created (e.g. called outside the owning provider's reactive runtime or
    /// under a borrow conflict); neither `on_undo` nor `on_commit` ran.
    Unavailable,
}

/// Configuration for an undoable destructive action toast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoToastConfig {
    /// Headline describing what was deleted/archived (e.g. `"Thread archived"`).
    pub title: String,
    /// Optional secondary details.
    pub description: Option<String>,
    /// Label on the primary recovery button (default `"Undo"`).
    pub undo_label: String,
    /// Optional label on the secondary cancel/confirm button (e.g. `"Dismiss"`).
    pub cancel_label: Option<String>,
    /// Recovery duration in milliseconds before auto-dismiss (default `5_000`).
    pub duration_ms: u64,
    /// Optional string key to deduplicate rapid repeated actions.
    pub key: Option<String>,
    /// Visual toast severity (default [`ToastVariant::Info`]).
    pub variant: ToastVariant,
}

impl UndoToastConfig {
    /// Creates an undo toast config with `"Undo"` label and 5-second recovery duration.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: None,
            undo_label: String::from("Undo"),
            cancel_label: None,
            duration_ms: DEFAULT_UNDO_TOAST_DURATION_MS,
            key: None,
            variant: ToastVariant::Info,
        }
    }

    /// Sets supporting description copy.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Overrides the undo button label.
    pub fn with_undo_label(mut self, label: impl Into<String>) -> Self {
        self.undo_label = label.into();
        self
    }

    /// Attaches a secondary cancel/dismiss button that commits immediately when pressed.
    pub fn with_cancel_label(mut self, label: impl Into<String>) -> Self {
        self.cancel_label = Some(label.into());
        self
    }

    /// Sets the recovery duration in milliseconds.
    pub fn with_duration_ms(mut self, duration_ms: u64) -> Self {
        self.duration_ms = duration_ms;
        self
    }

    /// Sets a deduplicating string toast key.
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Sets the toast visual severity variant.
    pub fn with_variant(mut self, variant: ToastVariant) -> Self {
        self.variant = variant;
        self
    }
}

struct UndoOp {
    state: Cell<UndoToastState>,
    op_scope: Option<ScopeId>,
    on_undo: RefCell<Option<Box<dyn FnOnce()>>>,
    on_commit: RefCell<Option<Box<dyn FnOnce()>>>,
}

impl UndoOp {
    fn settle_undo(&self) -> bool {
        if self.state.get() != UndoToastState::Pending {
            return false;
        }
        self.state.set(UndoToastState::Undone);
        let _ = self.on_commit.borrow_mut().take();
        if let Some(f) = self.on_undo.borrow_mut().take() {
            f();
        }
        if let Some(sc) = self.op_scope {
            dispose_scope(sc);
        }
        true
    }

    fn settle_commit(&self) -> bool {
        if self.state.get() != UndoToastState::Pending {
            return false;
        }
        self.state.set(UndoToastState::Committed);
        let _ = self.on_undo.borrow_mut().take();
        if let Some(f) = self.on_commit.borrow_mut().take() {
            f();
        }
        if let Some(sc) = self.op_scope {
            dispose_scope(sc);
        }
        true
    }

    fn settle_on_teardown(&self) {
        if self.state.get() != UndoToastState::Pending {
            return;
        }
        self.state.set(UndoToastState::Committed);
        let _ = self.on_undo.borrow_mut().take();
        if let Some(f) = self.on_commit.borrow_mut().take() {
            f();
        }
    }

    fn invalidate(&self) {
        if self.state.get() == UndoToastState::Pending {
            self.state.set(UndoToastState::Committed);
        }
        let _ = self.on_undo.borrow_mut().take();
        let _ = self.on_commit.borrow_mut().take();
    }
}

/// Handle to one live undoable action toast guaranteeing at-most-once settlement and revision-safe
/// dismissal (a stale handle can never undo or dismiss a newer keyed toast).
#[derive(Clone)]
pub struct UndoToastHandle {
    id: u64,
    revision: u64,
    ctrl: ToastController,
    op: Rc<UndoOp>,
}

impl UndoToastHandle {
    /// Returns the numeric toast ID inside the [`ToastController`].
    #[inline]
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Returns the monotonic revision stamped on this toast record.
    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns the current settlement state (`Pending`, `Undone`, or `Committed`).
    #[inline]
    pub fn state(&self) -> UndoToastState {
        self.op.state.get()
    }

    /// Reverts the destructive action once (no-op if already settled, provider disposed, or
    /// called outside the owning reactive runtime) and dismisses ONLY this record's
    /// `(id, revision)` from the toast queue.
    pub fn undo(&self) -> bool {
        match self.ctrl.storage_status() {
            Ok(()) => {
                if !is_scope_alive(self.ctrl.scope_id()) {
                    self.op.invalidate();
                    return false;
                }
            }
            Err(ReactiveError::Disposed) => {
                self.op.invalidate();
                return false;
            }
            // Outside any runtime or inside a foreign live runtime: never panic and never
            // invalidate/drop the live pending operation belonging to another runtime.
            Err(_) => return false,
        }
        if !self.op.settle_undo() {
            return false;
        }
        let _ = self.ctrl.dismiss_if_revision(self.id, self.revision);
        true
    }

    /// Finalizes the destructive action once if still `Pending` (no-op if provider disposed or
    /// called outside the owning reactive runtime) and dismisses ONLY this record's
    /// `(id, revision)` from the toast queue.
    pub fn commit_if_pending(&self) -> bool {
        match self.ctrl.storage_status() {
            Ok(()) => {
                if !is_scope_alive(self.ctrl.scope_id()) {
                    self.op.invalidate();
                    return false;
                }
            }
            Err(ReactiveError::Disposed) => {
                self.op.invalidate();
                return false;
            }
            Err(_) => return false,
        }
        if !self.op.settle_commit() {
            return false;
        }
        let _ = self.ctrl.dismiss_if_revision(self.id, self.revision);
        true
    }
}

/// Reusable bridge connecting destructive edits to an interactive Undo toast notification.
pub struct UndoToastBridge;

impl UndoToastBridge {
    /// Pushes a destructive-action toast with an `"Undo"` button, optional `cancel` button, and a
    /// centralized `on_remove` hook bound inside a dedicated child scope under `ctrl.scope_id()`
    /// (surviving originating row unmount and disposing itself cleanly upon settlement).
    pub fn trigger(
        ctrl: ToastController,
        config: UndoToastConfig,
        on_undo: impl FnOnce() + 'static,
        on_commit: Option<Box<dyn FnOnce()>>,
    ) -> UndoToastHandle {
        let owner_scope = match ctrl.storage_status() {
            Ok(()) => match create_child_scope(ctrl.scope_id()) {
                Some(sc) => sc,
                None => {
                    // Provider scope is actually disposed: finalize destructive commit once.
                    let op = Rc::new(UndoOp {
                        state: Cell::new(UndoToastState::Committed),
                        op_scope: None,
                        on_undo: RefCell::new(None),
                        on_commit: RefCell::new(None),
                    });
                    drop(on_undo);
                    if let Some(commit) = on_commit {
                        commit();
                    }
                    return UndoToastHandle {
                        id: 0,
                        revision: 0,
                        ctrl,
                        op,
                    };
                }
            },
            Err(ReactiveError::Disposed) => {
                // Provider storage is actually disposed: finalize destructive commit once.
                let op = Rc::new(UndoOp {
                    state: Cell::new(UndoToastState::Committed),
                    op_scope: None,
                    on_undo: RefCell::new(None),
                    on_commit: RefCell::new(None),
                });
                drop(on_undo);
                if let Some(commit) = on_commit {
                    commit();
                }
                return UndoToastHandle {
                    id: 0,
                    revision: 0,
                    ctrl,
                    op,
                };
            }
            // WrongRuntime / NoCurrentRuntime / BorrowConflict: provider is NOT disposed; do NOT
            // fire `on_commit` prematurely or claim `Committed` — return `Unavailable`.
            Err(_) => {
                let op = Rc::new(UndoOp {
                    state: Cell::new(UndoToastState::Unavailable),
                    op_scope: None,
                    on_undo: RefCell::new(None),
                    on_commit: RefCell::new(None),
                });
                drop(on_undo);
                drop(on_commit);
                return UndoToastHandle {
                    id: 0,
                    revision: 0,
                    ctrl,
                    op,
                };
            }
        };
        let op = Rc::new(UndoOp {
            state: Cell::new(UndoToastState::Pending),
            op_scope: Some(owner_scope),
            on_undo: RefCell::new(Some(Box::new(on_undo))),
            on_commit: RefCell::new(on_commit),
        });

        let (undo_cb, commit_on_remove, cancel_cb) = in_scope(owner_scope, || {
            let op_teardown = Rc::clone(&op);
            on_cleanup(move || op_teardown.settle_on_teardown());
            let op_u = Rc::clone(&op);
            let undo_cb = Callback::new(move |()| {
                let _ = op_u.settle_undo();
            });
            let op_r = Rc::clone(&op);
            let commit_on_remove = Callback::new(move |()| {
                let _ = op_r.settle_commit();
            });
            let cancel_cb = config.cancel_label.as_ref().map(|_| {
                let op_c = Rc::clone(&op);
                Callback::new(move |()| {
                    let _ = op_c.settle_commit();
                })
            });
            (undo_cb, commit_on_remove, cancel_cb)
        });

        let mut opts = ToastOptions::new(config.title)
            .with_variant(config.variant)
            .with_duration_ms(Some(config.duration_ms))
            .with_action(config.undo_label, undo_cb)
            .with_on_remove(commit_on_remove);
        if let Some(desc) = config.description {
            opts = opts.with_description(desc);
        }
        if let Some(key) = config.key {
            opts = opts.with_key(key);
        }
        if let (Some(cancel_label), Some(cb)) = (config.cancel_label, cancel_cb) {
            opts = opts.with_cancel(cancel_label, cb);
        }

        let (id, revision) = ctrl.push_with_revision(opts);
        UndoToastHandle {
            id,
            revision,
            ctrl,
            op,
        }
    }

    /// Convenience helper pairing an undo closure with a deferred commit closure (no manual
    /// `Callback` scoping required — both live in the provider-owned per-operation child scope).
    pub fn trigger_with_commit(
        ctrl: ToastController,
        config: UndoToastConfig,
        on_undo: impl FnOnce() + 'static,
        on_commit: impl FnOnce() + 'static,
    ) -> UndoToastHandle {
        Self::trigger(ctrl, config, on_undo, Some(Box::new(on_commit)))
    }

    /// One-line helper for immediate undoable edits (e.g. deleting/archiving an item).
    pub fn push(
        ctrl: ToastController,
        title: impl Into<String>,
        on_undo: impl FnOnce() + 'static,
    ) -> UndoToastHandle {
        Self::trigger(ctrl, UndoToastConfig::new(title), on_undo, None)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_reactive::{ReactiveRuntime, is_scope_alive};

    use super::*;
    use crate::components::feedback::toast::use_toast;

    #[test]
    fn undo_toast_bridge_settles_exactly_once_and_disposes_op_scope() {
        let rt = ReactiveRuntime::new();
        rt.run(|| {
            let ctrl = use_toast();
            let undone = Rc::new(Cell::new(0u32));
            let committed = Rc::new(Cell::new(0u32));
            let u = Rc::clone(&undone);
            let c = Rc::clone(&committed);

            // 1. Undo wins once and disposes its per-operation child scope.
            let handle = UndoToastBridge::trigger_with_commit(
                ctrl,
                UndoToastConfig::new("Deleted note")
                    .with_cancel_label("Keep deleted")
                    .with_key("delete-note-1"),
                move || u.set(u.get() + 1),
                move || c.set(c.get() + 1),
            );
            let sc1 = handle.op.op_scope.expect("op child scope");
            assert!(is_scope_alive(sc1));
            assert!(handle.undo());
            assert!(
                !is_scope_alive(sc1),
                "op child scope must dispose on undo settlement"
            );
            assert!(!handle.undo());
            assert!(!handle.commit_if_pending());
            assert_eq!((undone.get(), committed.get()), (1, 0));
            assert!(ctrl.is_empty());

            // 2. Expiry automatically runs deferred commit once and disposes child scope.
            let c2 = Rc::clone(&committed);
            let h2 = UndoToastBridge::trigger_with_commit(
                ctrl,
                UndoToastConfig::new("Archived thread").with_duration_ms(500),
                || {},
                move || c2.set(c2.get() + 1),
            );
            let sc2 = h2.op.op_scope.expect("op child scope");
            assert_eq!(ctrl.tick(500), vec![h2.id()]);
            assert_eq!(h2.state(), UndoToastState::Committed);
            assert!(
                !is_scope_alive(sc2),
                "op child scope must dispose on expiry commit"
            );
            assert_eq!(committed.get(), 1);
            assert!(!h2.undo());

            // 3. Keyed replacement settles previous action and stale handle cannot touch new toast.
            let c3 = Rc::clone(&committed);
            let h3 = UndoToastBridge::trigger_with_commit(
                ctrl,
                UndoToastConfig::new("Deleted A").with_key("del"),
                || {},
                move || c3.set(c3.get() + 1),
            );
            let h4 = UndoToastBridge::trigger(
                ctrl,
                UndoToastConfig::new("Deleted B").with_key("del"),
                || {},
                None,
            );
            assert_eq!(h3.state(), UndoToastState::Committed);
            assert_eq!(committed.get(), 2);
            assert!(!h3.undo());
            assert_eq!(ctrl.len(), 1);
            assert_eq!(ctrl.items()[0].revision, h4.revision());

            // 4. Disposing the provider scope settles pending undo ops cleanly and a retained
            // handle never panics or runs stale closures after teardown.
            let prov_scope = create_child_scope(nativeview_reactive::current_scope_id()).unwrap();
            let undone_dead = Rc::new(Cell::new(0u32));
            let committed_dead = Rc::new(Cell::new(0u32));
            let ud = Rc::clone(&undone_dead);
            let cd = Rc::clone(&committed_dead);
            let (dead_ctrl, dead_handle) = in_scope(prov_scope, || {
                let c_local = ToastController::new_in_current_scope(4);
                let h = UndoToastBridge::trigger_with_commit(
                    c_local,
                    UndoToastConfig::new("Disposed provider"),
                    move || ud.set(ud.get() + 1),
                    move || cd.set(cd.get() + 1),
                );
                (c_local, h)
            });
            dispose_scope(prov_scope);
            assert_eq!(dead_handle.state(), UndoToastState::Committed);
            assert_eq!((undone_dead.get(), committed_dead.get()), (0, 1));
            assert!(!dead_handle.undo());
            assert!(!dead_handle.commit_if_pending());
            let post_dead = UndoToastBridge::push(dead_ctrl, "After teardown", || {});
            assert_eq!(post_dead.state(), UndoToastState::Committed);
            assert!(!post_dead.undo());
        });

        // 5. Retaining a handle across runtimes or calling outside `rt.run()` must never panic
        // and must leave the pending operation untouched for its owning runtime.
        let rt_a = ReactiveRuntime::new();
        let rt_b = ReactiveRuntime::new();
        let cross_undone = Rc::new(Cell::new(0u32));
        let cu = Rc::clone(&cross_undone);
        let (ctrl_a, retained) = rt_a.run(|| {
            let ctrl = use_toast();
            let h = UndoToastBridge::trigger_with_commit(
                ctrl,
                UndoToastConfig::new("Cross runtime"),
                move || cu.set(cu.get() + 1),
                || {},
            );
            (ctrl, h)
        });
        assert!(
            !retained.undo(),
            "outside any runtime returns false without panicking"
        );
        assert!(!retained.commit_if_pending());
        assert_eq!(retained.state(), UndoToastState::Pending);
        let foreign_commits = Rc::new(Cell::new(0u32));
        let fc1 = Rc::clone(&foreign_commits);
        let h_outside = UndoToastBridge::trigger_with_commit(
            ctrl_a,
            UndoToastConfig::new("Outside runtime trigger"),
            || {},
            move || fc1.set(fc1.get() + 1),
        );
        assert_eq!(h_outside.state(), UndoToastState::Unavailable);
        rt_b.run(|| {
            assert!(
                !retained.undo(),
                "foreign live runtime returns false without invalidating"
            );
            assert!(!retained.commit_if_pending());
            let fc2 = Rc::clone(&foreign_commits);
            let h_foreign = UndoToastBridge::trigger_with_commit(
                ctrl_a,
                UndoToastConfig::new("Foreign runtime trigger"),
                || {},
                move || fc2.set(fc2.get() + 1),
            );
            assert_eq!(h_foreign.state(), UndoToastState::Unavailable);
        });
        assert_eq!(
            foreign_commits.get(),
            0,
            "WrongRuntime/NoCurrentRuntime trigger must NOT run on_commit"
        );
        assert_eq!(
            retained.state(),
            UndoToastState::Pending,
            "foreign call must keep op pending"
        );
        rt_a.run(|| {
            assert!(retained.undo(), "owning runtime can still settle undo once");
        });
        assert_eq!(
            (retained.state(), cross_undone.get()),
            (UndoToastState::Undone, 1)
        );
    }
}
