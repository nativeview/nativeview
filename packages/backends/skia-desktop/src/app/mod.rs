//! Desktop app adapters, frame/event dispatch, and staged hot-reload slots.

pub mod adapters;
pub(crate) mod dispatch;
pub mod headless;
pub mod hot_reload_client;
pub mod hot_slot;
