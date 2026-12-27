//! Zero-dependency Linux/Android `perf_event_open` hardware counter collector with graceful
//! fallback on restricted environments (`EACCES`/`EPERM`/`ENOSYS`) and non-Linux hosts.

use serde::{Deserialize, Serialize};

/// Linux `PERF_TYPE_HARDWARE` constant.
pub const PERF_TYPE_HARDWARE: u32 = 0;
/// Linux `PERF_COUNT_HW_CPU_CYCLES` constant.
pub const PERF_COUNT_HW_CPU_CYCLES: u64 = 0;
/// Linux `PERF_COUNT_HW_INSTRUCTIONS` constant.
pub const PERF_COUNT_HW_INSTRUCTIONS: u64 = 1;

/// Include total time enabled in `read(2)` payload.
pub const PERF_FORMAT_TOTAL_TIME_ENABLED: u64 = 1 << 0;
/// Include total time running in `read(2)` payload (for accurate PMU multiplexing scaling).
pub const PERF_FORMAT_TOTAL_TIME_RUNNING: u64 = 1 << 1;

/// `perf_event_attr` bitfield flags (little-endian kernel ABI).
pub const PERF_ATTR_FLAG_DISABLED: u64 = 1 << 0;
pub const PERF_ATTR_FLAG_INHERIT: u64 = 1 << 1;
pub const PERF_ATTR_FLAG_EXCLUDE_KERNEL: u64 = 1 << 5;
pub const PERF_ATTR_FLAG_EXCLUDE_HV: u64 = 1 << 6;
pub const PERF_ATTR_FLAG_ENABLE_ON_EXEC: u64 = 1 << 12;

/// `PERF_FLAG_FD_CLOEXEC` passed to `perf_event_open(2)`.
#[cfg(any(target_os = "linux", target_os = "android"))]
const PERF_FLAG_FD_CLOEXEC: std::ffi::c_ulong = 1 << 3;

/// Exact 112-byte `PERF_ATTR_SIZE_VER5` ABI layout of Linux `<linux/perf_event.h>` `perf_event_attr`.
///
/// Defined unconditionally so unit tests on all platforms verify struct size, field alignment,
/// and flag bit positions.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerfEventAttr {
    pub type_: u32,
    pub size: u32,
    pub config: u64,
    pub sample_period_or_freq: u64,
    pub sample_type: u64,
    pub read_format: u64,
    pub flags: u64,
    pub wakeup_events_or_watermark: u32,
    pub bp_type: u32,
    pub bp_addr_or_config1: u64,
    pub bp_len_or_config2: u64,
    pub branch_sample_type: u64,
    pub sample_regs_user: u64,
    pub sample_stack_user: u32,
    pub clockid: i32,
    pub sample_regs_intr: u64,
    pub aux_watermark: u32,
    pub sample_max_stack: u16,
    pub reserved_2: u16,
}

const _: () = assert!(std::mem::size_of::<PerfEventAttr>() == 112);

impl PerfEventAttr {
    /// Builds a userspace hardware counter attribute (`exclude_kernel = 1`, `exclude_hv = 1`,
    /// `inherit = 1`, `disabled = 1`) with multiplexing timestamps enabled.
    ///
    /// Setting `exclude_kernel = 1` allows unprivileged counting on Linux/Android hosts with
    /// `kernel.perf_event_paranoid <= 2`.
    pub const fn hardware_counter(config: u64, enable_on_exec: bool) -> Self {
        let mut flags = PERF_ATTR_FLAG_DISABLED
            | PERF_ATTR_FLAG_INHERIT
            | PERF_ATTR_FLAG_EXCLUDE_KERNEL
            | PERF_ATTR_FLAG_EXCLUDE_HV;
        if enable_on_exec {
            flags |= PERF_ATTR_FLAG_ENABLE_ON_EXEC;
        }
        Self {
            type_: PERF_TYPE_HARDWARE,
            size: std::mem::size_of::<Self>() as u32,
            config,
            sample_period_or_freq: 0,
            sample_type: 0,
            read_format: PERF_FORMAT_TOTAL_TIME_ENABLED | PERF_FORMAT_TOTAL_TIME_RUNNING,
            flags,
            wakeup_events_or_watermark: 0,
            bp_type: 0,
            bp_addr_or_config1: 0,
            bp_len_or_config2: 0,
            branch_sample_type: 0,
            sample_regs_user: 0,
            sample_stack_user: 0,
            clockid: 0,
            sample_regs_intr: 0,
            aux_watermark: 0,
            sample_max_stack: 0,
            reserved_2: 0,
        }
    }
}

