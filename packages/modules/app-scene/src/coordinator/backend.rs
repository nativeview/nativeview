//! `AppSceneBackend` implementation and surface open/close orchestration for [`HostAppScene`].

use nativeview_abi::SurfaceId;
use nativeview_host_services::ServiceError;
use nativeview_interop::{FlyoutAnchor, SceneState as InteropSceneState};

use crate::convert::{
    map_wm_error, presence_from_interop, presence_to_interop, reanchor_to_interop, rect_to_interop,
    scene_state_to_interop, spec_to_presentation,
};
use crate::spec::{
    AppPresence, AppSceneCapabilities, DisplayInfo, FlyoutAnchorKind, FlyoutReanchorSpec,
    SceneState, ScreenRect, SurfaceBoundsUpdate, SurfaceLifecycleKind, SurfaceOpenSpec,
    SurfaceRole,
};
use crate::validate::{
    validate_badge, validate_flyout_reanchor_spec, validate_screen_rect, validate_surface_open_spec,
    validate_title,
};
use crate::AppSceneBackend;

use super::{AppSceneCommand, HostAppScene, ManagedSurface};

enum OpenOutcome {
    Reused {
        sid: SurfaceId,
        was_hibernated: bool,
        bounds_changed: bool,
        promo: (AppPresence, bool),
    },
    Opened {
        sid: SurfaceId,
        promo: (AppPresence, bool),
    },
}

impl HostAppScene {
    pub(super) fn open_or_reuse_internal(&self, spec: SurfaceOpenSpec) -> Result<SurfaceId, ServiceError> {
        validate_surface_open_spec(&spec)?;
        let parent_bounds = SurfaceId::from_raw(spec.parent_surface_id).and_then(|pid| {
            self.lock()
                .wm
                .get(pid)
                .map(|w| w.descriptor.bounds)
        });
        let (computed_bounds, resolved_anchor, scale_factor) = self.resolve_flyout_bounds(
            &spec,
            spec.initial_bounds.width,
            spec.initial_bounds.height,
            parent_bounds,
        );

        let mut adjusted_spec = spec.clone();
        adjusted_spec.initial_bounds = computed_bounds;
        let presentation = spec_to_presentation(&adjusted_spec)?;

        // Single critical section for singleton lookup + reuse OR allocation + open (no TOCTOU).
        let outcome = {
            let mut st = self.lock();
            let existing = if spec.singleton {
                st.singletons
                    .get(&spec.surface_key)
                    .copied()
                    .filter(|&sid| st.wm.contains(sid))
            } else {
                None
            };
            if let Some(sid) = existing {
                let (was_hib, prev_bounds) = st
                    .wm
                    .get(sid)
                    .map(|w| (w.scene_state == InteropSceneState::Hibernated, w.descriptor.bounds))
                    .unwrap_or((false, rect_to_interop(computed_bounds)));
                if was_hib {
                    st.wm
                        .set_scene_state(sid, InteropSceneState::Normal)
                        .map_err(map_wm_error)?;
                }
                let next_interop = rect_to_interop(computed_bounds);
                let bounds_changed = prev_bounds != next_interop;
                let _ = st.wm.set_bounds_with_scale(sid, next_interop, scale_factor);
                if let Some(entry) = st.surfaces.get_mut(&sid) {
                    entry.spec = adjusted_spec.clone();
                    entry.last_anchor_rect = resolved_anchor;
                    entry.scale_factor = scale_factor;
                }
                st.wm.focus_window(sid).map_err(map_wm_error)?;
                st.drain_wm_events();
                OpenOutcome::Reused {
                    sid,
                    was_hibernated: was_hib,
                    bounds_changed,
                    promo: (st.requested_presence, st.has_promoting_window()),
                }
            } else {
                let sid = st.alloc_surface_id()?;
                st.wm
                    .open_window(sid, presentation.clone())
                    .map_err(map_wm_error)?;
                st.drain_wm_events();
                if spec.singleton {
                    st.singletons.insert(spec.surface_key.clone(), sid);
                }
                st.surfaces.insert(
                    sid,
                    ManagedSurface {
                        key: spec.surface_key.clone(),
                        singleton: spec.singleton,
                        hibernate_on_dismiss: spec.hibernate_on_dismiss,
                        role: spec.role,
                        spec: adjusted_spec.clone(),
                        last_anchor_rect: resolved_anchor,
                        scale_factor,
                    },
                );
                OpenOutcome::Opened {
                    sid,
                    promo: (st.requested_presence, st.has_promoting_window()),
                }
            }
        };

        match outcome {
            OpenOutcome::Reused {
                sid,
                was_hibernated,
                bounds_changed,
                promo,
            } => {
                let _ = self.platform.set_app_presence(promo.0, promo.1);
                if was_hibernated {
                    self.dispatch_command(AppSceneCommand::ShowSurface {
                        surface_id: sid,
                        spec,
                        computed_bounds: Some(computed_bounds),
                    });
                    self.emit_state(sid, SceneState::Normal);
                    self.emit_lifecycle(sid, SurfaceLifecycleKind::Shown);
                } else {
                    if bounds_changed {
                        self.dispatch_command(AppSceneCommand::SetBounds {
                            surface_id: sid,
                            bounds: computed_bounds,
                        });
                    }
                    self.dispatch_command(AppSceneCommand::FocusSurface { surface_id: sid });
                }
                self.emit_lifecycle(sid, SurfaceLifecycleKind::Focused);
                Ok(sid)
            }
            OpenOutcome::Opened { sid, promo } => {
                let _ = self.platform.set_app_presence(promo.0, promo.1);
                self.dispatch_command(AppSceneCommand::OpenSurface {
                    surface_id: sid,
                    spec: adjusted_spec,
                    presentation,
                    computed_bounds,
                });
                self.emit_lifecycle(sid, SurfaceLifecycleKind::Opened);
                Ok(sid)
            }
        }
    }

