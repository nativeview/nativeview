//! Pure-Rust IMU vector math, quaternion normalization/SLERP/Euler conversions, and low-pass filtering.

use crate::spec::{AttitudeSample, Vec3Sample};

/// Standard gravity in m/s² (ISO 80000-3).
pub const STANDARD_GRAVITY_MPS2: f64 = 9.80665;

/// Intrinsic ZYX Euler orientation angles in radians (`roll` X, `pitch` Y, `yaw` Z).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EulerAngles {
    pub roll_rad: f64,
    pub pitch_rad: f64,
    pub yaw_rad: f64,
}

/// Euclidean magnitude of a 3-axis sample.
#[must_use]
pub fn vec3_magnitude(sample: &Vec3Sample) -> f64 {
    (sample.x * sample.x + sample.y * sample.y + sample.z * sample.z).sqrt()
}

/// Normalize an [`AttitudeSample`] quaternion to unit length, returning identity `(0, 0, 0, 1)` on zero/non-finite input.
#[must_use]
pub fn attitude_normalize(sample: AttitudeSample) -> AttitudeSample {
    let norm_sq = sample.qx * sample.qx
        + sample.qy * sample.qy
        + sample.qz * sample.qz
        + sample.qw * sample.qw;
    if !norm_sq.is_finite() || norm_sq <= 1e-18 {
        return AttitudeSample {
            qx: 0.0,
            qy: 0.0,
            qz: 0.0,
            qw: 1.0,
            timestamp_ns: sample.timestamp_ns,
        };
    }
    let inv = norm_sq.sqrt().recip();
    AttitudeSample {
        qx: sample.qx * inv,
        qy: sample.qy * inv,
        qz: sample.qz * inv,
        qw: sample.qw * inv,
        timestamp_ns: sample.timestamp_ns,
    }
}

/// Construct a unit [`AttitudeSample`] quaternion from intrinsic ZYX Euler angles (radians).
#[must_use]
pub fn attitude_from_euler(angles: EulerAngles, timestamp_ns: i64) -> AttitudeSample {
    let (sr, cr) = (angles.roll_rad * 0.5).sin_cos();
    let (sp, cp) = (angles.pitch_rad * 0.5).sin_cos();
    let (sy, cy) = (angles.yaw_rad * 0.5).sin_cos();
    attitude_normalize(AttitudeSample {
        qx: sr * cp * cy - cr * sp * sy,
        qy: cr * sp * cy + sr * cp * sy,
        qz: cr * cp * sy - sr * sp * cy,
        qw: cr * cp * cy + sr * sp * sy,
        timestamp_ns,
    })
}

/// Convert a unit [`AttitudeSample`] quaternion into intrinsic ZYX Euler angles (radians).
#[must_use]
pub fn attitude_to_euler(sample: AttitudeSample) -> EulerAngles {
    let q = attitude_normalize(sample);
    let sinr_cosp = 2.0 * (q.qw * q.qx + q.qy * q.qz);
    let cosr_cosp = 1.0 - 2.0 * (q.qx * q.qx + q.qy * q.qy);
    let roll_rad = sinr_cosp.atan2(cosr_cosp);

    let sinp = (2.0 * (q.qw * q.qy - q.qz * q.qx)).clamp(-1.0, 1.0);
    let pitch_rad = sinp.asin();

    let siny_cosp = 2.0 * (q.qw * q.qz + q.qx * q.qy);
    let cosy_cosp = 1.0 - 2.0 * (q.qy * q.qy + q.qz * q.qz);
    let yaw_rad = siny_cosp.atan2(cosy_cosp);

    EulerAngles {
        roll_rad,
        pitch_rad,
        yaw_rad,
    }
}

