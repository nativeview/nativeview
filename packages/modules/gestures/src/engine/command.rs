//! App-driven transitions: [`GestureStateManager`] (handed to manual recognizers' callbacks)
//! queues [`GestureCommand`]s on a [`GestureCommandQueue`], which carries them to the engine; it
//! applies them at its next callback (a non-empty queue demands the next frame).
//!
//! The other way, an engine whose host goes on with the samples of a contact it took says which node has it
//! ([`GestureCommandQueue::take_over`]), and the view layer gives the node that pointer.
//!
//! An engine embedded in a host (`RuntimeGestureEngine`, the web host) publishes its queue for its
//! surface on its thread ([`GestureCommandQueue::publish`]) so the view layer dispatching that
//! surface's events finds it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_abi::{NodeId, SurfaceId};
use nativeview_engine::tracker::{MAX_ACTIVE_POINTERS, PointerKey};

use super::notice::{Notices, Said};

/// Commands buffered between two engine callbacks.
pub const MAX_PENDING_COMMANDS: usize = 16;

/// A transition the app requests.
pub use crate::spec::GestureCommandAction as CommandAction;

/// One requested transition of recognizer `slot` on `node`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GestureCommand {
    /// The gesture node.
    pub node: NodeId,
    /// The recognizer's slot.
    pub slot: u16,
    /// The transition.
    pub action: CommandAction,
}

/// Drives one manual recognizer (or a pan with `manual_activation`) from app code: each call
/// queues a [`GestureCommand`] the engine applies at its next callback.
#[derive(Debug, Clone)]
pub struct GestureStateManager {
    queue: GestureCommandQueue,
    node: NodeId,
    slot: u16,
}

impl GestureStateManager {
    /// The manager of recognizer `slot` on `node`, queueing into `queue`.
    pub fn new(queue: GestureCommandQueue, node: NodeId, slot: u16) -> Self {
        Self { queue, node, slot }
    }

    /// The gesture node.
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// The recognizer's slot.
    pub fn slot(&self) -> u16 {
        self.slot
    }

    fn command(&self, action: CommandAction) -> bool {
        self.queue.push(GestureCommand {
            node: self.node,
            slot: self.slot,
            action,
        })
    }

    /// Requests `Began`; `false` when the queue is full.
    pub fn begin(&self) -> bool {
        self.command(CommandAction::Begin)
    }

    /// Requests `Active`; `false` when the queue is full.
    pub fn activate(&self) -> bool {
        self.command(CommandAction::Activate)
    }

    /// Requests failure / cancellation; `false` when the queue is full.
    pub fn fail(&self) -> bool {
        self.command(CommandAction::Fail)
    }

    /// Requests `End`; `false` when the queue is full.
    pub fn end(&self) -> bool {
        self.command(CommandAction::End)
    }
}

#[derive(Debug, Default)]
struct Ring {
    items: [Option<GestureCommand>; MAX_PENDING_COMMANDS],
    len: usize,
    /// The pointers that recognizers took, until the view layer learns of them.
    taken: [Option<(PointerKey, NodeId)>; MAX_ACTIVE_POINTERS],
    /// What the surface says about contacts, until the engine hears of it.
    notices: Notices,
}

impl Ring {
    fn forget(&mut self, key: PointerKey) {
        for taken in &mut self.taken {
            let _old = taken.take_if(|(taken, _)| *taken == key);
        }
        self.notices.forget(key);
    }
}

/// A cloneable handle to an engine's command queue (fixed capacity, no allocation per command).
#[derive(Debug, Clone, Default)]
pub struct GestureCommandQueue(Arc<Mutex<Ring>>);

impl GestureCommandQueue {
    /// Queues `cmd`; `false` when [`MAX_PENDING_COMMANDS`] are already waiting.
    pub fn push(&self, cmd: GestureCommand) -> bool {
        let mut r = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if r.len == MAX_PENDING_COMMANDS {
            return false;
        }
        let at = r.len;
        r.items[at] = Some(cmd);
        r.len += 1;
        drop(r);
        if at == 0 {
            self.wake();
        }
        true
    }

    /// A recognizer of `node` took the pointer `key`, and the host still sends its samples to the app. The node gets
    /// the pointer with its next gesture event.
    pub fn take_over(&self, key: PointerKey, node: NodeId) {
        let mut r = self.0.lock().unwrap_or_else(|e| e.into_inner());
        r.forget(key);
        if let Some(free) = r.taken.iter_mut().find(|taken| taken.is_none()) {
            *free = Some((key, node));
        }
    }