    pub(super) fn close_or_hibernate_internal(
        &self,
        sid: SurfaceId,
        force: bool,
    ) -> Result<(), ServiceError> {
        let entry = self
            .lock()
            .surfaces
            .get(&sid)
            .cloned()
            .ok_or_else(|| ServiceError::InvalidArg(format!("surface {} not found", sid.raw())))?;
        if !force && entry.hibernate_on_dismiss {
            let (changed, promo) = {
                let mut st = self.lock();
                let already = st
                    .wm
                    .get(sid)
                    .is_some_and(|w| w.scene_state == InteropSceneState::Hibernated);
                if already {
                    (false, (st.requested_presence, st.has_promoting_window()))
                } else {
                    st.wm
                        .set_scene_state(sid, InteropSceneState::Hibernated)
                        .map_err(map_wm_error)?;
                    st.drain_wm_events();
                    (true, (st.requested_presence, st.has_promoting_window()))
                }
            };
            if changed {
                let _ = self.platform.set_app_presence(promo.0, promo.1);
                self.dispatch_command(AppSceneCommand::HibernateSurface { surface_id: sid });
                self.emit_state(sid, SceneState::Hibernated);
                self.emit_lifecycle(sid, SurfaceLifecycleKind::Hibernated);
            }
            return Ok(());
        }
        if !force {
            let emitted = {
                let mut st = self.lock();
                let res = st.wm.request_close(sid).map_err(map_wm_error)?;
                st.drain_wm_events();
                res
            };
            if emitted {
                self.emit_lifecycle(sid, SurfaceLifecycleKind::CloseRequested);
            }
            return Ok(());
        }
        let (closed, promo, clear_progress) = {
            let mut st = self.lock();
            let closed = st.wm.close_window(sid).map_err(map_wm_error)?;
            st.drain_wm_events();
            let clear_progress = st.record_closed(&closed);
            (closed, (st.requested_presence, st.has_promoting_window()), clear_progress)
        };
        if clear_progress { self.platform.set_app_progress(crate::AppProgress::Clear); }
        let _ = self.platform.set_app_presence(promo.0, promo.1);
        self.dispatch_command(AppSceneCommand::CloseSurface {
            surface_id: sid,
            closed_ids: closed.clone(),
        });
        for cid in closed {
            self.emit_lifecycle(cid, SurfaceLifecycleKind::Closed);
        }
        Ok(())
    }
}


impl AppSceneBackend for HostAppScene {
    fn capabilities(&self) -> Result<AppSceneCapabilities, nativeview_abi::NvModStatus> {
        Ok(self.platform.capabilities())
    }

    fn set_app_presence(&self, presence: AppPresence) -> Result<(), nativeview_abi::NvModStatus> {
        let (effective, has_promo) = {
            let mut st = self.lock();
            st.requested_presence = presence;
            st.presence_set_by_app = true;
            st.wm.set_presence(presence_to_interop(presence));
            st.drain_wm_events();
            (
                presence_from_interop(st.wm.effective_presence()),
                st.has_promoting_window(),
            )
        };
        match self.platform.set_app_presence(presence, has_promo) {
            Ok(()) | Err(ServiceError::Unsupported) => {}
            Err(err) => return Err(err.into()),
        }
        self.dispatch_command(AppSceneCommand::SetPresence {
            requested: presence,
            effective,
        });
        self.emit_presence(presence);
        Ok(())
    }

    fn set_app_badge(&self, label: Option<String>) -> Result<(), nativeview_abi::NvModStatus> {
        validate_badge(label.as_deref())?;
        self.platform.set_app_badge(label.as_deref()).map_err(Into::into)
    }

