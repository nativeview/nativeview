//! Session snapshot types and configuration resolution for [`crate::MemoryCameraBackend`].

use std::collections::BTreeMap;

use nativeview_abi::{NvDirectEventSink, SurfaceToken};
use nativeview_host_services::ServiceError;

use crate::spec::{
    CameraCapabilities, CameraDeviceInfo, CameraDimensions, CameraFormatInfo,
    CameraPermissionState, CameraPhotoQualityPrioritization, CameraReactionKind,
    CameraSessionConfig, CameraSessionState, CameraTorchMode, CameraVideoEffectsState,
    CameraWhiteBalanceMode,
};
use crate::negotiate::{
    clamp_exposure_bias, clamp_fps, clamp_zoom, negotiate_format, resolve_max_photo_dimensions,
    select_device,
};

/// Typed handle for an in-memory camera capture session.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CameraSessionId(pub u32);

impl PartialEq<u32> for CameraSessionId {
    #[inline]
    fn eq(&self, other: &u32) -> bool {
        self.0 == *other
    }
}

#[derive(Debug, Clone)]
pub struct MemorySessionSnapshot {
    pub session_id: CameraSessionId,
    pub owner_surface: SurfaceToken,
    pub device_id: String,
    pub format_id: crate::negotiate::CameraFormatId,
    pub state: CameraSessionState,
    pub active: bool,
    pub enable_hdr: bool,
    pub enable_multi_cam: bool,
    pub photo_quality_prioritization: CameraPhotoQualityPrioritization,
    pub max_photo_dimensions: Option<CameraDimensions>,
    pub zoom: f32,
    pub zoom_ramp_rate: Option<f32>,
    pub torch: CameraTorchMode,
    pub exposure_bias: f32,
    pub manual_iso: Option<f32>,
    pub manual_exposure_duration_ns: Option<u64>,
    pub white_balance_mode: CameraWhiteBalanceMode,
    pub white_balance_temperature_k: f32,
    pub white_balance_tint: f32,
    pub lock_af: bool,
    pub lock_ae: bool,
    pub lock_awb: bool,
    pub last_focus_point: Option<(f32, f32)>,
    pub recording_path: Option<String>,
    pub recording_paused: bool,
    pub recording_audio: bool,
    pub effective_fps: f32,
    pub width: u32,
    pub height: u32,
    pub photo_width: u32,
    pub photo_height: u32,
}

#[derive(Debug)]
pub(crate) struct MemoryCameraState {
    pub(crate) capabilities: CameraCapabilities,
    pub(crate) permission: CameraPermissionState,
    pub(crate) audio_permission: CameraPermissionState,
    pub(crate) devices: Vec<CameraDeviceInfo>,
    pub(crate) formats: BTreeMap<String, Vec<CameraFormatInfo>>,
    pub(crate) sessions: BTreeMap<u32, MemorySessionSnapshot>,
    pub(crate) video_effects: CameraVideoEffectsState,
    pub(crate) last_reaction: Option<CameraReactionKind>,
    pub(crate) system_effects_ui_opens: u32,
    pub(crate) event_sink: Option<NvDirectEventSink>,
    pub(crate) next_session_id: u32,
    pub(crate) photo_seq: u64,
}

pub(crate) fn snapshot_memory_video_effects(
    st: &MemoryCameraState,
    session_id: u32,
) -> Result<(SurfaceToken, CameraVideoEffectsState), ServiceError> {
    let (target, active) = if session_id != 0 {
        let sess = st.sessions.get(&session_id).ok_or(ServiceError::NotFound)?;
        (sess.owner_surface, sess.active)
    } else {
        (SurfaceToken::NULL, false)
    };
    let mut snap = st.video_effects.clone();
    snap.center_stage_active = active && snap.center_stage_enabled;
    snap.portrait_active = active && snap.portrait_enabled;
    snap.studio_light_active = active && snap.studio_light_enabled;
    snap.background_replacement_active = active && snap.background_replacement_enabled;
    snap.can_perform_reactions = active && snap.reactions_enabled;
    Ok((target, snap))
}

