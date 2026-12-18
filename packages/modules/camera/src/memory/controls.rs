//! Device controls of the in-memory camera: zoom and zoom ramps, torch, focus, exposure, white
//! balance, and 3A locks.


use nativeview_host_services::ServiceError;

use crate::spec::{CameraTorchMode, CameraWhiteBalanceMode};
use crate::lifecycle::{
    validate_and_clamp_manual_exposure, validate_and_clamp_white_balance,
    validate_and_clamp_zoom_ramp,
};

use crate::negotiate::{clamp_exposure_bias, clamp_zoom};
use super::MemoryCameraBackend;

impl MemoryCameraBackend {
    /// Sets the zoom factor, e.g. `2.0`, clamped to the camera's range. Cancels a running zoom
    /// ramp. Fails with `InvalidArg` unless `zoom` is finite and above `0`.
    pub fn set_zoom(&self, session_id: u32, zoom: f32) -> Result<(), ServiceError> {
        if !zoom.is_finite() || zoom <= 0.0 {
            return Err(ServiceError::InvalidArg("zoom must be finite and > 0".into()));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *st;
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let clamped = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .map_or(zoom, |d| clamp_zoom(zoom, d));
        sess.zoom = clamped;
        sess.zoom_ramp_rate = None;
        Ok(())
    }

    /// Sets the torch (flash light). Any mode other than `Off` fails with `Unsupported` on a camera
    /// without a torch.
    pub fn set_torch(&self, session_id: u32, mode: CameraTorchMode) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *st;
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let has_torch = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .is_some_and(|d| d.has_torch);
        if mode != CameraTorchMode::Off && !has_torch {
            return Err(ServiceError::Unsupported);
        }
        sess.torch = mode;
        Ok(())
    }

    /// Focuses on a point of the preview. `x` and `y` run from `0.0` (left/top) to `1.0`
    /// (right/bottom), e.g. `0.5, 0.5` for the center; other values fail with `InvalidArg`.
    pub fn focus_point(&self, session_id: u32, x: f32, y: f32) -> Result<(), ServiceError> {
        if !x.is_finite() || !y.is_finite() || !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y)
        {
            return Err(ServiceError::InvalidArg("focus point out of [0, 1] range".into()));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        sess.last_focus_point = Some((x, y));
        Ok(())
    }

    /// Sets exposure compensation in EV steps, e.g. `-1.0`, clamped to the camera's range. Fails
    /// with `InvalidArg` if `ev` is not finite.
    pub fn set_exposure_bias(&self, session_id: u32, ev: f32) -> Result<(), ServiceError> {
        if !ev.is_finite() {
            return Err(ServiceError::InvalidArg("exposure bias must be finite".into()));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *st;
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let clamped = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .map_or(ev, |d| clamp_exposure_bias(ev, d));
        sess.exposure_bias = clamped;
        Ok(())
    }

    /// Zooms smoothly to `zoom` (e.g. `3.0`) at `rate` powers of two per second, clamped to the
    /// supported ranges. Fails with `InvalidArg` for values that are not positive and finite.
    pub fn ramp_zoom(&self, session_id: u32, zoom: f32, rate: f32) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *st;
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let dev = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .ok_or(ServiceError::NotFound)?;
        let clamped = validate_and_clamp_zoom_ramp(zoom, rate, dev)?;
        sess.zoom = clamped.zoom;
        sess.zoom_ramp_rate = Some(clamped.rate);
        Ok(())
    }

    /// Cancels a running smooth zoom. The current zoom stays as it is.
    pub fn cancel_zoom_ramp(&self, session_id: u32) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        sess.zoom_ramp_rate = None;
        Ok(())
    }

    /// Sets ISO (e.g. `400.0`) and shutter time in nanoseconds (e.g. `8_333_333`), clamped to the
    /// camera's range, and locks auto exposure. Fails with `Unsupported` if the camera has no
    /// manual controls.
    pub fn set_manual_exposure(
        &self,
        session_id: u32,
        iso: f32,
        duration_ns: u64,
    ) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *st;
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let dev = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .ok_or(ServiceError::NotFound)?;
        let clamped = validate_and_clamp_manual_exposure(iso, duration_ns, dev)?;
        sess.manual_iso = Some(clamped.iso);
        sess.manual_exposure_duration_ns = Some(clamped.duration_ns);
        sess.lock_ae = true;
        Ok(())
    }

    /// Sets the white-balance mode. In `Manual` mode `temperature_k` (Kelvin, e.g. `5600.0`) and
    /// `tint` are applied, clamped. Any mode other than `Auto` locks auto white balance.
    pub fn set_white_balance(
        &self,
        session_id: u32,
        mode: CameraWhiteBalanceMode,
        temperature_k: f32,
        tint: f32,
    ) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *st;
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let dev = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .ok_or(ServiceError::NotFound)?;
        let clamped = validate_and_clamp_white_balance(mode, temperature_k, tint, dev)?;
        sess.white_balance_mode = clamped.mode;
        if clamped.mode == CameraWhiteBalanceMode::Manual {
            sess.white_balance_temperature_k = clamped.temperature_k;
            sess.white_balance_tint = clamped.tint;
        }
        sess.lock_awb = clamped.mode != CameraWhiteBalanceMode::Auto;
        Ok(())
    }

    /// Locks (`true`) or unlocks (`false`) auto focus, auto exposure and auto white balance.
    /// Unlocking exposure clears the manual ISO and shutter time; unlocking white balance returns
    /// to `Auto`.
    pub fn set_3a_lock(
        &self,
        session_id: u32,
        lock_af: bool,
        lock_ae: bool,
        lock_awb: bool,
    ) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        sess.lock_af = lock_af;
        sess.lock_ae = lock_ae;
        if !lock_ae {
            sess.manual_iso = None;
            sess.manual_exposure_duration_ns = None;
        }
        sess.lock_awb = lock_awb;
        if !lock_awb {
            sess.white_balance_mode = CameraWhiteBalanceMode::Auto;
        }
        Ok(())
    }
}