/// Rotate a 3D vector `(x, y, z)` by a unit quaternion `q * (0, v) * q⁻¹`.
#[must_use]
pub fn attitude_rotate_vec3(sample: AttitudeSample, v: [f64; 3]) -> [f64; 3] {
    let q = attitude_normalize(sample);
    let tx = 2.0 * (q.qy * v[2] - q.qz * v[1]);
    let ty = 2.0 * (q.qz * v[0] - q.qx * v[2]);
    let tz = 2.0 * (q.qx * v[1] - q.qy * v[0]);
    [
        v[0] + q.qw * tx + (q.qy * tz - q.qz * ty),
        v[1] + q.qw * ty + (q.qz * tx - q.qx * tz),
        v[2] + q.qw * tz + (q.qx * ty - q.qy * tx),
    ]
}

/// Shortest-arc spherical linear interpolation (`t` clamped to `[0.0, 1.0]`) between two attitudes.
#[must_use]
pub fn attitude_slerp(a: AttitudeSample, b: AttitudeSample, t: f64) -> AttitudeSample {
    let t = t.clamp(0.0, 1.0);
    let qa = attitude_normalize(a);
    let mut qb = attitude_normalize(b);
    let mut dot = qa.qx * qb.qx + qa.qy * qb.qy + qa.qz * qb.qz + qa.qw * qb.qw;
    if dot < 0.0 {
        dot = -dot;
        qb.qx = -qb.qx;
        qb.qy = -qb.qy;
        qb.qz = -qb.qz;
        qb.qw = -qb.qw;
    }
    let ts = a.timestamp_ns + (((b.timestamp_ns - a.timestamp_ns) as f64) * t).round() as i64;
    if dot > 0.9995 {
        return attitude_normalize(AttitudeSample {
            qx: qa.qx + t * (qb.qx - qa.qx),
            qy: qa.qy + t * (qb.qy - qa.qy),
            qz: qa.qz + t * (qb.qz - qa.qz),
            qw: qa.qw + t * (qb.qw - qa.qw),
            timestamp_ns: ts,
        });
    }
    let theta_0 = dot.clamp(-1.0, 1.0).acos();
    let theta = theta_0 * t;
    let sin_theta = theta.sin();
    let sin_theta_0 = theta_0.sin();
    let s0 = theta.cos() - dot * sin_theta / sin_theta_0;
    let s1 = sin_theta / sin_theta_0;
    attitude_normalize(AttitudeSample {
        qx: s0 * qa.qx + s1 * qb.qx,
        qy: s0 * qa.qy + s1 * qb.qy,
        qz: s0 * qa.qz + s1 * qb.qz,
        qw: s0 * qa.qw + s1 * qb.qw,
        timestamp_ns: ts,
    })
}

/// First-order exponential low-pass filter for separating gravity or smoothing noisy IMU axes.
#[derive(Debug, Clone, Copy)]
pub struct LowPassFilter {
    alpha: f64,
    state: Option<[f64; 3]>,
}

impl LowPassFilter {
    /// Construct a filter with smoothing factor `alpha` clamped to `(0.0, 1.0]`.
    #[must_use]
    pub fn new(alpha: f64) -> Self {
        let clamped = if alpha.is_finite() {
            alpha.clamp(1e-6, 1.0)
        } else {
            0.2
        };
        Self {
            alpha: clamped,
            state: None,
        }
    }

    /// Feed one 3-axis sample and return the smoothed vector.
    pub fn update(&mut self, sample: &Vec3Sample) -> Vec3Sample {
        let next = match self.state {
            None => [sample.x, sample.y, sample.z],
            Some(prev) => [
                prev[0] + self.alpha * (sample.x - prev[0]),
                prev[1] + self.alpha * (sample.y - prev[1]),
                prev[2] + self.alpha * (sample.z - prev[2]),
            ],
        };
        self.state = Some(next);
        Vec3Sample {
            x: next[0],
            y: next[1],
            z: next[2],
            timestamp_ns: sample.timestamp_ns,
        }
    }

    /// Reset filter state.
    pub fn reset(&mut self) {
        self.state = None;
    }
}
