#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Windows UI Automation (`accesskit_windows`) C-ABI bridge and `NvSceneView` mirror for
//! `hosts/windows-shell`.

pub mod action;
pub mod bridge;
pub mod ffi;
mod geo;
mod table_sync;

pub use action::{is_action_epoch_live, with_ffi_action, NvA11yWinAction, NvA11yWinActionKind};
pub use bridge::{
    NativeNodeSemantics, NativeSemanticsReader, NoopNativeSemantics, NoopResources, ResourceReader,
    WinA11yBridge,
};
