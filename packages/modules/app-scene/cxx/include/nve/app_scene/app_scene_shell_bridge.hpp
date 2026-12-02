// Shared AppScene <-> host shell bridge: single-source `SurfaceOpenSpec` -> window attributes,
// `NveWmOpenDesc` construction, dry-run `measure_surface` flyout auto-sizing, primary work-area
// lookup, and `SceneHostCallbacks` wiring consumed by `windows-shell`, `gtk-shell`, and `qt-shell`.
#pragma once

#include "app_scene_common.hpp"

#include <nve/host/demo_counter_app.hpp>
#include <nve/host/launch_options.hpp>
#include <nve/host/runtime_session.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <functional>
#include <iostream>
#include <optional>
#include <span>
#include <string_view>
#include <utility>

namespace nve::app_scene {

/// Shared flyout/panel/material attributes extracted from `SurfaceOpenSpec` once for every shell.
struct SurfaceShellParams {
  uint32_t surface_id = 0u;
  std::string title;
  int x = 0;
  int y = 0;
  int width = 1;
  int height = 1;
  uint32_t parent_surface_id = 0u;
  bool modal = false;
  bool always_on_top = false;
  bool cascade_close = false;
  bool borderless_flyout = false;
  bool tool_window = false;
  bool transient_dismiss = false;
  bool hibernate_on_dismiss = false;
  bool intrinsic_sizing = false;
  uint8_t material = 0u;
  uint8_t preferred_edge = 0u;
  float min_width = 0.0f;
  float min_height = 0.0f;
  float max_width = 0.0f;
  float max_height = 0.0f;
  std::optional<NveWmRect> anchor_rect{};
};

/// Translates any host `*WindowSpec` (with standard fields) into `NveWmOpenDesc`.
template <class Spec>
[[nodiscard]] inline NveWmOpenDesc build_wm_open_desc(
    const Spec& s,
    bool is_first_primary,
    bool floating_panel = false,
    bool always_on_top = false,
    uint8_t material = 0u,
    uint8_t preferred_edge = 0u) noexcept {
  NveWmOpenDesc d{};
  d.parent_surface_id = s.parent_surface_id;
  d.modal = s.modal ? 1u : 0u;
  d.always_on_top = always_on_top ? 1u : 0u;
  d.bounds = NveWmRect{static_cast<float>(s.x), static_cast<float>(s.y),
                       static_cast<float>(s.width), static_cast<float>(s.height)};
  d.material = material;
  d.dismiss = s.transient_dismiss ? 1u : 0u;
  d.sizing = s.intrinsic_sizing ? 2u : 1u;
  if (s.min_width > 0.0f && s.min_height > 0.0f) {
    d.has_min_size = 1u;
    d.min_width = s.min_width;
    d.min_height = s.min_height;
  }
  if (s.max_width > 0.0f && s.max_height > 0.0f) {
    d.has_max_size = 1u;
    d.max_width = s.max_width;
    d.max_height = s.max_height;
  }
  if (s.borderless_flyout) {
    d.presentation_kind = NVE_WM_PRES_ANCHORED_FLYOUT;
    d.anchor_kind = NVE_WM_ANCHOR_SCREEN_RECT;
    d.preferred_edge = preferred_edge;
    d.chrome = 1u;
    d.anchor_rect = s.anchor_rect.value_or(d.bounds);
    d.has_anchor_rect = 1u;
  } else if (s.modal) {
    d.presentation_kind = NVE_WM_PRES_SECONDARY;
  } else if ((s.parent_surface_id != 0u && s.cascade_close) || floating_panel) {
    d.presentation_kind = NVE_WM_PRES_FLOATING_PANEL;
  } else if (s.parent_surface_id == 0u && is_first_primary) {
    d.presentation_kind = NVE_WM_PRES_PRIMARY;
  } else {
    d.presentation_kind = NVE_WM_PRES_SECONDARY;
  }
  return d;
}

/// Measures a surface's intrinsic ideal size via `NVE_IFACE_LAYOUT` (`measure_surface`) and clamps
/// to `[min, max]` and `work_area` (falling back to `fallback_w`/`fallback_h`).
template <class SessionLike, class Spec>
[[nodiscard]] inline std::pair<int, int> measure_intrinsic_flyout_px(
    SessionLike& session,
    const Spec& spec,
    NveWmRect work_area) noexcept {
  const float fb_w = static_cast<float>(spec.width);
  const float fb_h = static_cast<float>(spec.height);
  const float avail_w = (std::isfinite(work_area.width) && work_area.width > 0.0f) ? work_area.width : fb_w;
  const float avail_h = (std::isfinite(work_area.height) && work_area.height > 0.0f) ? work_area.height : fb_h;
  const float hi_w = (std::isfinite(spec.max_width) && spec.max_width > 0.0f) ? std::min(spec.max_width, avail_w) : avail_w;
  const float hi_h = (std::isfinite(spec.max_height) && spec.max_height > 0.0f) ? std::min(spec.max_height, avail_h) : avail_h;
  const float lo_w = (std::isfinite(spec.min_width) && spec.min_width > 0.0f) ? std::min(spec.min_width, hi_w) : 1.0f;
  const float lo_h = (std::isfinite(spec.min_height) && spec.min_height > 0.0f) ? std::min(spec.min_height, hi_h) : 1.0f;

  NveSizeConstraints c{lo_w, hi_w, lo_h, hi_h};
  NveSurfaceMeasure m{};
  float w = fb_w;
  float h = fb_h;
  if (session.measure_surface(c, NVE_MEASURE_FLAG_DRY_RUN | NVE_MEASURE_FLAG_IDEAL, &m) == NVE_RUNTIME_OK) {
    if (std::isfinite(m.width) && m.width > 0.0f) w = m.width;
    if (std::isfinite(m.height) && m.height > 0.0f) h = m.height;
  }
  return {std::max(1, static_cast<int>(std::lround(std::clamp(w, lo_w, hi_w)))),
          std::max(1, static_cast<int>(std::lround(std::clamp(h, lo_h, hi_h))))};
}

/// Converts a `SurfaceOpenSpec` + resolved `ScreenRect` into normalized `SurfaceShellParams`.
[[nodiscard]] inline SurfaceShellParams to_shell_params(
    uint32_t sid,
    const nve::hybrid::SurfaceOpenSpec& spec,
    const nve::hybrid::ScreenRect& bounds,
    std::string_view default_title) {
  SurfaceShellParams p{};
  p.surface_id = sid;
  p.title = spec.title.empty() ? std::string(default_title) : spec.title;
  p.x = static_cast<int>(std::lround(bounds.x));
  p.y = static_cast<int>(std::lround(bounds.y));
  p.width = std::max(1, static_cast<int>(std::lround(bounds.width)));
  p.height = std::max(1, static_cast<int>(std::lround(bounds.height)));
  p.parent_surface_id = spec.parentSurfaceId;
  p.modal = (spec.flags & (1u << 4u)) != 0u || spec.role == nve::hybrid::SurfaceRole::Sheet;
  p.always_on_top = (spec.flags & (1u << 3u)) != 0u ||
                    spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout ||
                    spec.role == nve::hybrid::SurfaceRole::PictureInPicture;
  p.cascade_close = p.modal || spec.role == nve::hybrid::SurfaceRole::FloatingPanel;
  p.borderless_flyout = spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout;
  p.tool_window = p.borderless_flyout || spec.role == nve::hybrid::SurfaceRole::FloatingPanel ||
                  spec.role == nve::hybrid::SurfaceRole::PictureInPicture;
  p.transient_dismiss = spec.dismiss == nve::hybrid::DismissPolicy::Transient;
  p.hibernate_on_dismiss = spec.hibernateOnDismiss;
  p.intrinsic_sizing = spec.sizing == nve::hybrid::FlyoutSizing::Intrinsic;
  p.material = static_cast<uint8_t>(spec.material);
  p.preferred_edge = static_cast<uint8_t>(spec.preferredEdge);
  if (spec.minSize.has_value()) {
    p.min_width = spec.minSize->width;
    p.min_height = spec.minSize->height;
  }
  if (spec.maxSize.has_value()) {
    p.max_width = spec.maxSize->width;
    p.max_height = spec.maxSize->height;
  }
  if (spec.anchorRect.has_value()) {
    p.anchor_rect = NveWmRect{spec.anchorRect->x, spec.anchorRect->y,
                              spec.anchorRect->width, spec.anchorRect->height};
  }
  return p;
}

/// Resolves the primary display's work area from `app_scene.listDisplays()`.
[[nodiscard]] inline NveWmRect primary_work_area(AppSceneHostBase& app_scene) {
  const auto displays = app_scene.listDisplays(NveSurfaceToken{0u, 0u});
  for (const auto& d : displays) {
    if (d.isPrimary) return NveWmRect{d.workX, d.workY, d.workWidth, d.workHeight};
  }
  if (!displays.empty()) {
    const auto& d = displays.front();
    return NveWmRect{d.workX, d.workY, d.workWidth, d.workHeight};
  }
  return NveWmRect{0.0f, 0.0f, 1920.0f, 1040.0f};
}

/// Registers Surface 1 (`controller` when Accessory/Adaptive, `main` when Standard) in `app_scene`.
inline void register_root_surface(
    AppSceneHostBase& app_scene,
    uint8_t presence,
    int width,
    int height,
    std::string_view title) {
  NveWmOpenDesc desc{};
  const bool headless = (presence == 2u || presence == 3u);
  desc.presentation_kind = headless ? NVE_WM_PRES_HEADLESS : NVE_WM_PRES_PRIMARY;
  if (!headless) {
    desc.bounds = NveWmRect{0.0f, 0.0f, static_cast<float>(width), static_cast<float>(height)};
  }
  (void)app_scene.register_existing_surface(
      1u, headless ? "controller" : "main", desc, headless ? "controller" : title, true, false);
}

/// Thin per-shell realization adapter passed into `wire_shell_app_scene(...)`.
struct ShellBridgeHooks {
  std::function<void(uint8_t presence)> set_presence;
  std::function<void()> quit;
  std::function<void(const SurfaceShellParams&, const nve::hybrid::SurfaceOpenSpec&, NveWmRect work_area)> realize;
  std::function<void(uint32_t sid, NveWmRect bounds, NveWmRect work_area)> show;
  std::function<void(uint32_t sid)> hibernate;
  std::function<void(uint32_t sid)> close;
  std::function<void(uint32_t sid)> focus;
  std::function<void(uint32_t sid, std::string_view title)> set_title;
  std::function<void(uint32_t sid, int x, int y, int w, int h)> set_bounds;
};

/// Wires every `SceneHostCallbacks` hook on `app_scene` using `desktop_menu.getTrayAnchorRect`
/// and `hooks`, eliminating repeated per-host callback glue across Windows, GTK4, and Qt 6.
template <class DesktopMenuHost>
inline void wire_shell_app_scene(
    AppSceneHostBase& app_scene,
    DesktopMenuHost& desktop_menu,
    std::string_view default_title,
    ShellBridgeHooks hooks) {
  SceneHostCallbacks cbs{};
  cbs.on_presence_changed = [fn = std::move(hooks.set_presence)](nve::hybrid::AppPresence p) {
    if (fn) fn(static_cast<uint8_t>(p));
  };
  cbs.on_quit_requested = std::move(hooks.quit);
  cbs.resolve_status_item_anchor = [&desktop_menu](uint32_t tray_id) -> std::optional<ResolvedAnchor> {
    const auto r = desktop_menu.getTrayAnchorRect(NveSurfaceToken{0u, 0u}, tray_id);
    if (!r.has_value()) return std::nullopt;
    return ResolvedAnchor{
        nve::hybrid::ScreenRect{r->x, r->y, r->width, r->height},
        static_cast<uint8_t>(r->barEdge),
        r->isExact,
    };
  };
  std::string title_copy(default_title);
  cbs.on_realize_surface = [&app_scene, fn = std::move(hooks.realize), title_copy = std::move(title_copy)](
                               uint32_t sid, const nve::hybrid::SurfaceOpenSpec& spec,
                               const nve::hybrid::ScreenRect& bounds) {
    if (!fn) return;
    fn(to_shell_params(sid, spec, bounds, title_copy), spec, primary_work_area(app_scene));
  };
  cbs.on_show_surface = [&app_scene, fn = std::move(hooks.show)](
                            uint32_t sid, const nve::hybrid::ScreenRect& b) {
    if (fn) fn(sid, NveWmRect{b.x, b.y, b.width, b.height}, primary_work_area(app_scene));
  };
  cbs.on_hibernate_surface = std::move(hooks.hibernate);
  cbs.on_close_surface = std::move(hooks.close);
  cbs.on_focus_surface = std::move(hooks.focus);
  cbs.on_set_title = std::move(hooks.set_title);
  cbs.on_set_bounds = [fn = std::move(hooks.set_bounds)](uint32_t sid, const nve::hybrid::ScreenRect& b) {
    if (fn) {
      fn(sid, static_cast<int>(std::lround(b.x)), static_cast<int>(std::lround(b.y)),
         std::max(1, static_cast<int>(std::lround(b.width))),
         std::max(1, static_cast<int>(std::lround(b.height))));
    }
  };
  app_scene.set_callbacks(std::move(cbs));
}

/// Loads the shared `AppModule` (or built-in demo) when not pairing.
[[nodiscard]] inline std::optional<nve::host::AppModule> load_launch_module(
    const NveRuntimeApi* api,
    const nve::host::LaunchOptions& o,
    std::string_view tag) {
  if (!o.pair_uri.empty()) return std::nullopt;
  if (!o.dylib_path.empty()) {
    if (auto mod = nve::host::AppModule::load(api, o.dylib_path); mod.has_value() && mod->valid()) {
      return mod;
    }
    std::cerr << "[" << tag << "] loading '" << o.dylib_path << "' failed\n";
    return std::nullopt;
  }
  return nve::host::AppModule::from_interface(api, &nve::host::demo::CounterApp::get_interface);
}

/// Attaches the requested app source (paired, shared `AppModule`, dylib, or built-in demo) to `host`.
template <class HostLike>
inline bool attach_launch_app(
    HostLike& host,
    const nve::host::LaunchOptions& o,
    const std::optional<nve::host::AppModule>& shared_mod,
    std::string_view tag,
    std::string_view surface_key = {},
    std::span<const uint8_t> props = {}) {
  if (!o.pair_uri.empty()) {
    std::string error;
    if (host.connect_paired(o.pair_uri, o.pair_token, &error)) return true;
    std::cerr << "[" << tag << "] pairing with '" << o.pair_uri << "' failed: " << error << "\n";
    return false;
  }
  if (shared_mod.has_value() && shared_mod->valid()) {
    nve::host::ModuleError code = nve::host::ModuleError::None;
    std::string error;
    if (host.attach_shared_module(shared_mod->handle(), surface_key, props, &code, &error)) return true;
    std::cerr << "[" << tag << "] attaching shared module failed (" << static_cast<int>(code)
              << "): " << error << "\n";
    return false;
  }
  if (!o.dylib_path.empty()) {
    nve::host::ModuleError code = nve::host::ModuleError::None;
    std::string error;
    if (host.load_dylib(o.dylib_path, &code, &error)) return true;
    std::cerr << "[" << tag << "] loading '" << o.dylib_path << "' failed (" << static_cast<int>(code)
              << "): " << error << "\n";
    return false;
  }
  return host.attach_interface(&nve::host::demo::CounterApp::get_interface);
}

/// Runs post-load state clear/restore on `host` according to `LaunchOptions`.
template <class HostLike>
inline void apply_launch_state(
    HostLike& host,
    nve::host::LaunchOptions& o,
    bool loaded,
    std::string_view tag) {
  switch (nve::host::state_action_after_load(o, loaded)) {
    case nve::host::StateAction::Clear:
      if (!host.clear_state(o.state_path)) {
        std::cerr << "[" << tag << "] clearing " << o.state_path << " failed: " << host.last_error() << "\n";
      }
      break;
    case nve::host::StateAction::Restore:
      if (host.restore_state(o.state_path, o.schema_version)) {
        std::cerr << "[" << tag << "] restored app state from " << o.state_path << "\n";
      }
      break;
    case nve::host::StateAction::None: break;
  }
}

/// Copies normalized `SurfaceShellParams` into a host window spec struct.
template <class HostSpec, class TitleConv>
inline HostSpec convert_shell_params(const SurfaceShellParams& p, TitleConv&& conv_title) {
  HostSpec s{};
  s.surface_id = p.surface_id;
  s.title = conv_title(p.title);
  s.x = p.x;
  s.y = p.y;
  s.width = p.width;
  s.height = p.height;
  s.parent_surface_id = p.parent_surface_id;
  s.modal = p.modal;
  s.cascade_close = p.cascade_close;
  s.borderless_flyout = p.borderless_flyout;
  s.transient_dismiss = p.transient_dismiss;
  s.hibernate_on_dismiss = p.hibernate_on_dismiss;
  s.intrinsic_sizing = p.intrinsic_sizing;
  s.min_width = p.min_width;
  s.min_height = p.min_height;
  s.max_width = p.max_width;
  s.max_height = p.max_height;
  s.anchor_rect = p.anchor_rect;
  return s;
}

/// Shared transient-flyout deactivation transition (records `ToggleDebounce`, hibernates or closes,
/// and invokes `on_dismissed`).
template <class Map, class HibFn, class CloseFn, class DismissCb>
inline void handle_transient_deactivate(
    Map& entries,
    nve::host::ToggleDebounce& debounce,
    uint32_t sid,
    HibFn&& hibernate_fn,
    CloseFn&& close_fn,
    const DismissCb& on_dismissed) {
  auto it = entries.find(sid);
  if (it == entries.end() || !it->second.spec.transient_dismiss || it->second.hibernated) return;
  debounce.record_dismissal(nve::host::steady_now_us() * 1000u, it->second.spec.anchor_rect);
  const bool hib = it->second.spec.hibernate_on_dismiss;
  if (hib) {
    (void)hibernate_fn(sid);
  } else {
    (void)close_fn(sid);
  }
  if (on_dismissed) on_dismissed(sid);
}

/// Shared hibernation transition on a `WindowManagerHost` entry map.
template <class Map, class NativeHideFn>
inline bool hibernate_managed_entry(
    nve::host::WindowManagerHost& wm,
    Map& entries,
    uint32_t sid,
    NativeHideFn&& native_hide) {
  auto it = entries.find(sid);
  if (it == entries.end() || it->second.headless_controller) return false;
  if (it->second.hibernated) return true;
  if (wm.set_scene_state(sid, 4u /* Hibernated */) != NVE_WM_OK) return false;
  it->second.hibernated = true;
  native_hide(it->second);
  return true;
}

/// Shared wake/show transition on a `WindowManagerHost` entry map.
template <class Map, class ApplyBoundsFn, class NativeShowFn>
inline bool show_managed_entry(
    nve::host::WindowManagerHost& wm,
    Map& entries,
    uint32_t sid,
    std::optional<NveWmRect> bounds,
    ApplyBoundsFn&& apply_bounds,
    NativeShowFn&& native_show) {
  auto it = entries.find(sid);
  if (it == entries.end() || it->second.headless_controller) return false;
  if (bounds.has_value()) apply_bounds(*bounds);
  if (it->second.hibernated) {
    (void)wm.set_scene_state(sid, 0u /* Normal */);
    it->second.hibernated = false;
  }
  native_show(it->second);
  return true;
}

/// Wires `app_scene` + `desktop_menu` + a host WindowManager with standard `show`/`hibernate`/
/// `close`/`focus`/`set_title`/`set_bounds`/`set_presence` + `on_flyout_dismissed`/`on_window_closed`
/// callbacks, leaving only the host-specific `realize` and `quit` hooks in each shell's `main.cpp`.
template <class DesktopMenuHost, class RealizeFn, class QuitFn, class ShowFn, class HibFn,
          class CloseFn, class FocusFn, class TitleFn, class BoundsFn, class PresFn,
          class SetDismissFn, class SetClosedFn>
inline void wire_wm_lifecycle(
    AppSceneHostBase& app_scene,
    DesktopMenuHost& desktop_menu,
    std::string_view default_title,
    PresFn&& set_presence,
    QuitFn&& quit,
    RealizeFn&& realize,
    ShowFn&& show,
    HibFn&& hibernate,
    CloseFn&& close,
    FocusFn&& focus,
    TitleFn&& set_title,
    BoundsFn&& set_bounds,
    SetDismissFn&& bind_dismiss,
    SetClosedFn&& bind_closed) {
  wire_shell_app_scene(
      app_scene, desktop_menu, default_title,
      ShellBridgeHooks{
          std::forward<PresFn>(set_presence),
          std::forward<QuitFn>(quit),
          std::forward<RealizeFn>(realize),
          std::forward<ShowFn>(show),
          std::forward<HibFn>(hibernate),
          std::forward<CloseFn>(close),
          std::forward<FocusFn>(focus),
          std::forward<TitleFn>(set_title),
          std::forward<BoundsFn>(set_bounds),
      });
  bind_dismiss([&app_scene](uint32_t sid) {
    app_scene.notify_flyout_dismissed(sid, nve::hybrid::SurfaceLifecycleKind::DismissedOutside);
  });
  bind_closed([&app_scene](uint32_t sid) { app_scene.notify_surface_closed_external(sid); });
}

/// Shared `show` helper for WindowManagers that expose `show_window`, `spec_for_surface`, and
/// `measure_and_resize_flyout`.
template <class Wm>
inline void show_and_resize_snake_wm(Wm& wm, uint32_t sid, NveWmRect b, NveWmRect work) {
  (void)wm.show_window(sid, b);
  if (const auto* sp = wm.spec_for_surface(sid); sp != nullptr && sp->intrinsic_sizing) {
    (void)wm.measure_and_resize_flyout(sid, work);
  }
}

/// Shared `show` helper for Qt WindowManager (`showWindow`, `specForSurface`, `measureAndResizeFlyout`).
template <class QtWm>
inline void show_and_resize_qt_wm(QtWm& wm, uint32_t sid, NveWmRect b, NveWmRect work) {
  (void)wm.showWindow(sid, b);
  if (const auto* sp = wm.specForSurface(sid); sp != nullptr && sp->intrinsic_sizing) {
    (void)wm.measureAndResizeFlyout(sid, work);
  }
}

/// Wires every standard snake_case WindowManager (`NveWinWindowManager`, `NveGtkWindowManager`)
/// callback into `app_scene` in one call.
template <class DesktopMenuHost, class Wm, class RealizeFn, class QuitFn, class OnCloseFn>
inline void wire_snake_wm_app_scene(
    AppSceneHostBase& app_scene,
    DesktopMenuHost& desktop_menu,
    Wm& wm,
    std::string_view default_title,
    RealizeFn&& realize,
    QuitFn&& quit,
    OnCloseFn&& on_close_cleanup,
    bool pass_xy_to_bounds) {
  wire_wm_lifecycle(
      app_scene, desktop_menu, default_title,
      [&wm](uint8_t p) { wm.set_presence(p); },
      std::forward<QuitFn>(quit),
      std::forward<RealizeFn>(realize),
      [&wm](uint32_t sid, NveWmRect b, NveWmRect work) { show_and_resize_snake_wm(wm, sid, b, work); },
      [&wm](uint32_t sid) { (void)wm.hibernate_window(sid); },
      [&wm, on_close_cleanup](uint32_t sid) { on_close_cleanup(sid); (void)wm.close_window(sid); },
      [&wm](uint32_t sid) { (void)wm.focus_window(sid); },
      [&wm](uint32_t sid, std::string_view t) { (void)wm.set_title(sid, t); },
      [&wm, pass_xy_to_bounds](uint32_t sid, int x, int y, int w, int h) {
        if constexpr (requires { wm.set_bounds(sid, x, y, w, h); }) {
          (void)pass_xy_to_bounds;
          (void)wm.set_bounds(sid, x, y, w, h);
        } else {
          (void)x; (void)y; (void)pass_xy_to_bounds;
          (void)wm.set_bounds(sid, w, h);
        }
      },
      [&wm](auto fn) { wm.set_on_flyout_dismissed_callback(std::move(fn)); },
      [&wm, on_close_cleanup](auto fn) {
        wm.set_on_window_closed_callback([fn = std::move(fn), on_close_cleanup](uint32_t sid) {
          on_close_cleanup(sid);
          fn(sid);
        });
      });
}

/// Wires `NveQtWindowManager` callbacks into `app_scene` in one call.
template <class DesktopMenuHost, class QtWm, class RealizeFn, class QuitFn, class OnCloseFn,
          class TitleConvFn, class RectConvFn>
inline void wire_qt_wm_app_scene(
    AppSceneHostBase& app_scene,
    DesktopMenuHost& desktop_menu,
    QtWm& wm,
    std::string_view default_title,
    RealizeFn&& realize,
    QuitFn&& quit,
    OnCloseFn&& on_close_cleanup,
    TitleConvFn&& conv_title,
    RectConvFn&& conv_rect) {
  wire_wm_lifecycle(
      app_scene, desktop_menu, default_title,
      [&wm](uint8_t p) { wm.setPresence(p); },
      std::forward<QuitFn>(quit),
      std::forward<RealizeFn>(realize),
      [&wm](uint32_t sid, NveWmRect b, NveWmRect work) { show_and_resize_qt_wm(wm, sid, b, work); },
      [&wm](uint32_t sid) { (void)wm.hibernateWindow(sid); },
      [&wm, on_close_cleanup](uint32_t sid) { on_close_cleanup(sid); (void)wm.closeWindow(sid); },
      [&wm](uint32_t sid) { (void)wm.focusWindow(sid); },
      [&wm, conv_title = std::forward<TitleConvFn>(conv_title)](uint32_t sid, std::string_view t) {
        (void)wm.setTitle(sid, conv_title(t));
      },
      [&wm, conv_rect = std::forward<RectConvFn>(conv_rect)](uint32_t sid, int x, int y, int w, int h) {
        (void)wm.setBounds(sid, conv_rect(x, y, w, h));
      },
      [&wm](auto fn) { wm.setOnFlyoutDismissedCallback(std::move(fn)); },
      [&wm, on_close_cleanup](auto fn) {
        wm.setOnWindowClosedCallback([fn = std::move(fn), on_close_cleanup](uint32_t sid) {
          on_close_cleanup(sid);
          fn(sid);
        });
      });
}

}  // namespace nve::app_scene