    /// The pointer `key` goes down anew. Nothing holds of what was said about it before.
    pub(crate) fn forget_pointer(&self, key: PointerKey) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).forget(key);
    }

    /// The pointers that recognizers of `node` took since the last call.
    pub fn taken_by(&self, node: NodeId) -> [Option<PointerKey>; MAX_ACTIVE_POINTERS] {
        let mut r = self.0.lock().unwrap_or_else(|e| e.into_inner());
        r.taken.each_mut().map(|taken| taken.take_if(|(_, by)| *by == node).map(|(key, _)| key))
    }

    fn key(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }

    /// Calls `waker` on this thread whenever a command lands in the empty queue (a host whose
    /// frames run on demand schedules one); `None` removes it.
    pub fn set_waker(&self, waker: Option<Waker>) {
        let key = self.key();
        WAKERS.with_borrow_mut(|w| {
            w.retain(|(k, _)| *k != key);
            if let Some(f) = waker {
                w.push((key, f));
            }
        });
    }

    fn wake(&self) {
        let key = self.key();
        let waker = WAKERS.with_borrow(|w| w.iter().find(|(k, _)| *k == key).map(|(_, f)| Rc::clone(f)));
        if let Some(f) = waker {
            f();
        }
    }

    /// Tells the engine what the surface decided about a contact. It applies at the next callback, before the next sample.
    pub fn notify(&self, said: Said) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).notices.push(said);
        self.wake();
    }

    pub(crate) fn take_notices(&self) -> Notices {
        std::mem::take(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()).notices)
    }

    /// Commands or notices are waiting.
    pub fn is_pending(&self) -> bool {
        let r = self.0.lock().unwrap_or_else(|e| e.into_inner());
        r.len > 0 || !r.notices.is_empty()
    }

    /// Moves every waiting command into `out` (in order), returning how many.
    pub(crate) fn drain(&self, out: &mut [Option<GestureCommand>; MAX_PENDING_COMMANDS]) -> usize {
        let mut r = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let n = r.len;
        out[..n].copy_from_slice(&r.items[..n]);
        r.items = [None; MAX_PENDING_COMMANDS];
        r.len = 0;
        n
    }
}

/// A callback that schedules the engine's next frame.
type Waker = Rc<dyn Fn()>;

thread_local! {
    /// The queues published per surface on this thread (engines run on the UI thread that also
    /// dispatches the view layer's events).
    static PUBLISHED: RefCell<Vec<(SurfaceId, GestureCommandQueue)>> = const { RefCell::new(Vec::new()) };
    /// Queue wakers by queue identity.
    static WAKERS: RefCell<Vec<(usize, Waker)>> = const { RefCell::new(Vec::new()) };
    /// Live [`HostEngineMark`]s on this thread.
    static HOST_ENGINES: Cell<u32> = const { Cell::new(0) };
}

/// Held by every engine a host scene runs (`RuntimeGestureEngine`, the web host's): while one is
/// alive on a thread, the view layer on that thread leaves recognition to it
/// ([`host_engine_installed`]) instead of recognizing itself.
#[derive(Debug)]
pub struct HostEngineMark(());

impl Default for HostEngineMark {
    fn default() -> Self {
        HOST_ENGINES.set(HOST_ENGINES.get() + 1);
        Self(())
    }
}

impl Drop for HostEngineMark {
    fn drop(&mut self) {
        HOST_ENGINES.set(HOST_ENGINES.get().saturating_sub(1));
    }
}

/// A host scene on this thread runs a gesture engine (a [`HostEngineMark`] is alive).
pub fn host_engine_installed() -> bool {
    HOST_ENGINES.get() > 0
}

impl GestureCommandQueue {
    /// Publishes this queue as `surface`'s engine queue on this thread (replacing a previous
    /// one).
    pub fn publish(&self, surface: SurfaceId) {
        PUBLISHED.with_borrow_mut(|p| {
            p.retain(|(s, _)| *s != surface);
            p.push((surface, self.clone()));
        });
    }

    /// Withdraws this queue if it is `surface`'s published queue.
    pub fn unpublish(&self, surface: SurfaceId) {
        PUBLISHED.with_borrow_mut(|p| {
            p.retain(|(s, q)| !(*s == surface && Arc::ptr_eq(&q.0, &self.0)));
        });
    }

    /// The queue the engine of `surface` published on this thread.
    pub fn published(surface: SurfaceId) -> Option<Self> {
        PUBLISHED.with_borrow(|p| p.iter().find(|(s, _)| *s == surface).map(|(_, q)| q.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_poisoned_queue_keeps_working() {
        let q = GestureCommandQueue::default();
        let poisoner = q.clone();
        let _ = std::thread::spawn(move || {
            let _held = poisoner.0.lock();
            panic!("a callback panicked while holding the queue");
        })
        .join();
        assert!(q.0.is_poisoned());
        assert!(
            !q.is_pending(),
            "an empty queue demands no frame, poisoned or not"
        );
        let end = GestureCommand {
            node: NodeId::ROOT,
            slot: 0,
            action: CommandAction::End,
        };
        assert!(GestureStateManager::new(q.clone(), NodeId::ROOT, 0).end());
        assert!(q.is_pending());
        let mut out = [None; MAX_PENDING_COMMANDS];
        assert_eq!(q.drain(&mut out), 1);
        assert_eq!(out[0], Some(end));
        assert!(!q.is_pending());
    }
}
