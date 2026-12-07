// Out-of-line inline method definitions for `nv::app_scene::AppSceneHostBase`
// (lifecycle transitions, flyout anchoring, toggle debounce, and surface open/reuse).
#pragma once

namespace nv::app_scene {

inline bool AppSceneHostBase::handle_os_close_request(uint32_t surface_id) {
  std::function<void(uint32_t)> hibernate_cb;
  bool did_hibernate = false;
  bool emitted_close_req = false;
  bool handled = false;
  const bool has_sink = sink_->has_sink();
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surface_id);
    if (it == surfaces_.end()) return false;
    if (it->second.hibernate_on_dismiss) {
      handled = true;
      if (it->second.state != nv::hybrid::SceneState::Hibernated) {
        if (wm().set_scene_state(surface_id, static_cast<uint8_t>(nv::hybrid::SceneState::Hibernated)) == NV_WM_OK) {
          wm().drain_discard();
          it->second.state = nv::hybrid::SceneState::Hibernated;
          did_hibernate = true;
          hibernate_cb = callbacks_.on_hibernate_surface;
        }
      }
    } else if (it->second.close_veto && has_sink) {
      if (wm().request_close(surface_id, emitted_close_req) == NV_WM_OK) {
        wm().drain_discard();
        handled = true;
      }
    }
  }
  if (did_hibernate) {
    if (hibernate_cb) dispatch_ui_sync([cb = std::move(hibernate_cb), surface_id] { cb(surface_id); });
    emit_state_changed(surface_id, nv::hybrid::SceneState::Hibernated);
    emit_lifecycle(surface_id, nv::hybrid::SurfaceLifecycleKind::Hibernated);
  } else if (emitted_close_req) {
    emit_lifecycle(surface_id, nv::hybrid::SurfaceLifecycleKind::CloseRequested);
  }
  return handled;
}

inline void AppSceneHostBase::notify_flyout_dismissed(
    uint32_t surface_id, nv::hybrid::SurfaceLifecycleKind kind,
    std::optional<nv::hybrid::ScreenRect> anchor_rect, uint64_t now_ns) {
  const uint64_t ts = now_ns != 0u ? now_ns : (nv::host::steady_now_us() * 1000u);
  std::function<void(uint32_t)> hibernate_cb;
  std::function<void(uint32_t)> close_cb;
  bool hibernated = false;
  std::vector<uint32_t> closed_ids;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surface_id);
    if (it == surfaces_.end() || it->second.state == nv::hybrid::SceneState::Hibernated) return;
    std::optional<NvWmRect> wm_anchor;
    if (anchor_rect.has_value()) {
      wm_anchor = detail::to_wm_rect(*anchor_rect);
    } else if (it->second.last_anchor.has_value()) {
      wm_anchor = detail::to_wm_rect(it->second.last_anchor->rect);
    }
    debounce().record_dismissal(ts, wm_anchor);
    if (it->second.hibernate_on_dismiss) {
      (void)wm().set_scene_state(surface_id, static_cast<uint8_t>(nv::hybrid::SceneState::Hibernated));
      wm().drain_discard();
      it->second.state = nv::hybrid::SceneState::Hibernated;
      hibernated = true;
      hibernate_cb = callbacks_.on_hibernate_surface;
    } else {
      if (wm().close_window(surface_id, closed_ids) == NV_WM_OK) {
        wm().drain_discard();
        erase_closed_locked(closed_ids);
        close_cb = callbacks_.on_close_surface;
      }
    }
  }
  emit_lifecycle(surface_id, kind);
  if (hibernated) {
    if (hibernate_cb) dispatch_ui_sync([cb = std::move(hibernate_cb), surface_id] { cb(surface_id); });
    emit_state_changed(surface_id, nv::hybrid::SceneState::Hibernated);
    emit_lifecycle(surface_id, nv::hybrid::SurfaceLifecycleKind::Hibernated);
  } else {
    for (uint32_t cid : closed_ids) {
      if (close_cb) dispatch_ui_sync([cb = close_cb, cid] { cb(cid); });
      emit_lifecycle(cid, nv::hybrid::SurfaceLifecycleKind::Closed);
    }
  }
}

