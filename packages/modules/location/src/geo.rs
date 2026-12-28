//! Pure-Rust WGS84 validation, geodesic calculations, distance filtering, and geofence evaluation.

use crate::spec::{GeofenceRegion, GeofenceTransition, LocationFix, WatchConfig};
use nativeview_abi::NvModStatus;
use std::collections::HashMap;

/// Mean Earth radius in meters (WGS84 / IUGG).
pub const EARTH_RADIUS_M: f64 = 6_371_008.8;

/// Maximum identifier length for a circular geofence.
pub const MAX_GEOFENCE_ID_BYTES: usize = 128;

/// Minimum supported circular geofence radius in meters.
pub const MIN_GEOFENCE_RADIUS_M: f64 = 1.0;

/// Maximum supported circular geofence radius in meters (half Earth circumference).
pub const MAX_GEOFENCE_RADIUS_M: f64 = 20_000_000.0;

/// Validate a WGS84 `(latitude, longitude)` coordinate pair.
pub fn validate_lat_lon(latitude: f64, longitude: f64) -> Result<(), NvModStatus> {
    if !latitude.is_finite()
        || !longitude.is_finite()
        || !(-90.0..=90.0).contains(&latitude)
        || !(-180.0..=180.0).contains(&longitude)
    {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validate a [`WatchConfig`] before forwarding it to a host provider.
pub fn validate_watch_config(config: &WatchConfig) -> Result<(), NvModStatus> {
    if !config.distance_filter_m.is_finite() || config.distance_filter_m < 0.0 {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validate a circular [`GeofenceRegion`].
pub fn validate_geofence(region: &GeofenceRegion) -> Result<(), NvModStatus> {
    let trimmed = region.id.trim();
    if trimmed.is_empty() || region.id.len() > MAX_GEOFENCE_ID_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    validate_lat_lon(region.latitude, region.longitude)?;
    if !region.radius_m.is_finite()
        || region.radius_m < MIN_GEOFENCE_RADIUS_M
        || region.radius_m > MAX_GEOFENCE_RADIUS_M
    {
        return Err(NvModStatus::InvalidArg);
    }
    if !region.notify_on_entry && !region.notify_on_exit {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Great-circle Haversine distance between two WGS84 points, in meters.
#[must_use]
pub fn haversine_distance_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let d_lat = (lat2 - lat1).to_radians();
    let d_lon = (lon2 - lon1).to_radians();
    let r_lat1 = lat1.to_radians();
    let r_lat2 = lat2.to_radians();
    let sin_dlat = (d_lat * 0.5).sin();
    let sin_dlon = (d_lon * 0.5).sin();
    let a = sin_dlat * sin_dlat + r_lat1.cos() * r_lat2.cos() * sin_dlon * sin_dlon;
    let c = 2.0 * a.clamp(0.0, 1.0).sqrt().asin();
    EARTH_RADIUS_M * c
}

/// Initial forward azimuth bearing from `(lat1, lon1)` to `(lat2, lon2)` in `[0.0, 360.0)` degrees.
#[must_use]
pub fn bearing_deg(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let r_lat1 = lat1.to_radians();
    let r_lat2 = lat2.to_radians();
    let d_lon = (lon2 - lon1).to_radians();
    let y = d_lon.sin() * r_lat2.cos();
    let x = r_lat1.cos() * r_lat2.sin() - r_lat1.sin() * r_lat2.cos() * d_lon.cos();
    (y.atan2(x).to_degrees() + 360.0) % 360.0
}

/// Returns `true` when `next` satisfies `distance_filter_m` relative to `previous`.
#[must_use]
pub fn passes_distance_filter(
    previous: Option<&LocationFix>,
    next: &LocationFix,
    distance_filter_m: f64,
) -> bool {
    if distance_filter_m <= 0.0 {
        return true;
    }
    let Some(prev) = previous else {
        return true;
    };
    haversine_distance_m(prev.latitude, prev.longitude, next.latitude, next.longitude)
        >= distance_filter_m
}

/// Axis-aligned WGS84 geographic bounding box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeoBounds {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

impl GeoBounds {
    /// Construct validated geographic bounds (`south <= north`, finite coordinates).
    pub fn new(south: f64, west: f64, north: f64, east: f64) -> Result<Self, NvModStatus> {
        validate_lat_lon(south, west)?;
        validate_lat_lon(north, east)?;
        if south > north {
            return Err(NvModStatus::InvalidArg);
        }
        Ok(Self {
            south,
            west,
            north,
            east,
        })
    }

    /// Compute tight shortest-arc bounds enclosing all `(latitude, longitude)` pairs,
    /// wrapping cleanly across the antimeridian when that produces a smaller longitude span.
    pub fn from_points(points: &[(f64, f64)]) -> Result<Self, NvModStatus> {
        let Some(&(first_lat, first_lon)) = points.first() else {
            return Err(NvModStatus::InvalidArg);
        };
        validate_lat_lon(first_lat, first_lon)?;
        let (mut south, mut north) = (first_lat, first_lat);
        let mut lons = Vec::with_capacity(points.len());
        lons.push(first_lon);
        for &(lat, lon) in &points[1..] {
            validate_lat_lon(lat, lon)?;
            south = south.min(lat);
            north = north.max(lat);
            lons.push(lon);
        }
        lons.sort_by(f64::total_cmp);
        let n = lons.len();
        let (west, east) = if n == 1 {
            (lons[0], lons[0])
        } else {
            let mut max_gap = (lons[0] + 360.0) - lons[n - 1];
            let mut gap_idx = n - 1;
            for i in 0..(n - 1) {
                let gap = lons[i + 1] - lons[i];
                if gap > max_gap {
                    max_gap = gap;
                    gap_idx = i;
                }
            }
            (lons[(gap_idx + 1) % n], lons[gap_idx])
        };
        Ok(Self {
            south,
            west,
            north,
            east,
        })
    }

    /// Longitudinal span in degrees in `[0.0, 360.0]`, accounting for antimeridian crossings.
    #[must_use]
    pub fn lon_span_deg(&self) -> f64 {
        if self.west <= self.east {
            self.east - self.west
        } else {
            (self.east + 360.0) - self.west
        }
    }

    /// Center latitude and longitude of the bounds, accounting for antimeridian crossings.
    #[must_use]
    pub fn center(&self) -> (f64, f64) {
        let lat = (self.south + self.north) * 0.5;
        let lon = if self.west <= self.east {
            (self.west + self.east) * 0.5
        } else {
            let raw = self.west + self.lon_span_deg() * 0.5;
            if raw > 180.0 { raw - 360.0 } else { raw }
        };
        (lat, lon)
    }

    /// Check whether `(latitude, longitude)` falls inside this bounding box.
    #[must_use]
    pub fn contains(&self, latitude: f64, longitude: f64) -> bool {
        if !latitude.is_finite() || !longitude.is_finite() {
            return false;
        }
        let lat_ok = latitude >= self.south && latitude <= self.north;
        let lon_ok = if self.west <= self.east {
            longitude >= self.west && longitude <= self.east
        } else {
            // Antimeridian-crossing bounds
            longitude >= self.west || longitude <= self.east
        };
        lat_ok && lon_ok
    }
}

#[derive(Debug, Clone)]
struct TrackedFence {
    region: GeofenceRegion,
    inside: Option<bool>,
}

/// Pure-Rust stateful evaluator for circular geofence entry and exit transitions.
#[derive(Debug, Default)]
pub struct GeofenceEvaluator {
    fences: HashMap<String, TrackedFence>,
}

impl GeofenceEvaluator {
    /// Register or replace a circular geofence.
    pub fn add(&mut self, region: GeofenceRegion) -> Result<(), NvModStatus> {
        validate_geofence(&region)?;
        let id = region.id.clone();
        self.fences.insert(
            id,
            TrackedFence {
                region,
                inside: None,
            },
        );
        Ok(())
    }

    /// Remove a geofence by identifier. Returns `true` if it existed.
    pub fn remove(&mut self, id: &str) -> bool {
        self.fences.remove(id).is_some()
    }

    /// Number of currently tracked circular geofences.
    #[must_use]
    pub fn len(&self) -> usize {
        self.fences.len()
    }

    /// Returns `true` when no geofences are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fences.is_empty()
    }

    /// Evaluate a new fix against all registered geofences and return triggered transitions.
    pub fn evaluate(&mut self, fix: &LocationFix) -> Vec<(String, GeofenceTransition)> {
        if validate_lat_lon(fix.latitude, fix.longitude).is_err() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (id, tracked) in &mut self.fences {
            let dist = haversine_distance_m(
                fix.latitude,
                fix.longitude,
                tracked.region.latitude,
                tracked.region.longitude,
            );
            let now_inside = dist <= tracked.region.radius_m;
            let transition = match (tracked.inside, now_inside) {
                (None, true) | (Some(false), true) if tracked.region.notify_on_entry => {
                    Some(GeofenceTransition::Entered)
                }
                (Some(true), false) if tracked.region.notify_on_exit => {
                    Some(GeofenceTransition::Exited)
                }
                _ => None,
            };
            tracked.inside = Some(now_inside);
            if let Some(kind) = transition {
                out.push((id.clone(), kind));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }
}