    fn set_app_progress(&self, progress: crate::AppProgress) -> Result<(), nativeview_abi::NvModStatus> {
        self.platform.set_app_progress(progress);
        Ok(())
    }

    fn request_app_quit(&self) -> Result<(), nativeview_abi::NvModStatus> {
        self.lock().quit_requested = true;
        self.dispatch_command(AppSceneCommand::RequestAppQuit);
        Ok(())
    }

    fn open_surface(&self, spec: SurfaceOpenSpec) -> Result<u32, nativeview_abi::NvModStatus> {
        self.open_or_reuse_internal(spec)
            .map(SurfaceId::raw)
            .map_err(Into::into)
    }

    fn toggle_surface(
        &self,
        spec: SurfaceOpenSpec,
    ) -> Result<Option<u32>, nativeview_abi::NvModStatus> {
        validate_surface_open_spec(&spec)?;
        let resolved_rect = if spec.anchor_kind == FlyoutAnchorKind::StatusItem && spec.anchor_id != 0
        {
            self.resolve_status_anchor(spec.anchor_id)
                .map(|a| a.rect)
                .or(spec.anchor_rect)
        } else {
            spec.anchor_rect
        };
        let anchor_point = resolved_rect.map(|r| (r.x + r.width * 0.5, r.y + r.height * 0.5));
        {
            let mut st = self.lock();
            let now_ns = st.now_ns();
            if spec.role == SurfaceRole::AnchoredFlyout
                && spec.anchor_kind == FlyoutAnchorKind::StatusItem
                && st.debounce.should_suppress_reopen(now_ns, anchor_point)
            {
                st.debounce.clear();
                return Ok(None);
            }
            if let Some(&existing) = st.singletons.get(&spec.surface_key)
                && let Some(win) = st.wm.get(existing)
                && win.scene_state != InteropSceneState::Hibernated
            {
                let force_close = st
                    .surfaces
                    .get(&existing)
                    .is_none_or(|e| !e.hibernate_on_dismiss);
                drop(st);
                self.close_or_hibernate_internal(existing, force_close)?;
                return Ok(None);
            }
        }
        let mut singleton_spec = spec;
        singleton_spec.singleton = true;
        self.open_or_reuse_internal(singleton_spec)
            .map(|id| Some(id.raw()))
            .map_err(Into::into)
    }

    fn close_surface(&self, surface_id: u32, force: bool) -> Result<(), nativeview_abi::NvModStatus> {
        let surface_id = crate::validate_surface_id(surface_id)?;
        self.close_or_hibernate_internal(surface_id, force)
            .map_err(Into::into)
    }

    fn focus_surface(&self, surface_id: u32) -> Result<(), nativeview_abi::NvModStatus> {
        let surface_id = crate::validate_surface_id(surface_id)?;
        {
            let mut st = self.lock();
            st.wm.focus_window(surface_id).map_err(map_wm_error)?;
            st.drain_wm_events();
        }
        self.dispatch_command(AppSceneCommand::FocusSurface { surface_id });
        self.emit_lifecycle(surface_id, SurfaceLifecycleKind::Focused);
        Ok(())
    }

    fn set_surface_title(&self, surface_id: u32, title: &str) -> Result<(), nativeview_abi::NvModStatus> {
        let surface_id = crate::validate_surface_id(surface_id)?;
        validate_title(title)?;
        {
            let mut st = self.lock();
            st.wm
                .set_title(surface_id, title.to_owned())
                .map_err(map_wm_error)?;
            st.drain_wm_events();
        }
        self.dispatch_command(AppSceneCommand::SetTitle {
            surface_id,
            title: title.to_owned(),
        });
        Ok(())
    }

    fn set_surface_bounds(
        &self,
        surface_id: u32,
        bounds: ScreenRect,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        let surface_id = crate::validate_surface_id(surface_id)?;
        validate_screen_rect(bounds, true, "bounds")?;
        let (actual, scale_factor) = {
            let mut st = self.lock();
            st.wm
                .set_bounds(surface_id, rect_to_interop(bounds))
                .map_err(map_wm_error)?;
            st.drain_wm_events();
            let actual = st
                .wm
                .get(surface_id)
                .map(|w| {
                    let b = w.descriptor.bounds;
                    ScreenRect::new(b.x, b.y, b.width, b.height)
                })
                .unwrap_or(bounds);
            let sf = st
                .surfaces
                .get(&surface_id)
                .map(|e| e.scale_factor)
                .filter(|s| s.is_finite() && *s > 0.0)
                .unwrap_or(1.0);
            (actual, sf)
        };
        self.dispatch_command(AppSceneCommand::SetBounds {
            surface_id,
            bounds: actual,
        });
        self.emit_bounds(SurfaceBoundsUpdate {
            surface_id: surface_id.raw(),
            x: actual.x,
            y: actual.y,
            width: actual.width,
            height: actual.height,
            scale_factor,
        });
        Ok(())
    }