inline std::optional<nv::hybrid::ScreenRect> AppSceneHostBase::reposition_intrinsic_flyout(
    uint32_t surface_id, float measured_w, float measured_h) {
  if (!std::isfinite(measured_w) || !std::isfinite(measured_h) || measured_w <= 0.0f || measured_h <= 0.0f) {
    return std::nullopt;
  }
  const auto displays = listDisplays(NvSurfaceToken{0u, 0u});
  nv::hybrid::ScreenRect placed{};
  float scale = 1.0f;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surface_id);
    if (it == surfaces_.end()) return std::nullopt;
    const nv::hybrid::ScreenRect ref =
        it->second.last_anchor.has_value() ? it->second.last_anchor->rect : it->second.bounds;
    const auto [work, disp_scale] = resolve_display_for_point(
        displays, ref.x + ref.width * 0.5f, ref.y + ref.height * 0.5f);
    scale = disp_scale;
    if (it->second.role == nv::hybrid::SurfaceRole::AnchoredFlyout &&
        it->second.last_anchor.has_value()) {
      const auto res = nv::host::compute_flyout_rect(
          detail::to_wm_rect(it->second.last_anchor->rect), measured_w, measured_h, work,
          static_cast<uint8_t>(it->second.preferred_edge), it->second.last_anchor->bar_edge,
          static_cast<float>(nv_app_scene_flyout_anchor_gap_px()),
          static_cast<float>(nv_app_scene_flyout_screen_margin_px()));
      placed = detail::from_wm_rect(res.rect);
    } else {
      const float max_x = std::max(work.x, work.x + work.width - measured_w);
      const float max_y = std::max(work.y, work.y + work.height - measured_h);
      placed = nv::hybrid::ScreenRect{
          std::clamp(it->second.bounds.x, work.x, max_x),
          std::clamp(it->second.bounds.y, work.y, max_y),
          measured_w,
          measured_h,
      };
    }
    if (wm().set_bounds(surface_id, detail::to_wm_rect(placed), scale) == NV_WM_OK) {
      wm().drain_discard();
    }
    it->second.bounds = placed;
    it->second.scale_factor = scale;
  }
  emit_bounds_changed(nv::hybrid::SurfaceBoundsUpdate{
      surface_id, placed.x, placed.y, placed.width, placed.height, scale});
  return placed;
}

inline std::optional<uint32_t> AppSceneHostBase::toggleSurface(
    NvSurfaceToken, const nv::hybrid::SurfaceOpenSpec& spec) {
  detail::validate_open_spec(spec);
  std::optional<ResolvedAnchor> pre_anchor;
  if (spec.role == nv::hybrid::SurfaceRole::AnchoredFlyout &&
      spec.anchorKind == nv::hybrid::FlyoutAnchorKind::StatusItem) {
    pre_anchor = resolve_status_item_anchor_unlocked(spec.anchorId);
  }
  uint32_t existing_to_hide = 0u;
  bool force_close = false;
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (spec.role == nv::hybrid::SurfaceRole::AnchoredFlyout &&
        spec.anchorKind == nv::hybrid::FlyoutAnchorKind::StatusItem) {
      const std::optional<nv::hybrid::ScreenRect> rect =
          pre_anchor.has_value() ? std::optional<nv::hybrid::ScreenRect>(pre_anchor->rect) : spec.anchorRect;
      std::optional<std::pair<float, float>> pt;
      if (rect.has_value()) {
        pt = std::make_pair(rect->x + rect->width * 0.5f, rect->y + rect->height * 0.5f);
      }
      const uint64_t now_ns =
          clock_override_ns_.has_value() ? *clock_override_ns_ : (nv::host::steady_now_us() * 1000u);
      if (debounce().should_suppress_reopen(now_ns, pt, true)) {
        return std::nullopt;
      }
    }
    if (auto sit = singletons_.find(spec.surfaceKey); sit != singletons_.end()) {
      auto it = surfaces_.find(sit->second);
      if (it != surfaces_.end() && it->second.state != nv::hybrid::SceneState::Hibernated) {
        existing_to_hide = sit->second;
        force_close = !it->second.hibernate_on_dismiss;
      }
    }
  }
  if (existing_to_hide != 0u) {
    closeSurface(NvSurfaceToken{0u, 0u}, existing_to_hide, force_close);
    return std::nullopt;
  }
  nv::hybrid::SurfaceOpenSpec singleton_spec = spec;
  singleton_spec.singleton = true;
  return open_or_reuse_surface(singleton_spec, pre_anchor);
}

