//! OS-backed geolocation, continuous watches, circular geofencing, reverse geocoding,
//! permission mapping, and pure-Rust map projection & native map view contracts.

pub mod geo;
pub mod map;
pub mod memory;
pub mod permissions;
pub mod spec;

pub use geo::{
    GeoBounds, GeofenceEvaluator, EARTH_RADIUS_M, bearing_deg, haversine_distance_m,
    passes_distance_filter, validate_geofence, validate_lat_lon, validate_watch_config,
};
pub use map::{
    MAP_VIEW_COMPONENT, MAX_MERCATOR_LAT, MAX_ZOOM, MIN_ZOOM, MapAdapter, MapAdapterRegistry,
    MapCamera, MapMarker, MapProviderHint, MapViewport, MapViewSpec, ScreenPoint, WorldPoint,
    fit_bounds_camera, lat_lon_to_screen, project_lat_lon, screen_to_lat_lon, unproject_world,
};
pub use memory::{LocationWatchGuard, MemoryLocation};
pub use permissions::{from_permission_state, required_permission, to_permission_state};
pub use spec::*;
