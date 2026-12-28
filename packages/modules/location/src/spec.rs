#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "location")]
pub mod ffi {
    /// Requested location accuracy tier. Higher tiers consume more battery and may take longer.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum Accuracy {
        /// City or cell-tower granularity (~1–3 km).
        Coarse = 0,
        /// Balanced Wi-Fi and GNSS (~100 m).
        Balanced = 1,
        /// High-accuracy GNSS fix (~10 m).
        High = 2,
        /// Continuous best-available navigation fix.
        Navigation = 3,
    }

    /// Location permission state reported by the host OS.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum AuthorizationStatus {
        NotDetermined = 0,
        Granted = 1,
        Denied = 2,
        PermanentlyDenied = 3,
        Restricted = 4,
        /// Granted with reduced precision or foreground-only when background was requested.
        Limited = 5,
        Unsupported = 6,
    }

    /// Transition reported when a monitored circular geofence boundary is crossed.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum GeofenceTransition {
        Entered = 0,
        Exited = 1,
        Dwell = 2,
    }

    /// Visual base style for an embedded native map view.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum MapStyle {
        Standard = 0,
        Satellite = 1,
        Hybrid = 2,
        Muted = 3,
    }

    /// One WGS84 position fix reported by the OS.
    ///
    /// Unavailable optional scalar fields use `f64::NAN` for `altitude_m` and negative values
    /// (`-1.0`) for `horizontal_accuracy_m`, `vertical_accuracy_m`, `speed_mps`, and `heading_deg`.
    #[repr(C)]
    #[nv_hybrid_struct(size = 64)]
    pub struct LocationFix {
        #[offset(0)]
        pub latitude: f64,
        #[offset(8)]
        pub longitude: f64,
        #[offset(16)]
        pub altitude_m: f64,
        #[offset(24)]
        pub horizontal_accuracy_m: f64,
        #[offset(32)]
        pub vertical_accuracy_m: f64,
        #[offset(40)]
        pub speed_mps: f64,
        #[offset(48)]
        pub heading_deg: f64,
        #[offset(56)]
        pub timestamp_ms: i64,
    }

    /// Configuration for a continuous location watch stream.
    #[repr(C)]
    #[nv_hybrid_struct(size = 24)]
    pub struct WatchConfig {
        /// Minimum horizontal movement in meters before emitting the next fix (`0.0` = unfiltered).
        #[offset(0)]
        pub distance_filter_m: f64,
        /// Minimum delivery interval hint in milliseconds (`0` = platform default).
        #[offset(8)]
        pub min_interval_ms: u32,
        /// Maximum time in milliseconds before a fix attempt times out (`0` = no timeout).
        #[offset(12)]
        pub timeout_ms: u32,
        #[offset(16)]
        pub accuracy: Accuracy,
        #[offset(17)]
        pub reserved0: u8,
        #[offset(18)]
        pub reserved1: u8,
        #[offset(19)]
        pub reserved2: u8,
        #[offset(20)]
        pub reserved3: u32,
    }

    /// Circular WGS84 geofence region.
    #[nv_hybrid_struct]
    pub struct GeofenceRegion {
        pub id: String,
        pub latitude: f64,
        pub longitude: f64,
        pub radius_m: f64,
        pub notify_on_entry: bool,
        pub notify_on_exit: bool,
    }

    /// Structured address returned by reverse geocoding.
    #[nv_hybrid_struct]
    pub struct Placemark {
        pub name: String,
        pub street: String,
        pub locality: String,
        pub region: String,
        pub postal_code: String,
        pub country: String,
        pub iso_country_code: String,
    }

    #[nv_hybrid_module(name = "Location", binding = "direct", impl = "host")]
    pub trait LocationSpec {
        /// Read the current OS location authorization status without prompting.
        fn authorization_status(&self) -> Result<AuthorizationStatus, NvModStatus>;
        /// Request foreground (`always = false`) or background (`always = true`) location access.
        async fn request_authorization(
            &self,
            always: bool,
        ) -> Result<AuthorizationStatus, NvModStatus>;
        /// Request a single position fix with the requested accuracy tier and timeout.
        async fn current_position(
            &self,
            accuracy: Accuracy,
            timeout_ms: u32,
        ) -> Result<LocationFix, NvModStatus>;
        /// Start a continuous location watch and return its non-zero watch handle.
        fn start_watch(&self, config: WatchConfig) -> Result<u32, NvModStatus>;
        /// Stop a previously started location watch and release OS hardware when none remain.
        fn stop_watch(&self, watch_id: u32) -> Result<(), NvModStatus>;
        /// Register or replace a circular geofence region by `region.id`.
        fn add_geofence(&self, region: GeofenceRegion) -> Result<(), NvModStatus>;
        /// Remove a registered circular geofence region by identifier.
        fn remove_geofence(&self, id: String) -> Result<(), NvModStatus>;
        /// Resolve a WGS84 coordinate pair into a human-readable placemark.
        async fn reverse_geocode(&self, latitude: f64, longitude: f64)
            -> Result<Placemark, NvModStatus>;
        /// Emitted when an active watch delivers a new position fix.
        #[event]
        fn position(&self, watch_id: u32, fix: LocationFix);
        /// Emitted when location authorization changes while the app is running.
        #[event]
        fn authorization_changed(&self, status: AuthorizationStatus);
        /// Emitted when the device crosses a registered circular geofence boundary.
        #[event]
        fn geofence_event(
            &self,
            id: String,
            transition: GeofenceTransition,
            fix: LocationFix,
        );
    }
}
pub use ffi::*;
