//! Linux clipboard protocol helpers and native Wayland/X11 backends.

pub mod proto;
pub mod uri_list;
#[cfg(all(feature = "native", target_os = "linux"))]
mod backend;
#[cfg(all(feature = "native", target_os = "linux"))]
mod pipe;
#[cfg(all(feature = "native", target_os = "linux"))]
pub(crate) mod wayland;
#[cfg(all(feature = "native", target_os = "linux"))]
mod wayland_state;
#[cfg(all(feature = "native", target_os = "linux"))]
pub(crate) mod x11;
#[cfg(all(feature = "native", target_os = "linux"))]
mod x11_io;

#[cfg(all(feature = "native", target_os = "linux"))]
pub(crate) use backend::*;