    fn set_surface_state(
        &self,
        surface_id: u32,
        state: SceneState,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        let surface_id = crate::validate_surface_id(surface_id)?;
        let (changed, promo) = {
            let mut st = self.lock();
            let target = scene_state_to_interop(state);
            let unchanged = st
                .wm
                .get(surface_id)
                .is_some_and(|w| w.scene_state == target && w.descriptor.state == target);
            st.wm
                .set_scene_state(surface_id, target)
                .map_err(map_wm_error)?;
            st.drain_wm_events();
            (!unchanged, (st.requested_presence, st.has_promoting_window()))
        };
        let _ = self.platform.set_app_presence(promo.0, promo.1);
        self.dispatch_command(AppSceneCommand::SetSceneState { surface_id, state });
        if changed {
            self.emit_state(surface_id, state);
        }
        Ok(())
    }

    fn reanchor_flyout(&self, spec: FlyoutReanchorSpec) -> Result<(), nativeview_abi::NvModStatus> {
        let sid = validate_flyout_reanchor_spec(&spec)?;
        let (anchor, edge) = reanchor_to_interop(&spec)?;
        let (candidate_spec, cur_w, cur_h, parent_bounds) = {
            let mut st = self.lock();
            let Some(entry) = st.surfaces.get(&sid) else {
                return Err(nativeview_abi::NvModStatus::InvalidArg);
            };
            if entry.role != SurfaceRole::AnchoredFlyout {
                return Err(nativeview_abi::NvModStatus::InvalidArg);
            }
            let mut next_spec = entry.spec.clone();
            next_spec.anchor_kind = spec.anchor_kind;
            next_spec.anchor_id = spec.anchor_id;
            next_spec.anchor_rect = spec.anchor_rect;
            next_spec.preferred_edge = spec.preferred_edge;
            st.wm
                .reanchor_flyout(sid, anchor, edge)
                .map_err(map_wm_error)?;
            st.drain_wm_events();
            let b = st
                .wm
                .get(sid)
                .map(|w| w.descriptor.bounds)
                .unwrap_or_default();
            let pb = match anchor {
                FlyoutAnchor::SurfaceRect { surface_id: pid, .. } => {
                    st.wm.get(pid).map(|w| w.descriptor.bounds)
                }
                _ => None,
            };
            (next_spec, b.width, b.height, pb)
        };
        let (next_bounds, resolved_anchor, scale_factor) =
            self.resolve_flyout_bounds(&candidate_spec, cur_w, cur_h, parent_bounds);
        {
            let mut st = self.lock();
            st.wm
                .set_bounds_with_scale(sid, rect_to_interop(next_bounds), scale_factor)
                .map_err(map_wm_error)?;
            st.drain_wm_events();
            if let Some(entry) = st.surfaces.get_mut(&sid) {
                entry.spec = candidate_spec;
                entry.last_anchor_rect = resolved_anchor;
                entry.scale_factor = scale_factor;
            }
        }
        self.dispatch_command(AppSceneCommand::ReanchorFlyout {
            surface_id: sid,
            bounds: next_bounds,
        });
        self.emit_bounds(SurfaceBoundsUpdate {
            surface_id: sid.raw(),
            x: next_bounds.x,
            y: next_bounds.y,
            width: next_bounds.width,
            height: next_bounds.height,
            scale_factor,
        });
        Ok(())
    }

    fn respond_close_request(&self, surface_id: u32, allow: bool) -> Result<(), nativeview_abi::NvModStatus> {
        let surface_id = crate::validate_surface_id(surface_id)?;
        let (closed, promo, clear_progress) = {
            let mut st = self.lock();
            let closed = st
                .wm
                .respond_close_request(surface_id, allow)
                .map_err(map_wm_error)?;
            st.drain_wm_events();
            let clear_progress = st.record_closed(&closed);
            (closed, (st.requested_presence, st.has_promoting_window()), clear_progress)
        };
        if clear_progress { self.platform.set_app_progress(crate::AppProgress::Clear); }
        let _ = self.platform.set_app_presence(promo.0, promo.1);
        self.dispatch_command(AppSceneCommand::RespondCloseRequest {
            surface_id,
            allow,
            closed_ids: closed.clone(),
        });
        for cid in closed {
            self.emit_lifecycle(cid, SurfaceLifecycleKind::Closed);
        }
        Ok(())
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>, nativeview_abi::NvModStatus> {
        self.platform.list_displays().map_err(Into::into)
    }
}