pub(crate) fn default_memory_video_effects() -> CameraVideoEffectsState {
    CameraVideoEffectsState {
        center_stage_supported: true,
        center_stage_enabled: false,
        center_stage_active: false,
        portrait_supported: true,
        portrait_enabled: false,
        portrait_active: false,
        portrait_aperture: 3.0,
        portrait_aperture_min: 2.0,
        portrait_aperture_max: 4.0,
        studio_light_supported: true,
        studio_light_enabled: false,
        studio_light_active: false,
        studio_light_intensity: 0.5,
        background_replacement_supported: true,
        background_replacement_enabled: false,
        background_replacement_active: false,
        background_replacement_url: String::new(),
        reactions_supported: true,
        reactions_enabled: true,
        reaction_gestures_enabled: false,
        can_perform_reactions: false,
        can_control_effects_in_app: true,
        supports_system_effects_ui: true,
        available_reactions: vec![
            CameraReactionKind::Heart,
            CameraReactionKind::ThumbsUp,
            CameraReactionKind::ThumbsDown,
            CameraReactionKind::Balloons,
            CameraReactionKind::Rain,
            CameraReactionKind::Confetti,
            CameraReactionKind::Lasers,
            CameraReactionKind::Fireworks,
        ],
    }
}

pub(crate) fn resolve_session_snapshot(
    st: &MemoryCameraState,
    session_id: u32,
    owner_surface: SurfaceToken,
    config: &CameraSessionConfig,
    preserved_exposure_bias: f32,
) -> Result<MemorySessionSnapshot, ServiceError> {
    if let Some(dim) = config.max_photo_dimensions
        && (dim.width == 0 || dim.height == 0)
    {
        return Err(ServiceError::InvalidArg(
            "max_photo_dimensions width and height must be > 0".into(),
        ));
    }
    let dev_idx = select_device(&st.devices, &config.device_id, config.position, config.lens_kind)
        .ok_or(ServiceError::NotFound)?;
    let dev = &st.devices[dev_idx];
    let fmts = st
        .formats
        .get(&dev.id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let (chosen_fmt, negotiated_fps) = if let Some(fid) = config.format_id {
        let f = fmts
            .iter()
            .find(|f| f.format_id == fid)
            .ok_or(ServiceError::NotFound)?;
        (Some(f), None)
    } else {
        let neg = negotiate_format(fmts, &config.constraints);
        (
            neg.format_index.and_then(|i| fmts.get(i.0)),
            Some(neg.effective_fps),
        )
    };
    let (format_id, width, height, effective_fps, resolved_photo) = match chosen_fmt {
        Some(f) => {
            let fps = if config.target_fps.is_finite() && config.target_fps > 0.0 {
                clamp_fps(config.target_fps, f)
            } else if let Some(neg_fps) = negotiated_fps {
                neg_fps
            } else {
                clamp_fps(config.target_fps, f)
            };
            let photo_dim =
                resolve_max_photo_dimensions(f, config.max_photo_dimensions, &config.constraints);
            (f.format_id, f.video_width, f.video_height, fps, photo_dim)
        }
        None => (0, 1280, 720, 30.0, config.max_photo_dimensions),
    };
    let (photo_width, photo_height) = resolved_photo
        .map(|d| (d.width, d.height))
        .unwrap_or((width, height));
    let torch = if dev.has_torch {
        config.torch
    } else {
        CameraTorchMode::Off
    };
    Ok(MemorySessionSnapshot {
        session_id: CameraSessionId(session_id),
        owner_surface: owner_surface.canonicalize(),
        device_id: dev.id.clone(),
        format_id: crate::negotiate::CameraFormatId(format_id),
        state: if config.active {
            CameraSessionState::Active
        } else {
            CameraSessionState::Ready
        },
        active: config.active,
        enable_hdr: config.enable_hdr && chosen_fmt.is_some_and(|f| f.supports_video_hdr),
        enable_multi_cam: config.enable_multi_cam && st.capabilities.supports_multi_cam,
        photo_quality_prioritization: config.photo_quality_prioritization,
        max_photo_dimensions: resolved_photo,
        zoom: clamp_zoom(config.zoom, dev),
        zoom_ramp_rate: None,
        torch,
        exposure_bias: clamp_exposure_bias(preserved_exposure_bias, dev),
        manual_iso: None,
        manual_exposure_duration_ns: None,
        white_balance_mode: CameraWhiteBalanceMode::Auto,
        white_balance_temperature_k: 5500.0,
        white_balance_tint: 0.0,
        lock_af: false,
        lock_ae: false,
        lock_awb: false,
        last_focus_point: None,
        recording_path: None,
        recording_paused: false,
        recording_audio: false,
        effective_fps,
        width,
        height,
        photo_width,
        photo_height,
    })
}