/// Availability status of Linux/Android hardware performance counters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PerfCounterStatus {
    /// Hardware counters are active (`multiplexed` indicates PMU sharing occurred).
    Enabled { multiplexed: bool },
    /// Explicitly disabled by CLI flag (`--no-perf`).
    DisabledByUser,
    /// `perf_event_open` denied by kernel policy (`EACCES` / `EPERM`).
    PermissionDenied { errno: i32, hint: String },
    /// `perf_event_open` unsupported or hardware PMU missing (`ENOSYS` / `ENOENT` / `EOPNOTSUPP`).
    Unavailable { errno: i32, reason: String },
    /// Non-Linux/Android platform (e.g. macOS, Windows); portable collectors remain active.
    UnsupportedPlatform { os: String },
}

impl PerfCounterStatus {
    /// Short human-readable summary for console and Markdown reports.
    pub fn summary(&self) -> String {
        match self {
            Self::Enabled { multiplexed: false } => {
                "enabled (Linux perf_event_open: HW instructions + CPU cycles)".to_owned()
            }
            Self::Enabled { multiplexed: true } => {
                "enabled (Linux perf_event_open: HW instructions + CPU cycles, PMU multiplexed)"
                    .to_owned()
            }
            Self::DisabledByUser => "disabled (--no-perf)".to_owned(),
            Self::PermissionDenied { errno, hint } => {
                format!("unavailable (permission denied, errno={errno}: {hint})")
            }
            Self::Unavailable { errno, reason } => {
                format!("unavailable (errno={errno}: {reason})")
            }
            Self::UnsupportedPlatform { os } => {
                format!("unsupported on {os} (using portable wall-clock, RSS, CPU time, and frame jank)")
            }
        }
    }
}

/// Hardware counter readings captured for a single child execution.
#[derive(Debug, Clone, PartialEq)]
pub struct PerfReading {
    pub instructions: Option<u64>,
    pub cycles: Option<u64>,
    pub ipc: Option<f64>,
    pub status: PerfCounterStatus,
}

impl PerfReading {
    /// Constructs an empty reading (no fabricated values) with the given status.
    pub fn none(status: PerfCounterStatus) -> Self {
        Self {
            instructions: None,
            cycles: None,
            ipc: None,
            status,
        }
    }
}

/// Scales a `perf_event_open` counter reading when PMU multiplexing occurred.
///
/// Returns `None` if `time_running == 0` so starved counters are never mistaken for zero work.
/// Returns `Some((scaled_value, was_multiplexed))` otherwise.
pub fn scale_multiplexed_counter(
    raw_value: u64,
    time_enabled: u64,
    time_running: u64,
) -> Option<(u64, bool)> {
    if time_running == 0 {
        return None;
    }
    if time_enabled <= time_running {
        return Some((raw_value, false));
    }
    let numerator = u128::from(raw_value)
        .saturating_mul(u128::from(time_enabled))
        .saturating_add(u128::from(time_running) / 2);
    let scaled = numerator / u128::from(time_running);
    let clamped = u64::try_from(scaled).unwrap_or(u64::MAX);
    Some((clamped, true))
}

