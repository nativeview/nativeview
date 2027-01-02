//! Interruptible camera motion on a caller-supplied monotonic clock.
use super::{MAX_MERCATOR_LAT, MapCamera, wrap_longitude};
use nativeview_abi::NvModStatus;
use std::time::Duration;

/// A move runs in the renderer, independently of application reconciliation.
#[derive(Clone, Copy, Debug)]
pub struct CameraMotion {
    from: MapCamera,
    to: MapCamera,
    start: Duration,
    duration: Duration,
}

impl CameraMotion {
    /// Start at rest.
    pub fn new(camera: MapCamera) -> Result<Self, NvModStatus> {
        camera.validate()?;
        let camera = camera.normalized();
        Ok(Self {
            from: camera,
            to: camera,
            start: Duration::ZERO,
            duration: Duration::ZERO,
        })
    }

    /// Retarget from the current frame. Use zero duration for reduced motion.
    pub fn move_to(
        &mut self,
        camera: MapCamera,
        now: Duration,
        duration: Duration,
    ) -> Result<(), NvModStatus> {
        camera.validate()?;
        self.from = self.sample(now);
        self.to = camera.normalized();
        self.start = now;
        self.duration = duration;
        Ok(())
    }

    /// Hand off the current pose to a gesture without finishing the old move.
    pub fn interrupt(&mut self, now: Duration) -> MapCamera {
        self.to = self.sample(now);
        self.duration = Duration::ZERO;
        self.to
    }

    /// Interpolate angular values on their shortest arcs and latitude in Mercator space.
    pub fn sample(&self, now: Duration) -> MapCamera {
        let elapsed = now.saturating_sub(self.start);
        if elapsed >= self.duration {
            return self.to;
        }
        if elapsed.is_zero() {
            return self.from;
        }
        let t = elapsed.as_secs_f64() / self.duration.as_secs_f64();
        let mix = |a: f64, b: f64| a + (b - a) * t;
        let angle = |a: f64, b: f64| a + wrap_longitude(b - a) * t;
        let mercator = |lat: f64| lat.to_radians().tan().asinh();
        let a = self.from;
        let b = self.to;
        MapCamera {
            center_lat: mix(mercator(a.center_lat), mercator(b.center_lat))
                .sinh()
                .atan()
                .to_degrees()
                .clamp(-MAX_MERCATOR_LAT, MAX_MERCATOR_LAT),
            center_lon: wrap_longitude(angle(a.center_lon, b.center_lon)),
            zoom: mix(a.zoom, b.zoom),
            bearing_deg: angle(a.bearing_deg, b.bearing_deg).rem_euclid(360.),
            pitch_deg: mix(a.pitch_deg, b.pitch_deg),
        }
    }
}