inline void AppSceneHostBase::closeSurface(NvSurfaceToken, uint32_t surface_id, bool force) {
  detail::validate_surface_id(surface_id);
  std::function<void(uint32_t)> hibernate_cb;
  std::function<void(uint32_t)> close_cb;
  bool did_hibernate = false;
  bool emitted_close_req = false;
  std::vector<uint32_t> closed_ids;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surface_id);
    if (it == surfaces_.end()) {
      throw nv::host::DirectError(NV_MOD_NOT_FOUND, "surface not found");
    }
    if (!force && it->second.hibernate_on_dismiss) {
      if (it->second.state == nv::hybrid::SceneState::Hibernated) return;
      const int32_t rc = wm().set_scene_state(surface_id, static_cast<uint8_t>(nv::hybrid::SceneState::Hibernated));
      wm().drain_discard();
      if (rc != NV_WM_OK) throw nv::host::DirectError(detail::map_wm_status(rc), "set_scene_state failed");
      it->second.state = nv::hybrid::SceneState::Hibernated;
      did_hibernate = true;
      hibernate_cb = callbacks_.on_hibernate_surface;
    } else if (!force) {
      const int32_t rc = wm().request_close(surface_id, emitted_close_req);
      wm().drain_discard();
      if (rc != NV_WM_OK) throw nv::host::DirectError(detail::map_wm_status(rc), "request_close failed");
    } else {
      const int32_t rc = wm().close_window(surface_id, closed_ids);
      wm().drain_discard();
      if (rc != NV_WM_OK) throw nv::host::DirectError(detail::map_wm_status(rc), "close_window failed");
      erase_closed_locked(closed_ids);
      close_cb = callbacks_.on_close_surface;
    }
  }
  if (did_hibernate) {
    if (hibernate_cb) dispatch_ui_sync([cb = std::move(hibernate_cb), surface_id] { cb(surface_id); });
    emit_state_changed(surface_id, nv::hybrid::SceneState::Hibernated);
    emit_lifecycle(surface_id, nv::hybrid::SurfaceLifecycleKind::Hibernated);
    return;
  }
  if (emitted_close_req) {
    emit_lifecycle(surface_id, nv::hybrid::SurfaceLifecycleKind::CloseRequested);
    return;
  }
  for (uint32_t cid : closed_ids) {
    if (close_cb) dispatch_ui_sync([cb = close_cb, cid] { cb(cid); });
    emit_lifecycle(cid, nv::hybrid::SurfaceLifecycleKind::Closed);
  }
}

inline void AppSceneHostBase::setSurfaceState(
    NvSurfaceToken, uint32_t surface_id, nv::hybrid::SceneState state) {
  detail::validate_surface_id(surface_id);
  std::function<void(uint32_t, nv::hybrid::SceneState)> state_cb;
  std::function<void(uint32_t)> hibernate_cb;
  std::function<void(uint32_t, const nv::hybrid::ScreenRect&)> show_cb;
  nv::hybrid::ScreenRect cur_bounds{};
  bool changed = false;
  bool was_hibernated = false;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surface_id);
    if (it == surfaces_.end()) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "surface not found");
    changed = (it->second.state != state);
    was_hibernated = (it->second.state == nv::hybrid::SceneState::Hibernated);
    const int32_t rc = wm().set_scene_state(surface_id, static_cast<uint8_t>(state));
    wm().drain_discard();
    if (rc != NV_WM_OK) throw nv::host::DirectError(detail::map_wm_status(rc), "set_scene_state failed");
    it->second.state = state;
    cur_bounds = it->second.bounds;
    state_cb = callbacks_.on_set_state;
    hibernate_cb = callbacks_.on_hibernate_surface;
    show_cb = callbacks_.on_show_surface;
  }
  if (!changed) return;
  if (state == nv::hybrid::SceneState::Hibernated && hibernate_cb) {
    dispatch_ui_sync([cb = std::move(hibernate_cb), surface_id] { cb(surface_id); });
  } else if (was_hibernated && state != nv::hybrid::SceneState::Hibernated && show_cb) {
    dispatch_ui_sync([cb = std::move(show_cb), surface_id, cur_bounds] { cb(surface_id, cur_bounds); });
  } else if (state_cb) {
    dispatch_ui_sync([cb = std::move(state_cb), surface_id, state] { cb(surface_id, state); });
  }
  emit_state_changed(surface_id, state);
}