/// Classifies a Linux `perf_event_open` errno into an explicit, non-panicking status.
pub fn classify_perf_errno(errno: i32) -> PerfCounterStatus {
    const EPERM: i32 = 1;
    const ENOENT: i32 = 2;
    const EACCES: i32 = 13;
    const ENODEV: i32 = 19;
    const ENOSYS: i32 = 38;
    const EOPNOTSUPP: i32 = 95;

    match errno {
        EACCES | EPERM => PerfCounterStatus::PermissionDenied {
            errno,
            hint: "set kernel.perf_event_paranoid <= 2 or grant CAP_PERFMON".to_owned(),
        },
        ENOSYS => PerfCounterStatus::Unavailable {
            errno,
            reason: "perf_event_open syscall not implemented (ENOSYS)".to_owned(),
        },
        ENOENT | ENODEV | EOPNOTSUPP => PerfCounterStatus::Unavailable {
            errno,
            reason: "hardware PMU counter unsupported in this environment (VM/container)".to_owned(),
        },
        other => PerfCounterStatus::Unavailable {
            errno: other,
            reason: std::io::Error::from_raw_os_error(other).to_string(),
        },
    }
}

/// Probes whether hardware retired-instruction counters can be opened on the current host.
pub fn probe_perf_availability() -> PerfCounterStatus {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let attr = PerfEventAttr::hardware_counter(PERF_COUNT_HW_INSTRUCTIONS, false);
        match linux::open_counter(&attr, 0) {
            Ok(_fd) => PerfCounterStatus::Enabled { multiplexed: false },
            Err(errno) => classify_perf_errno(errno),
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        PerfCounterStatus::UnsupportedPlatform {
            os: std::env::consts::OS.to_owned(),
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) mod linux {
    use std::ffi::{c_int, c_long, c_void};

    use super::{
        PERF_COUNT_HW_CPU_CYCLES, PERF_COUNT_HW_INSTRUCTIONS, PERF_FLAG_FD_CLOEXEC,
        PerfCounterStatus, PerfEventAttr, PerfReading, classify_perf_errno,
        scale_multiplexed_counter,
    };

    #[cfg(target_arch = "x86_64")]
    const SYS_PERF_EVENT_OPEN: c_long = 298;
    #[cfg(any(target_arch = "aarch64", target_arch = "riscv64"))]
    const SYS_PERF_EVENT_OPEN: c_long = 241;
    #[cfg(target_arch = "arm")]
    const SYS_PERF_EVENT_OPEN: c_long = 364;
    #[cfg(target_arch = "x86")]
    const SYS_PERF_EVENT_OPEN: c_long = 336;

    // SAFETY: Standard Linux/Android libc syscall and POSIX fd primitives with ABI-verified signatures.
    unsafe extern "C" {
        fn syscall(num: c_long, ...) -> c_long;
        fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
        fn close(fd: c_int) -> c_int;
    }

    /// RAII wrapper around a Linux `perf_event_open` file descriptor.
    pub(crate) struct OwnedPerfFd(c_int);

    impl Drop for OwnedPerfFd {
        fn drop(&mut self) {
            if self.0 >= 0 {
                // SAFETY: `self.0` is an owned file descriptor returned by `perf_event_open`.
                let _ = unsafe { close(self.0) };
            }
        }
    }

    /// Opens a single hardware counter fd attached to `pid` (`0` = self, `> 0` = target process).
    pub(crate) fn open_counter(attr: &PerfEventAttr, pid: i32) -> Result<OwnedPerfFd, i32> {
        #[cfg(not(any(
            target_arch = "x86_64",
            target_arch = "aarch64",
            target_arch = "riscv64",
            target_arch = "arm",
            target_arch = "x86"
        )))]
        {
            let _ = (attr, pid);
            return Err(38); // ENOSYS
        }

        #[cfg(any(
            target_arch = "x86_64",
            target_arch = "aarch64",
            target_arch = "riscv64",
            target_arch = "arm",
            target_arch = "x86"
        ))]
        {
            // SAFETY: `attr` points to a valid 112-byte `PerfEventAttr` matching Linux ABI;
            // `cpu = -1` tracks `pid` across all CPUs, `group_fd = -1` opens an independent counter,
            // and `PERF_FLAG_FD_CLOEXEC` prevents leaking the fd across future `execve` calls.
            let fd = unsafe {
                syscall(
                    SYS_PERF_EVENT_OPEN,
                    attr as *const PerfEventAttr,
                    pid as c_int,
                    -1 as c_int,
                    -1 as c_int,
                    PERF_FLAG_FD_CLOEXEC,
                )
            };
            if fd < 0 {
                let errno = std::io::Error::last_os_error()
                    .raw_os_error()
                    .unwrap_or(38);
                Err(errno)
            } else {
                Ok(OwnedPerfFd(fd as c_int))
            }
        }
    }

    /// Active hardware counter file descriptors attached to a spawned child process.
    pub(crate) struct ChildPerfCounters {
        instructions_fd: Option<OwnedPerfFd>,
        cycles_fd: Option<OwnedPerfFd>,
        status: PerfCounterStatus,
    }

    impl ChildPerfCounters {
        /// Attaches `PERF_COUNT_HW_INSTRUCTIONS` and `PERF_COUNT_HW_CPU_CYCLES` to `child_pid`
        /// with `enable_on_exec = 1` before the child executes `execve`.
        pub(crate) fn attach_to_child(child_pid: i32) -> Self {
            let instr_attr = PerfEventAttr::hardware_counter(PERF_COUNT_HW_INSTRUCTIONS, true);
            let cycles_attr = PerfEventAttr::hardware_counter(PERF_COUNT_HW_CPU_CYCLES, true);

            let instructions_res = open_counter(&instr_attr, child_pid);
            let cycles_res = open_counter(&cycles_attr, child_pid);

            match (instructions_res, cycles_res) {
                (Ok(instr_fd), Ok(cycles_fd)) => Self {
                    instructions_fd: Some(instr_fd),
                    cycles_fd: Some(cycles_fd),
                    status: PerfCounterStatus::Enabled { multiplexed: false },
                },
                (Err(errno), _) | (_, Err(errno)) => Self {
                    instructions_fd: None,
                    cycles_fd: None,
                    status: classify_perf_errno(errno),
                },
            }
        }

        /// Reads both counters after child exit and closes the file descriptors.
        pub(crate) fn read_and_close(self) -> PerfReading {
            let mut multiplexed = false;
            let instructions = self
                .instructions_fd
                .as_ref()
                .and_then(|fd| read_scaled_counter(fd.0))
                .map(|(val, mux)| {
                    multiplexed |= mux;
                    val
                });
            let cycles = self
                .cycles_fd
                .as_ref()
                .and_then(|fd| read_scaled_counter(fd.0))
                .map(|(val, mux)| {
                    multiplexed |= mux;
                    val
                });

            let ipc = match (instructions, cycles) {
                (Some(ins), Some(cyc)) if cyc > 0 => Some(ins as f64 / cyc as f64),
                _ => None,
            };

            let status = match self.status {
                PerfCounterStatus::Enabled { .. } => PerfCounterStatus::Enabled { multiplexed },
                other => other,
            };

            PerfReading {
                instructions,
                cycles,
                ipc,
                status,
            }
        }
    }

    fn read_scaled_counter(fd: c_int) -> Option<(u64, bool)> {
        let mut raw = [0u8; 24];
        let mut offset = 0usize;
        while offset < raw.len() {
            // SAFETY: `raw[offset..]` is a valid writable slice of length `raw.len() - offset`
            // and `fd` is an open `perf_event_open` descriptor configured for 3 x u64 reads.
            let n = unsafe {
                read(
                    fd,
                    raw.as_mut_ptr().add(offset).cast::<c_void>(),
                    raw.len() - offset,
                )
            };
            if n < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return None;
            }
            if n == 0 {
                return None;
            }
            offset += n as usize;
        }
        let value = u64::from_ne_bytes([
            raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
        ]);
        let enabled = u64::from_ne_bytes([
            raw[8], raw[9], raw[10], raw[11], raw[12], raw[13], raw[14], raw[15],
        ]);
        let running = u64::from_ne_bytes([
            raw[16], raw[17], raw[18], raw[19], raw[20], raw[21], raw[22], raw[23],
        ]);
        scale_multiplexed_counter(value, enabled, running)
    }
}
