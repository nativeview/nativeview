//! Pure-Rust Web Mercator (EPSG:3857) projection, camera/marker specification, and native
//! map view component seam (`NvMapView`).

use crate::geo::{GeoBounds, validate_lat_lon};
use crate::spec::MapStyle;
use nativeview_abi::{BinWriter, DecodeError, NvModStatus};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::{Arc, Mutex};

/// Canonical `nv.native_component` registration name for native map view adapters
/// (`MKMapView` on Apple, MapLibre/Google Maps on Android and Web, or pure-Rust fallback).
pub const MAP_VIEW_COMPONENT: &str = "NvMapView";

/// Maximum latitude representable by standard square Web Mercator tiles (`atan(sinh(pi))`).
pub const MAX_MERCATOR_LAT: f64 = 85.051_128_779_806_6;

/// Minimum zoom level (world fits in one 256 px tile).
pub const MIN_ZOOM: f64 = 0.0;

/// Maximum zoom level.
pub const MAX_ZOOM: f64 = 22.0;

/// Standard Web Mercator base tile edge length in logical pixels.
const TILE_SIZE_PX: f64 = 256.0;

/// Preferred native map renderer adapter when multiple SDKs are available on the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MapProviderHint {
    #[default]
    Auto,
    AppleMapKit,
    MapLibre,
    GoogleMaps,
    Fallback,
}

impl MapProviderHint {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::AppleMapKit => "apple_mapkit",
            Self::MapLibre => "maplibre",
            Self::GoogleMaps => "google_maps",
            Self::Fallback => "fallback",
        }
    }
}

/// Logical pixel viewport dimensions of a map surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapViewport {
    pub width_px: f64,
    pub height_px: f64,
}

impl MapViewport {
    pub fn new(width_px: f64, height_px: f64) -> Result<Self, NvModStatus> {
        if !width_px.is_finite() || !height_px.is_finite() || width_px <= 0.0 || height_px <= 0.0 {
            return Err(NvModStatus::InvalidArg);
        }
        Ok(Self {
            width_px,
            height_px,
        })
    }
}

/// Camera pose for a map view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapCamera {
    pub center_lat: f64,
    pub center_lon: f64,
    pub zoom: f64,
    pub bearing_deg: f64,
    pub pitch_deg: f64,
}

impl Default for MapCamera {
    fn default() -> Self {
        Self {
            center_lat: 0.0,
            center_lon: 0.0,
            zoom: 2.0,
            bearing_deg: 0.0,
            pitch_deg: 0.0,
        }
    }
}

impl MapCamera {
    pub fn validate(&self) -> Result<(), NvModStatus> {
        validate_lat_lon(self.center_lat, self.center_lon)?;
        if !self.zoom.is_finite()
            || !self.bearing_deg.is_finite()
            || !self.pitch_deg.is_finite()
            || !(MIN_ZOOM..=MAX_ZOOM).contains(&self.zoom)
            || !(0.0..=85.0).contains(&self.pitch_deg)
        {
            return Err(NvModStatus::InvalidArg);
        }
        Ok(())
    }

    /// Normalize bearing into `[0.0, 360.0)` and clamp zoom & pitch.
    #[must_use]
    pub fn normalized(self) -> Self {
        Self {
            center_lat: self.center_lat.clamp(-MAX_MERCATOR_LAT, MAX_MERCATOR_LAT),
            center_lon: wrap_longitude(self.center_lon),
            zoom: self.zoom.clamp(MIN_ZOOM, MAX_ZOOM),
            bearing_deg: self.bearing_deg.rem_euclid(360.0),
            pitch_deg: self.pitch_deg.clamp(0.0, 85.0),
        }
    }
}

/// Point annotation / marker displayed on a map view.
#[derive(Debug, Clone, PartialEq)]
pub struct MapMarker {
    pub id: String,
    pub latitude: f64,
    pub longitude: f64,
    pub title: String,
    pub subtitle: String,
    pub draggable: bool,
    pub tint_rgba: u32,
}