inline void AppSceneHostBase::reanchorFlyout(
    NvSurfaceToken surface, const nv::hybrid::FlyoutReanchorSpec& spec) {
  detail::validate_reanchor_spec(spec);
  const auto displays = listDisplays(surface);
  std::optional<ResolvedAnchor> pre_anchor;
  if (spec.anchorKind == nv::hybrid::FlyoutAnchorKind::StatusItem) {
    pre_anchor = resolve_status_item_anchor_unlocked(spec.anchorId);
  }
  nv::hybrid::ScreenRect placed{};
  float scale = 1.0f;
  std::function<void(uint32_t, const nv::hybrid::ScreenRect&)> bounds_cb;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(spec.surfaceId);
    if (it == surfaces_.end()) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "surface not found");
    if (it->second.role != nv::hybrid::SurfaceRole::AnchoredFlyout) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface is not an AnchoredFlyout");
    }
    std::optional<ResolvedAnchor> resolved_anchor;
    const auto computed = compute_anchored_bounds_locked(
        spec.anchorKind, spec.anchorId, spec.anchorRect, pre_anchor, spec.preferredEdge,
        it->second.bounds.width, it->second.bounds.height, displays, &resolved_anchor);
    placed = computed.first;
    scale = computed.second;
    const int32_t rc = wm().set_bounds(spec.surfaceId, detail::to_wm_rect(placed), scale);
    wm().drain_discard();
    if (rc != NV_WM_OK) throw nv::host::DirectError(detail::map_wm_status(rc), "set_bounds failed");
    it->second.bounds = placed;
    it->second.scale_factor = scale;
    it->second.anchor_kind = spec.anchorKind;
    it->second.anchor_ref = spec.anchorId;
    it->second.preferred_edge = spec.preferredEdge;
    it->second.last_anchor = resolved_anchor;
    bounds_cb = callbacks_.on_set_bounds;
  }
  if (bounds_cb) dispatch_ui_sync([cb = std::move(bounds_cb), sid = spec.surfaceId, placed] { cb(sid, placed); });
  emit_bounds_changed(nv::hybrid::SurfaceBoundsUpdate{
      spec.surfaceId, placed.x, placed.y, placed.width, placed.height, scale});
}

