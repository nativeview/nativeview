//! Size probe: `probe_app` comes from the generated `probe.rs` (see build.rs).
#![allow(unused_mut, clippy::all)]

use nve_reactive::{signal, view, Part, Signal, View};

include!(concat!(env!("OUT_DIR"), "/probe.rs"));

nve_reactive::export_web!(probe_app);
