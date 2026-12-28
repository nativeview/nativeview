//! OS-backed motion and orientation sensor streams with configurable sampling intervals,
//! pure-Rust quaternion & IMU filtering math, and RAII automatic unsubscribe on drop.

pub mod interval;
pub mod math;
pub mod memory;
pub mod spec;

pub use interval::{
    DEFAULT_INTERVAL_MS, MAX_INTERVAL_MS, MIN_INTERVAL_MS, clamp_interval_ms,
    effective_interval_ms, interval_ms_to_hz, normalize_interval_ms,
};
pub use math::{
    EulerAngles, LowPassFilter, STANDARD_GRAVITY_MPS2, attitude_from_euler, attitude_normalize,
    attitude_rotate_vec3, attitude_slerp, attitude_to_euler, vec3_magnitude,
};
pub use memory::{MemorySensors, SensorSubscriptionGuard};
pub use spec::*;