inline std::pair<nv::hybrid::ScreenRect, float> AppSceneHostBase::compute_anchored_bounds_locked(
    nv::hybrid::FlyoutAnchorKind anchor_kind, uint32_t anchor_id,
    const std::optional<nv::hybrid::ScreenRect>& anchor_rect,
    const std::optional<ResolvedAnchor>& pre_status_anchor, nv::hybrid::FlyoutEdge preferred_edge,
    float content_w, float content_h, const std::vector<nv::hybrid::DisplayInfo>& displays,
    std::optional<ResolvedAnchor>* out_anchor) const {
  std::optional<ResolvedAnchor> resolved;
  if (anchor_kind == nv::hybrid::FlyoutAnchorKind::StatusItem) {
    resolved = pre_status_anchor;
    if (!resolved.has_value() && anchor_rect.has_value()) {
      resolved = ResolvedAnchor{*anchor_rect, 0u, false};
    }
  } else if (anchor_kind == nv::hybrid::FlyoutAnchorKind::ScreenRect && anchor_rect.has_value()) {
    resolved = ResolvedAnchor{*anchor_rect, 0u, true};
  } else if (anchor_kind == nv::hybrid::FlyoutAnchorKind::SurfaceRect && anchor_rect.has_value()) {
    nv::hybrid::ScreenRect r = *anchor_rect;
    if (auto pit = surfaces_.find(anchor_id); pit != surfaces_.end()) {
      r.x += pit->second.bounds.x;
      r.y += pit->second.bounds.y;
    }
    resolved = ResolvedAnchor{r, 0u, true};
  }
  if (out_anchor != nullptr) *out_anchor = resolved;
  if (!resolved.has_value()) {
    return {nv::hybrid::ScreenRect{0.0f, 0.0f, content_w, content_h}, 1.0f};
  }
  const auto [work, scale] = resolve_display_for_point(
      displays, resolved->rect.x + resolved->rect.width * 0.5f,
      resolved->rect.y + resolved->rect.height * 0.5f);
  const auto placed = nv::host::compute_flyout_rect(
      detail::to_wm_rect(resolved->rect), content_w, content_h, work,
      static_cast<uint8_t>(preferred_edge), resolved->bar_edge,
      static_cast<float>(nv_app_scene_flyout_anchor_gap_px()),
      static_cast<float>(nv_app_scene_flyout_screen_margin_px()));
  return {detail::from_wm_rect(placed.rect), scale};
}

