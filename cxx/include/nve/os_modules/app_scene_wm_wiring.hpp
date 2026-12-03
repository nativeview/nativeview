// Host-shell wiring connecting `AppSceneHostBase` + `DesktopMenuHost` onto the module-free
// `ManagedWindowManagerBase` backends (`NveWinWindowManager`, `NveGtkWindowManager`,
// `NveQtWindowManager`). Included ONLY by thin shells (`hosts/*`), never by `packages/backends/*`.
#pragma once

#include <nve/app_scene/app_scene_common.hpp>
#include <nve/host/managed_window_ops.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <functional>
#include <optional>
#include <string_view>
#include <utility>

namespace nve::os_modules {

/// Builds `FlyoutPlacementHooks` backed by `app_scene` using the single-source generated
/// `APP_SCENE_POLICY` gap and margin constants.
[[nodiscard]] inline nve::host::FlyoutPlacementHooks make_app_scene_flyout_hooks(
    nve::app_scene::AppSceneHostBase& app_scene) {
  return nve::host::FlyoutPlacementHooks{
      .work_area_for_surface = [&app_scene](uint32_t sid) {
        return app_scene.work_area_for_surface(sid);
      },
      .reposition_intrinsic_flyout = [&app_scene](uint32_t sid, float w, float h)
          -> std::optional<NveWmRect> {
        const auto r = app_scene.reposition_intrinsic_flyout(sid, w, h);
        if (!r.has_value()) return std::nullopt;
        return NveWmRect{r->x, r->y, r->width, r->height};
      },
      .anchor_gap_px = static_cast<float>(nve_app_scene_flyout_anchor_gap_px()),
      .screen_margin_px = static_cast<float>(nve_app_scene_flyout_screen_margin_px()),
  };
}

/// Shared `SceneHostCallbacks` + WM lifecycle wiring for `AppSceneHostBase` + `DesktopMenuHost`.
struct AppSceneWmHooks {
  std::function<void()> quit;
  std::function<void(uint32_t, const nve::hybrid::SurfaceOpenSpec&, const nve::hybrid::ScreenRect&)>
      realize;
  std::function<void(uint32_t, const nve::hybrid::ScreenRect&)> show;
  std::function<void(uint32_t)> hibernate;
  std::function<void(uint32_t)> teardown_surface;
  std::function<void(uint32_t)> focus;
  std::function<void(uint32_t, std::string_view)> set_title;
  std::function<void(uint32_t, int, int, int, int)> set_bounds;
  std::function<void(uint32_t)> detach_menu;
};

template <class DesktopMenuHost, class BindCloseFn, class BindDismissFn, class BindClosedFn>
inline void wire_app_scene_to_wm(
    nve::app_scene::AppSceneHostBase& app_scene, DesktopMenuHost& desktop_menu,
    nve::host::WindowManagerHost& wm, nve::host::ToggleDebounce& debounce,
    AppSceneWmHooks hooks, BindCloseFn&& bind_os_close,
    BindDismissFn&& bind_transient_dismiss, BindClosedFn&& bind_window_closed) {
  app_scene.bind_window_manager(&wm, &debounce);
  nve::app_scene::SceneHostCallbacks cbs{};
  cbs.on_quit_requested = std::move(hooks.quit);
  cbs.resolve_status_item_anchor = [&desktop_menu](uint32_t tray_id)
      -> std::optional<nve::app_scene::ResolvedAnchor> {
    const auto r = desktop_menu.getTrayAnchorRect(NveSurfaceToken{0u, 0u}, tray_id);
    if (!r.has_value()) return std::nullopt;
    return nve::app_scene::ResolvedAnchor{
        nve::hybrid::ScreenRect{r->x, r->y, r->width, r->height},
        static_cast<uint8_t>(r->barEdge),
        r->isExact,
    };
  };
  cbs.on_realize_surface = std::move(hooks.realize);
  cbs.on_show_surface = std::move(hooks.show);
  cbs.on_hibernate_surface = std::move(hooks.hibernate);
  cbs.on_close_surface = [detach = hooks.detach_menu, teardown = std::move(hooks.teardown_surface)](
                             uint32_t sid) {
    if (detach) detach(sid);
    if (teardown) teardown(sid);
  };
  cbs.on_focus_surface = std::move(hooks.focus);
  cbs.on_set_title = std::move(hooks.set_title);
  cbs.on_set_bounds = [fn = std::move(hooks.set_bounds)](uint32_t sid,
                                                         const nve::hybrid::ScreenRect& b) {
    if (fn) {
      fn(sid, static_cast<int>(std::lround(b.x)), static_cast<int>(std::lround(b.y)),
         std::max(1, static_cast<int>(std::lround(b.width))),
         std::max(1, static_cast<int>(std::lround(b.height))));
    }
  };
  app_scene.set_callbacks(std::move(cbs));
  bind_os_close([&app_scene](uint32_t sid) { return app_scene.handle_os_close_request(sid); });
  bind_transient_dismiss([&app_scene](uint32_t sid) {
    app_scene.notify_flyout_dismissed(sid, nve::hybrid::SurfaceLifecycleKind::DismissedOutside);
    return true;
  });
  bind_window_closed([&app_scene, detach = std::move(hooks.detach_menu)](uint32_t sid) {
    if (detach) detach(sid);
    app_scene.notify_surface_closed_external(sid);
  });
}

/// Wires standard snake_case WindowManagers (`NveWinWindowManager`, `NveGtkWindowManager`)
/// to `AppSceneHostBase` + `DesktopMenuHost` in one call.
template <class DesktopMenuHost, class Wm, class QuitFn, class RealizeFn, class DetachFn>
inline void wire_snake_wm_to_app_scene(
    nve::app_scene::AppSceneHostBase& app_scene, DesktopMenuHost& desktop_menu, Wm& wm,
    QuitFn&& quit, RealizeFn&& realize, DetachFn&& detach_menu) {
  wm.set_flyout_placement_hooks(make_app_scene_flyout_hooks(app_scene));
  wire_app_scene_to_wm(
      app_scene, desktop_menu, wm.wm(), wm.toggle_debounce(),
      AppSceneWmHooks{
          .quit = std::forward<QuitFn>(quit),
          .realize = std::forward<RealizeFn>(realize),
          .show = [&wm](uint32_t sid, const nve::hybrid::ScreenRect& b) {
            (void)wm.show_window(sid, NveWmRect{b.x, b.y, b.width, b.height}, false);
            if (const auto* sp = wm.spec_for_surface(sid); sp != nullptr && sp->intrinsic_sizing) {
              (void)wm.measure_and_resize_flyout(sid, NveWmRect{});
            }
          },
          .hibernate = [&wm](uint32_t sid) { (void)wm.hibernate_window(sid, false); },
          .teardown_surface = [&wm](uint32_t sid) { wm.teardown_managed_surface(sid); },
          .focus = [&wm](uint32_t sid) { (void)wm.focus_window(sid, false); },
          .set_title = [&wm](uint32_t sid, std::string_view t) { (void)wm.set_title(sid, t, false); },
          .set_bounds = [&wm](uint32_t sid, int x, int y, int w, int h) {
            (void)wm.set_bounds(sid, x, y, w, h, false);
          },
          .detach_menu = std::forward<DetachFn>(detach_menu),
      },
      [&wm](auto fn) { wm.set_os_close_handler(std::move(fn)); },
      [&wm](auto fn) { wm.set_transient_dismiss_handler(std::move(fn)); },
      [&wm](auto fn) { wm.set_on_window_closed_callback(std::move(fn)); });
}

/// Wires `NveQtWindowManager` (camelCase Qt API) to `AppSceneHostBase` + `DesktopMenuHost`.
template <class DesktopMenuHost, class QtWm, class QuitFn, class RealizeFn, class DetachFn,
          class TitleFn, class RectFn>
inline void wire_qt_wm_to_app_scene(
    nve::app_scene::AppSceneHostBase& app_scene, DesktopMenuHost& desktop_menu, QtWm& wm,
    QuitFn&& quit, RealizeFn&& realize, DetachFn&& detach_menu,
    TitleFn&& make_title, RectFn&& make_rect) {
  wm.setFlyoutPlacementHooks(make_app_scene_flyout_hooks(app_scene));
  wire_app_scene_to_wm(
      app_scene, desktop_menu, wm.rawWm(), wm.toggleDebounce(),
      AppSceneWmHooks{
          .quit = std::forward<QuitFn>(quit),
          .realize = std::forward<RealizeFn>(realize),
          .show = [&wm](uint32_t sid, const nve::hybrid::ScreenRect& b) {
            (void)wm.showWindow(sid, NveWmRect{b.x, b.y, b.width, b.height}, false);
            if (const auto* sp = wm.specForSurface(sid); sp != nullptr && sp->intrinsic_sizing) {
              (void)wm.measureAndResizeFlyout(sid, NveWmRect{});
            }
          },
          .hibernate = [&wm](uint32_t sid) { (void)wm.hibernateWindow(sid, false); },
          .teardown_surface = [&wm](uint32_t sid) { wm.teardownManagedSurface(sid); },
          .focus = [&wm](uint32_t sid) { (void)wm.focusWindow(sid, false); },
          .set_title = [&wm, make_title = std::forward<TitleFn>(make_title)](
                           uint32_t sid, std::string_view t) {
            (void)wm.setTitle(sid, make_title(t), false);
          },
          .set_bounds = [&wm, make_rect = std::forward<RectFn>(make_rect)](
                            uint32_t sid, int x, int y, int w, int h) {
            (void)wm.setBounds(sid, make_rect(x, y, w, h), false);
          },
          .detach_menu = std::forward<DetachFn>(detach_menu),
      },
      [&wm](auto fn) { wm.setOsCloseHandler(std::move(fn)); },
      [&wm](auto fn) { wm.setTransientDismissHandler(std::move(fn)); },
      [&wm](auto fn) { wm.setOnWindowClosedCallback(std::move(fn)); });
}

}  // namespace nve::os_modules