impl MapMarker {
    pub fn new(id: impl Into<String>, latitude: f64, longitude: f64) -> Result<Self, NvModStatus> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        validate_lat_lon(latitude, longitude)?;
        Ok(Self {
            id,
            latitude,
            longitude,
            title: String::new(),
            subtitle: String::new(),
            draggable: false,
            tint_rgba: 0x007A_FFFF,
        })
    }
}

/// Declarative specification for an embedded native map view (`MAP_VIEW_COMPONENT`).
#[derive(Debug, Clone, PartialEq)]
pub struct MapViewSpec {
    pub camera: MapCamera,
    pub style: MapStyle,
    pub shows_user_location: bool,
    pub shows_compass: bool,
    pub interactive: bool,
    pub provider_hint: MapProviderHint,
    pub markers: Vec<MapMarker>,
}

impl Default for MapViewSpec {
    fn default() -> Self {
        Self {
            camera: MapCamera::default(),
            style: MapStyle::Standard,
            shows_user_location: false,
            shows_compass: true,
            interactive: true,
            provider_hint: MapProviderHint::Auto,
            markers: Vec::new(),
        }
    }
}

impl MapViewSpec {
    /// Validate camera and every marker coordinate.
    pub fn validate(&self) -> Result<(), NvModStatus> {
        self.camera.validate()?;
        for marker in &self.markers {
            if marker.id.trim().is_empty() {
                return Err(NvModStatus::InvalidArg);
            }
            validate_lat_lon(marker.latitude, marker.longitude)?;
        }
        Ok(())
    }

    /// Encode this specification as canonical `NvBinValue` map bytes for `nv.native_component`.
    pub fn encode_props(&self) -> Result<Vec<u8>, DecodeError> {
        let mut w = BinWriter::new();
        w.map(|m| {
            m.key("centerLat").f64(self.camera.center_lat);
            m.key("centerLon").f64(self.camera.center_lon);
            m.key("zoom").f64(self.camera.zoom);
            m.key("bearingDeg").f64(self.camera.bearing_deg);
            m.key("pitchDeg").f64(self.camera.pitch_deg);
            m.key("style").i64(i64::from(self.style as u8));
            m.key("showsUserLocation").bool(self.shows_user_location);
            m.key("showsCompass").bool(self.shows_compass);
            m.key("interactive").bool(self.interactive);
            m.key("providerHint").str(self.provider_hint.as_str());
            m.key("markers").array(|arr| {
                for marker in &self.markers {
                    arr.item().map(|mm| {
                        mm.key("id").str(&marker.id);
                        mm.key("latitude").f64(marker.latitude);
                        mm.key("longitude").f64(marker.longitude);
                        mm.key("title").str(&marker.title);
                        mm.key("subtitle").str(&marker.subtitle);
                        mm.key("draggable").bool(marker.draggable);
                        mm.key("tintRgba").i64(i64::from(marker.tint_rgba));
                    });
                }
            });
        });
        w.finish()
    }

    /// Project all markers to screen coordinates and return the nearest marker within `hit_radius_px`.
    #[must_use]
    pub fn hit_test_marker(
        &self,
        viewport: MapViewport,
        tap: ScreenPoint,
        hit_radius_px: f64,
    ) -> Option<&MapMarker> {
        let radius_sq = hit_radius_px * hit_radius_px;
        let mut best: Option<(&MapMarker, f64)> = None;
        for marker in &self.markers {
            let Ok(pt) = lat_lon_to_screen(self.camera, viewport, marker.latitude, marker.longitude) else {
                continue;
            };
            let dx = pt.x - tap.x;
            let dy = pt.y - tap.y;
            let dist_sq = dx * dx + dy * dy;
            if dist_sq <= radius_sq && best.is_none_or(|(_, d)| dist_sq < d) {
                best = Some((marker, dist_sq));
            }
        }
        best.map(|(m, _)| m)
    }
}

