//! The source of the inspected app: where everything was written, and changes there.

pub(crate) mod component_page;
pub(crate) mod edit;
pub(crate) mod link;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod loader;
pub(crate) mod pane;
pub(crate) mod value;
