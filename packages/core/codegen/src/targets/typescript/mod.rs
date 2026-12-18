//! TypeScript / Web target emitters (Web Component export, React Native Fabric TS spec export,
//! and Hybrid FFI WASM client).

pub mod export_rn_ts;
pub mod hybrid;
/// Light-DOM Web Custom Element and React `.tsx` view export emitters.
pub mod web;

pub use hybrid::{generate_hybrid_ts, generate_hybrid_ts_with_api};
pub use web::component as web_component;
pub use web::component::generate_export_web_component;
