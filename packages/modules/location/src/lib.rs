//! OS-backed geolocation, continuous watches, circular geofencing, reverse geocoding,
//! and permission mapping.

pub mod geo;
pub mod memory;
pub mod permissions;
pub mod spec;

pub use geo::{
    GeoBounds, GeofenceEvaluator, EARTH_RADIUS_M, bearing_deg, haversine_distance_m,
    passes_distance_filter, validate_geofence, validate_lat_lon, validate_watch_config,
};
pub use memory::{LocationWatchGuard, MemoryLocation};
pub use permissions::{from_permission_state, required_permission, to_permission_state};
pub use spec::*;
