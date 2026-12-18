#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "camera")]
pub mod ffi {
    include!("schema/enums.rs");
    include!("schema/records.rs");
    include!("schema/service.rs");
}
pub use ffi::*;
