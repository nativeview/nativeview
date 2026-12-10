//! App-driven transitions: [`GestureStateManager`] (handed to manual recognizers' callbacks)
//! mints [`GestureCommand`]s, a [`GestureCommandQueue`] carries them to the engine, which applies
//! them at its next callback (a non-empty queue demands the next frame).

use std::sync::{Arc, Mutex};

use nativeview_abi::NodeId;

/// Commands buffered between two engine callbacks.
pub const MAX_PENDING_COMMANDS: usize = 16;

/// A transition the app requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandAction {
    /// `Undetermined → Began` (the recognizer must track a contact).
    Begin,
    /// `Began → Active` (subject to composition and arbitration).
    Activate,
    /// `Began → Failed` / `Active → Cancelled`.
    Fail,
    /// `Active → End` (from `Began`: activates and ends at once).
    End,
}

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

/// Drives one manual recognizer (or a pan with `manual_activation`) from app code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GestureStateManager {
    /// The gesture node.
    pub node: NodeId,
    /// The recognizer's slot.
    pub slot: u16,
}

impl GestureStateManager {
    fn command(self, action: CommandAction) -> GestureCommand {
        GestureCommand {
            node: self.node,
            slot: self.slot,
            action,
        }
    }

    /// Requests `Began`.
    pub fn begin(self) -> GestureCommand {
        self.command(CommandAction::Begin)
    }

    /// Requests `Active`.
    pub fn activate(self) -> GestureCommand {
        self.command(CommandAction::Activate)
    }

    /// Requests failure / cancellation.
    pub fn fail(self) -> GestureCommand {
        self.command(CommandAction::Fail)
    }

    /// Requests `End`.
    pub fn end(self) -> GestureCommand {
        self.command(CommandAction::End)
    }
}

#[derive(Debug, Default)]
struct Ring {
    items: [Option<GestureCommand>; MAX_PENDING_COMMANDS],
    len: usize,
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
        true
    }

    /// Commands are waiting.
    pub fn is_pending(&self) -> bool {
        self.0.lock().map_or(true, |r| r.len > 0)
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
