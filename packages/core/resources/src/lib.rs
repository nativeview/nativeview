//! Zero-copy external-frame lease/hub primitives ([`external_frame`]), unified OS memory-pressure
//! hub ([`memory_pressure`]), and [`next_nonzero_u64`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod external_frame;
pub mod memory_pressure;

pub use memory_pressure::{
    MemoryPressureHub, MemoryTrimOutcome, MemoryTrimParticipant, MemoryTrimRegistration,
    MemoryTrimReport, ParticipantId,
};
pub use nativeview_abi::{MemoryPressureLevel, NvMemoryTrimReport};
pub use nativeview_store::next_nonzero_u64;
