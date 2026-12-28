//! Rebaseable layered optimistic patches, [`ActionKey`] scoping, and declarative
//! [`OptimisticAction`] metadata for [`crate::QueryClient`].

pub mod action;
mod client;
mod committed;
mod layer;
mod tx;

pub use self::action::{ActionKey, OptimisticAction};
pub use self::tx::{OptimisticHandle, OptimisticTx};

pub(crate) use self::layer::{
    fold_recompute_job, prepare_recompute_job, prepare_recompute_job_collecting,
    settle_layers_up_to, OptimisticLayer, RecomputeJob,
};
