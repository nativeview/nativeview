//! Reusable terminal I/O and protocol plumbing: sans-I/O VT input decoder (`vtparse`),
//! cross-platform TTY raw-mode driver (`rustix`/`windows-sys`), and one-RTT DA1 capability probe.

pub mod input;
#[cfg(any(unix, windows))]
pub(crate) mod metrics;
#[cfg(any(unix, windows))]
pub mod probe;
#[cfg(any(unix, windows))]
pub mod tty;
