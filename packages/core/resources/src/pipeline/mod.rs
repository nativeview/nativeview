//! Generalized async resource pipeline primitives: deterministic [`ResourceClock`], the
//! `wasm32`-clean cache state machine [`AsyncResourceState`], the [`CoalescedWake`] sink, and the
//! native bounded [`ResourceWorkerPool`].

pub mod clock;
pub mod state;
pub mod wake;
#[cfg(not(target_arch = "wasm32"))]
pub mod worker;

pub use clock::ResourceClock;
pub use state::{AsyncResourceState, ResourceGeneration};
pub use wake::CoalescedWake;
#[cfg(not(target_arch = "wasm32"))]
pub use wake::TimedNodeStates;
#[cfg(not(target_arch = "wasm32"))]
pub use worker::{
    EnqueueOutcome, ResourceWorkerConfig, ResourceWorkerJob, ResourceWorkerPool,
    DEFAULT_MAX_WORKER_QUEUE_CAP,
};