/// Web Mercator world pixel coordinate at a given zoom level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldPoint {
    pub x: f64,
    pub y: f64,
}

/// 2D logical pixel coordinate relative to the top-left of a map viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenPoint {
    pub x: f64,
    pub y: f64,
}

/// Wrap longitude into `[-180.0, 180.0]`.
#[must_use]
pub fn wrap_longitude(lon: f64) -> f64 {
    if !lon.is_finite() {
        return 0.0;
    }
    let wrapped = (lon + 180.0).rem_euclid(360.0) - 180.0;
    if wrapped == -180.0 && lon > 0.0 {
        180.0
    } else {
        wrapped
    }
}

/// Project WGS84 `(latitude, longitude)` into Web Mercator world pixels at `zoom`.
///
/// Rejects non-finite inputs and out-of-range latitudes (`|latitude| > 90`).
pub fn project_lat_lon(latitude: f64, longitude: f64, zoom: f64) -> Result<WorldPoint, NvModStatus> {
    if !latitude.is_finite()
        || !longitude.is_finite()
        || !zoom.is_finite()
        || !(-90.0..=90.0).contains(&latitude)
    {
        return Err(NvModStatus::InvalidArg);
    }
    let scale = TILE_SIZE_PX * 2.0_f64.powf(zoom.clamp(MIN_ZOOM, MAX_ZOOM));
    let lat = latitude.clamp(-MAX_MERCATOR_LAT, MAX_MERCATOR_LAT).to_radians();
    let x = (wrap_longitude(longitude) + 180.0) / 360.0 * scale;
    let sin_lat = lat.sin();
    let y = (0.5 - ((1.0 + sin_lat) / (1.0 - sin_lat)).ln() / (4.0 * PI)) * scale;
    Ok(WorldPoint { x, y })
}

/// Invert Web Mercator world pixels at `zoom` back to WGS84 `(latitude, longitude)`.
pub fn unproject_world(point: WorldPoint, zoom: f64) -> Result<(f64, f64), NvModStatus> {
    if !point.x.is_finite() || !point.y.is_finite() || !zoom.is_finite() {
        return Err(NvModStatus::InvalidArg);
    }
    let scale = TILE_SIZE_PX * 2.0_f64.powf(zoom.clamp(MIN_ZOOM, MAX_ZOOM));
    let lon = wrap_longitude((point.x / scale) * 360.0 - 180.0);
    let n = PI - (2.0 * PI * point.y) / scale;
    let lat = n.sinh().atan().to_degrees().clamp(-MAX_MERCATOR_LAT, MAX_MERCATOR_LAT);
    Ok((lat, lon))
}

/// Project WGS84 `(latitude, longitude)` to screen pixels, accounting for zoom and camera bearing.
pub fn lat_lon_to_screen(
    camera: MapCamera,
    viewport: MapViewport,
    latitude: f64,
    longitude: f64,
) -> Result<ScreenPoint, NvModStatus> {
    camera.validate()?;
    let cam = camera.normalized();
    let world_scale = TILE_SIZE_PX * 2.0_f64.powf(cam.zoom);
    let center = project_lat_lon(cam.center_lat, cam.center_lon, cam.zoom)?;
    let target = project_lat_lon(latitude, longitude, cam.zoom)?;
    let mut dx = target.x - center.x;
    if dx > world_scale * 0.5 {
        dx -= world_scale;
    } else if dx < -world_scale * 0.5 {
        dx += world_scale;
    }
    let dy = target.y - center.y;
    let rad = -cam.bearing_deg.to_radians();
    let (sin_r, cos_r) = rad.sin_cos();
    Ok(ScreenPoint {
        x: viewport.width_px * 0.5 + dx * cos_r - dy * sin_r,
        y: viewport.height_px * 0.5 + dx * sin_r + dy * cos_r,
    })
}

