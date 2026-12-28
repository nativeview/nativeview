#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "sensors")]
pub mod ffi {
    /// Motion or environment sensor stream kind.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum SensorKind {
        /// 3-axis acceleration in m/s² (including gravity).
        Accelerometer = 0,
        /// 3-axis angular rotation rate in rad/s.
        Gyroscope = 1,
        /// 3-axis magnetic field in microtesla (µT).
        Magnetometer = 2,
        /// Device orientation represented as a unit quaternion `(qx, qy, qz, qw)`.
        Attitude = 3,
        /// Step counter and walking cadence stream.
        Pedometer = 4,
    }

    /// Availability and permission status of a specific sensor kind.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum SensorAvailability {
        Unsupported = 0,
        Available = 1,
        PermissionRequired = 2,
        Denied = 3,
    }

    /// Hardware presence flags for all supported sensor streams.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct SensorCapabilities {
        #[offset(0)]
        pub accelerometer: bool,
        #[offset(1)]
        pub gyroscope: bool,
        #[offset(2)]
        pub magnetometer: bool,
        #[offset(3)]
        pub attitude: bool,
        #[offset(4)]
        pub pedometer: bool,
        #[offset(5)]
        pub reserved0: u8,
        #[offset(6)]
        pub reserved1: u8,
        #[offset(7)]
        pub reserved2: u8,
    }

    /// 3-axis sample for accelerometer (m/s²), gyroscope (rad/s), or magnetometer (µT).
    #[repr(C)]
    #[nv_hybrid_struct(size = 32)]
    pub struct Vec3Sample {
        #[offset(0)]
        pub x: f64,
        #[offset(8)]
        pub y: f64,
        #[offset(16)]
        pub z: f64,
        #[offset(24)]
        pub timestamp_ns: i64,
    }

    /// Device attitude expressed as a unit quaternion `(qx, qy, qz, qw)`.
    #[repr(C)]
    #[nv_hybrid_struct(size = 40)]
    pub struct AttitudeSample {
        #[offset(0)]
        pub qx: f64,
        #[offset(8)]
        pub qy: f64,
        #[offset(16)]
        pub qz: f64,
        #[offset(24)]
        pub qw: f64,
        #[offset(32)]
        pub timestamp_ns: i64,
    }

    /// Cumulative step-count and cadence sample from the OS pedometer.
    /// Unavailable `distance_m` or `cadence_spm` fields are reported as `f64::NAN`.
    #[repr(C)]
    #[nv_hybrid_struct(size = 32)]
    pub struct PedometerSample {
        #[offset(0)]
        pub steps: u64,
        #[offset(8)]
        pub distance_m: f64,
        #[offset(16)]
        pub cadence_spm: f64,
        #[offset(24)]
        pub timestamp_ns: i64,
    }

    #[nv_hybrid_module(name = "Sensors", binding = "direct", impl = "host")]
    pub trait SensorsSpec {
        /// Probe hardware capability flags for every sensor kind without prompting.
        fn capabilities(&self) -> Result<SensorCapabilities, NvModStatus>;
        /// Check hardware presence and permission status for one sensor kind.
        fn availability(&self, kind: SensorKind) -> Result<SensorAvailability, NvModStatus>;
        /// Request OS/browser motion permission when required (e.g. iOS Safari or Android pedometer).
        async fn request_permission(&self, kind: SensorKind)
            -> Result<SensorAvailability, NvModStatus>;
        /// Subscribe to `kind` at `interval_ms` (`0` = platform default) and return a non-zero handle.
        fn subscribe(&self, kind: SensorKind, interval_ms: u32) -> Result<u32, NvModStatus>;
        /// Update the requested sampling interval of an active subscription.
        fn set_interval(&self, subscription_id: u32, interval_ms: u32) -> Result<(), NvModStatus>;
        /// Unsubscribe and power down underlying OS sensor hardware when no subscribers remain.
        fn unsubscribe(&self, subscription_id: u32) -> Result<(), NvModStatus>;
        /// Emitted for accelerometer, gyroscope, and magnetometer updates.
        #[event]
        fn vec3(&self, subscription_id: u32, kind: SensorKind, sample: Vec3Sample);
        /// Emitted for fused device attitude quaternion updates.
        #[event]
        fn attitude(&self, subscription_id: u32, sample: AttitudeSample);
        /// Emitted for pedometer step-count and cadence updates.
        #[event]
        fn pedometer(&self, subscription_id: u32, sample: PedometerSample);
    }
}
pub use ffi::*;