inline uint32_t AppSceneHostBase::open_or_reuse_surface(
    const nv::hybrid::SurfaceOpenSpec& spec, std::optional<ResolvedAnchor> pre_anchor) {
  const auto displays = (spec.role == nv::hybrid::SurfaceRole::AnchoredFlyout)
                            ? listDisplays(NvSurfaceToken{0u, 0u})
                            : std::vector<nv::hybrid::DisplayInfo>{};
  if (!pre_anchor.has_value() && spec.role == nv::hybrid::SurfaceRole::AnchoredFlyout &&
      spec.anchorKind == nv::hybrid::FlyoutAnchorKind::StatusItem) {
    pre_anchor = resolve_status_item_anchor_unlocked(spec.anchorId);
  }
  uint32_t sid = 0u;
  bool reused = false;
  bool woke_from_hibernation = false;
  bool bounds_changed = false;
  nv::hybrid::ScreenRect resolved_bounds = spec.initialBounds;
  float resolved_scale = 1.0f;
  std::function<void(uint32_t, const nv::hybrid::SurfaceOpenSpec&, const nv::hybrid::ScreenRect&)> realize_cb;
  std::function<void(uint32_t, const nv::hybrid::ScreenRect&)> show_cb;
  std::function<void(uint32_t, const nv::hybrid::ScreenRect&)> bounds_cb;
  std::function<void(uint32_t)> focus_cb;

  {
    std::lock_guard<std::mutex> lock(mu_);
    std::optional<ResolvedAnchor> resolved_anchor;
    const uint32_t anchor_ref =
        spec.anchorKind == nv::hybrid::FlyoutAnchorKind::SurfaceRect ? spec.parentSurfaceId : spec.anchorId;
    if (spec.role == nv::hybrid::SurfaceRole::AnchoredFlyout) {
      const auto computed = compute_anchored_bounds_locked(
          spec.anchorKind, anchor_ref, spec.anchorRect, pre_anchor, spec.preferredEdge,
          spec.initialBounds.width, spec.initialBounds.height, displays, &resolved_anchor);
      resolved_bounds = computed.first;
      resolved_scale = computed.second;
    }
    if (spec.singleton) {
      if (auto sit = singletons_.find(spec.surfaceKey); sit != singletons_.end()) {
        if (auto it = surfaces_.find(sit->second); it != surfaces_.end()) {
          sid = sit->second;
          reused = true;
          if (it->second.state == nv::hybrid::SceneState::Hibernated) {
            const int32_t s_rc = wm().set_scene_state(sid, static_cast<uint8_t>(nv::hybrid::SceneState::Normal));
            wm().drain_discard();
            if (s_rc != NV_WM_OK) throw nv::host::DirectError(detail::map_wm_status(s_rc), "wake failed");
            it->second.state = nv::hybrid::SceneState::Normal;
            woke_from_hibernation = true;
          }
          if (spec.role == nv::hybrid::SurfaceRole::AnchoredFlyout) {
            bounds_changed = !detail::rects_equal(it->second.bounds, resolved_bounds) ||
                             std::abs(it->second.scale_factor - resolved_scale) > 0.001f;
            (void)wm().set_bounds(sid, detail::to_wm_rect(resolved_bounds), resolved_scale);
            wm().drain_discard();
            it->second.bounds = resolved_bounds;
            it->second.scale_factor = resolved_scale;
            it->second.anchor_kind = spec.anchorKind;
            it->second.anchor_ref = anchor_ref;
            it->second.preferred_edge = spec.preferredEdge;
            it->second.last_anchor = resolved_anchor;
          }
          const int32_t f_rc = wm().focus_window(sid);
          wm().drain_discard();
          if (f_rc != NV_WM_OK) throw nv::host::DirectError(detail::map_wm_status(f_rc), "focus failed");
          show_cb = callbacks_.on_show_surface;
          bounds_cb = callbacks_.on_set_bounds;
          focus_cb = callbacks_.on_focus_surface;
        }
      }
    }
    if (!reused) {
      while (surfaces_.contains(next_surface_id_) || next_surface_id_ == 0u) ++next_surface_id_;
      sid = next_surface_id_++;
      const NvWmOpenDesc desc = detail::to_wm_open_desc(spec, resolved_bounds);
      const int32_t rc = wm().open_window(sid, desc, spec.title);
      wm().drain_discard();
      if (rc != NV_WM_OK) throw nv::host::DirectError(detail::map_wm_status(rc), "open_window failed");
      SurfaceRecord rec{};
      rec.key = spec.surfaceKey;
      rec.singleton = spec.singleton;
      rec.hibernate_on_dismiss = spec.hibernateOnDismiss;
      rec.close_veto = true;
      rec.role = spec.role;
      rec.bounds = resolved_bounds;
      rec.scale_factor = resolved_scale;
      rec.state = nv::hybrid::SceneState::Normal;
      rec.anchor_kind = spec.anchorKind;
      rec.anchor_ref = anchor_ref;
      rec.preferred_edge = spec.preferredEdge;
      rec.last_anchor = resolved_anchor;
      if (spec.singleton) singletons_[spec.surfaceKey] = sid;
      surfaces_.emplace(sid, std::move(rec));
      realize_cb = callbacks_.on_realize_surface;
    }
  }

  if (reused) {
    if (woke_from_hibernation) {
      if (show_cb) dispatch_ui_sync([cb = std::move(show_cb), sid, resolved_bounds] { cb(sid, resolved_bounds); });
      emit_state_changed(sid, nv::hybrid::SceneState::Normal);
      emit_lifecycle(sid, nv::hybrid::SurfaceLifecycleKind::Shown);
      if (bounds_changed) {
        emit_bounds_changed(nv::hybrid::SurfaceBoundsUpdate{
            sid, resolved_bounds.x, resolved_bounds.y, resolved_bounds.width,
            resolved_bounds.height, resolved_scale});
      }
    } else if (bounds_changed) {
      if (bounds_cb) dispatch_ui_sync([cb = std::move(bounds_cb), sid, resolved_bounds] { cb(sid, resolved_bounds); });
      emit_bounds_changed(nv::hybrid::SurfaceBoundsUpdate{
          sid, resolved_bounds.x, resolved_bounds.y, resolved_bounds.width,
          resolved_bounds.height, resolved_scale});
    }
    if (focus_cb) dispatch_ui_sync([cb = std::move(focus_cb), sid] { cb(sid); });
    emit_lifecycle(sid, nv::hybrid::SurfaceLifecycleKind::Focused);
    return sid;
  }

  if (realize_cb) {
    dispatch_ui_sync([cb = std::move(realize_cb), sid, spec, resolved_bounds] {
      cb(sid, spec, resolved_bounds);
    });
  }
  emit_lifecycle(sid, nv::hybrid::SurfaceLifecycleKind::Opened);
  return sid;
}

}  // namespace nv::app_scene