/// Invert a viewport pixel back to WGS84 `(latitude, longitude)`, accounting for camera bearing.
pub fn screen_to_lat_lon(
    camera: MapCamera,
    viewport: MapViewport,
    point: ScreenPoint,
) -> Result<(f64, f64), NvModStatus> {
    if !point.x.is_finite() || !point.y.is_finite() {
        return Err(NvModStatus::InvalidArg);
    }
    camera.validate()?;
    let cam = camera.normalized();
    let center = project_lat_lon(cam.center_lat, cam.center_lon, cam.zoom)?;
    let sx = point.x - viewport.width_px * 0.5;
    let sy = point.y - viewport.height_px * 0.5;
    let rad = cam.bearing_deg.to_radians();
    let (sin_r, cos_r) = rad.sin_cos();
    let dx = sx * cos_r - sy * sin_r;
    let dy = sx * sin_r + sy * cos_r;
    unproject_world(
        WorldPoint {
            x: center.x + dx,
            y: center.y + dy,
        },
        cam.zoom,
    )
}

/// Compute a camera centered on `bounds` whose zoom fits `bounds` inside `viewport` with `padding_px`.
pub fn fit_bounds_camera(
    bounds: GeoBounds,
    viewport: MapViewport,
    padding_px: f64,
) -> Result<MapCamera, NvModStatus> {
    if !padding_px.is_finite() || padding_px < 0.0 {
        return Err(NvModStatus::InvalidArg);
    }
    let avail_w = (viewport.width_px - 2.0 * padding_px).max(1.0);
    let avail_h = (viewport.height_px - 2.0 * padding_px).max(1.0);
    let sw = project_lat_lon(bounds.south, bounds.west, 0.0)?;
    let ne = project_lat_lon(bounds.north, bounds.east, 0.0)?;
    let span_x = (bounds.lon_span_deg() / 360.0) * TILE_SIZE_PX;
    let span_y = (sw.y - ne.y).abs();
    let zoom_x = if span_x > f64::EPSILON {
        (avail_w / span_x).log2()
    } else {
        MAX_ZOOM
    };
    let zoom_y = if span_y > f64::EPSILON {
        (avail_h / span_y).log2()
    } else {
        MAX_ZOOM
    };
    let zoom = zoom_x.min(zoom_y).clamp(MIN_ZOOM, MAX_ZOOM);
    let (center_lat, center_lon) = bounds.center();
    Ok(MapCamera {
        center_lat,
        center_lon,
        zoom,
        bearing_deg: 0.0,
        pitch_deg: 0.0,
    })
}

/// Host-side map adapter contract for headless/Skia/native-component integrations.
pub trait MapAdapter: Send + Sync {
    fn provider_name(&self) -> &'static str;
    fn apply(&self, spec: &MapViewSpec) -> Result<(), NvModStatus>;
}

/// Registry allowing host shells to plug in MapKit, MapLibre, Google Maps, or custom fallback adapters.
#[derive(Default)]
pub struct MapAdapterRegistry {
    adapters: Mutex<HashMap<String, Arc<dyn MapAdapter>>>,
}

impl MapAdapterRegistry {
    pub fn register(&self, name: impl Into<String>, adapter: Arc<dyn MapAdapter>) {
        let mut map = self
            .adapters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.insert(name.into(), adapter);
    }

    pub fn unregister(&self, name: &str) -> bool {
        let mut map = self
            .adapters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.remove(name).is_some()
    }

    #[must_use]
    pub fn resolve(&self, hint: MapProviderHint) -> Option<Arc<dyn MapAdapter>> {
        let map = self
            .adapters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if hint != MapProviderHint::Auto
            && let Some(found) = map.get(hint.as_str())
        {
            return Some(Arc::clone(found));
        }
        for key in ["apple_mapkit", "maplibre", "google_maps", "fallback"] {
            if let Some(found) = map.get(key) {
                return Some(Arc::clone(found));
            }
        }
        map.values().next().map(Arc::clone)
    }
}
