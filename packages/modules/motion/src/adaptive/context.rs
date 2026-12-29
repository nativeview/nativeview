//! Per-scope open edges and a shared app counter store.

use std::{cell::RefCell, rc::Rc};

use nativeview_abi::hash::HashMap;
use nativeview_reactive::{ScopeId, batch, current_scope_id, provide_context, try_is_scope_alive, try_use_context, untrack};

use super::{MotionPreference, VisitCounterStore, VisitDecay, VisitDecayPolicy};

/// Shared timing policy and counters. Install once in an ancestor scope.
#[derive(Clone)]
pub struct VisitDecayContext {
    store: Rc<dyn VisitCounterStore>,
    policy: VisitDecayPolicy,
}

impl VisitDecayContext {
    /// Associates the same store and decay policy with all descendant surfaces.
    pub fn new(store: impl VisitCounterStore + 'static, policy: VisitDecayPolicy) -> Self {
        Self {
            store: Rc::new(store),
            policy,
        }
    }
}

/// Provides a [`VisitDecayContext`] for this scope and its descendants.
pub fn provide_visit_decay(context: VisitDecayContext) {
    provide_context(context);
}

struct Visits {
    scope: ScopeId,
    entries: RefCell<HashMap<String, (bool, u32)>>,
}

/// Records the first open in this reactive scope and each subsequent closed-to-open
/// edge. Pass the current open state on each evaluation, including closes. During
/// exit the last visit stays available. A new mount has its own scope and edge.
///
/// Re-reading a surface, changing the motion preference, or reading from another
/// channel in the same scope never increments an already open surface. Without a
/// provider this returns first-visit timing and still honors reduced motion.
pub fn use_visit_decay(surface: &str, open: bool, preference: MotionPreference) -> VisitDecay {
    let Some(cx) = try_use_context::<VisitDecayContext>() else {
        return VisitDecayPolicy::default().resolve(1, preference);
    };
    let scope = current_scope_id();
    if try_is_scope_alive(scope) != Some(true) {
        return cx.policy.resolve(1, preference);
    }
    let visits = try_use_context::<Rc<Visits>>()
        .filter(|v| v.scope == scope)
        .unwrap_or_else(|| {
            let visits = Rc::new(Visits { scope, entries: RefCell::default() });
            provide_context(visits.clone());
            visits
        });
    let mut entries = visits.entries.borrow_mut();
    let (was_open, count) = entries.get(surface).copied().unwrap_or((false, 0));
    if open == was_open {
        return cx.policy.resolve(count, preference);
    }
    // Reserve the edge before app storage runs. A store can synchronously
    // read this hook or write a signal that triggers another evaluation.
    let pending = (open, count.max(1));
    if let Some(entry) = entries.get_mut(surface) {
        *entry = pending;
    } else {
        entries.insert(surface.to_owned(), pending);
    }
    drop(entries);
    if !open {
        return cx.policy.resolve(count, preference);
    }
    // Let reactive readers see the recorded count when the store flushes.
    let count = batch(|| {
        let count = untrack(|| cx.store.record_visit(surface));
        if let Some(entry) = visits.entries.borrow_mut().get_mut(surface) {
            entry.1 = count;
        }
        count
    });
    cx.policy.resolve(count, preference)
}
