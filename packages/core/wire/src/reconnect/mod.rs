//! Auto-reconnecting single-thread Tokio wire client ([`ReconnectingWireClient`]) with bounded
//! queues, exponential backoff, and coalesced frame acknowledgements.

mod driver;
mod loop_task;
mod state;
mod types;

pub use driver::*;
pub use types::{ReconnectConfig, WireInboundItem, WireWakeCallback};
