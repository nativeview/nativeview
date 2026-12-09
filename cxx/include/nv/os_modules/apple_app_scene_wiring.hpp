// Host-shell wiring connecting `AppleAppSceneHost` + `AppleFlyoutWindow` onto the module-free
// `NvMacWindowManager` (`packages/backends/apple`). Included ONLY by thin shells (`hosts/*`),
// never by `packages/backends/*`.
#pragma once

#import <AppKit/AppKit.h>
#import <nv/apple/component_host.h>
#import <nv/apple/window_manager.h>

#include <nv/app_scene/apple/host.hpp>

#include <algorithm>
#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::os_modules {

inline NvWmRect to_wm_rect(const nv::hybrid::ScreenRect &r) noexcept {
  return NvWmRect{r.x, r.y, r.width, r.height};
}

inline nv::hybrid::ScreenRect to_screen_rect(const NvWmRect &r) noexcept {
  return nv::hybrid::ScreenRect{r.x, r.y, r.width, r.height};
}

inline NSWindowStyleMask apple_style_mask_for_spec(const nv::hybrid::SurfaceOpenSpec &spec) noexcept {
  const bool decorated = (spec.flags & (1u << 1u)) != 0u;
  const bool resizable = (spec.flags & (1u << 0u)) != 0u;
  if (!decorated) return NSWindowStyleMaskBorderless;
  NSWindowStyleMask mask = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable;
  if (resizable) mask |= NSWindowStyleMaskResizable;
  if (spec.role == nv::hybrid::SurfaceRole::Primary || spec.role == nv::hybrid::SurfaceRole::Secondary) {
    mask |= NSWindowStyleMaskMiniaturizable;
  }
  return mask;
}

/// Builds a module-free `nv::apple::WindowPolicyBridge` backed by `AppleAppSceneHost`.
inline nv::apple::WindowPolicyBridge make_apple_window_policy_bridge(
    nv::app_scene::AppleAppSceneHost &app_scene) {
  nv::apple::WindowPolicyBridge b;
  b.visible_count = [&app_scene]() { return app_scene.visible_surface_count(); };
  b.focused_surface_id = [&app_scene]() { return app_scene.focused_surface_id(); };
  b.primary_surface_id = [&app_scene]() { return app_scene.primary_surface_id(); };
  b.is_surface_open = [&app_scene](uint32_t sid) { return app_scene.is_surface_open(sid); };
  b.should_exit_on_last_window_closed = [&app_scene]() {
    return app_scene.should_exit_on_last_window_closed();
  };
  b.set_presence = [&app_scene](uint8_t presence) {
    (void)app_scene.window_manager().set_presence(presence);
  };
  b.register_surface = [&app_scene](uint32_t sid, const NvWmOpenDesc &desc, std::string_view title) {
    return app_scene.register_host_surface(sid, desc, title);
  };
  b.active_modal_blocker = [&app_scene](uint32_t sid) { return app_scene.active_modal_blocker(sid); };
  b.on_focused = [&app_scene](uint32_t sid, bool focused, uint32_t *out_blocker) {
    return app_scene.on_os_surface_focused(sid, focused, out_blocker);
  };
  b.request_close = [&app_scene](uint32_t sid) { return app_scene.request_os_close(sid); };
  b.respond_close_request = [&app_scene](uint32_t sid, bool allow) {
    try {
      app_scene.respondCloseRequest(NvSurfaceToken{0u, 0u}, sid, allow);
      return true;
    } catch (...) {
      return false;
    }
  };
  b.on_closed = [&app_scene](uint32_t sid) { return app_scene.on_os_surface_closed(sid); };
  return b;
}

/// Opens an `AppleFlyoutWindow` inside `wm` via `nv::apple::FlyoutAdapter`.
inline NvAppKitSurfaceView *_Nullable open_apple_app_scene_flyout(
    NvMacWindowManager *_Nonnull wm,
    uint32_t surface_id,
    void *_Nullable raw_apple_core,
    const nv::hybrid::SurfaceOpenSpec &spec,
    const nv::hybrid::ScreenRect &bounds,
    void *_Nullable ns_status_item,
    BOOL present) {
  nv::apple::FlyoutSlotParams params{};
  params.parent_surface_id = spec.parentSurfaceId;
  params.attached_popover = (spec.chrome == nv::hybrid::FlyoutChrome::AttachedPopover);
  params.preferred_edge = static_cast<uint8_t>(spec.preferredEdge);
  if (spec.anchorRect.has_value()) params.anchor_rect = to_wm_rect(*spec.anchorRect);
  params.initial_bounds = to_wm_rect(bounds);

  return [wm openFlyoutWithSurfaceId:surface_id
                              params:params
                          statusItem:ns_status_item
                             present:present
                       createAdapter:[raw_apple_core, surface_id, &spec, &bounds, ns_status_item](
                                         NvAppKitSurfaceView *rootView) -> nv::apple::FlyoutAdapter {
                         auto shared = std::make_shared<nv::app_scene::AppleFlyoutWindow>(
                             nv::app_scene::AppleFlyoutWindow::create(
                                 raw_apple_core, surface_id, spec, bounds,
                                 (__bridge void *)rootView, ns_status_item));
                         if (!shared->valid()) return {};
                         nv::apple::FlyoutAdapter adapter;
                         adapter.nswindow = shared->nswindow();
                         adapter.user_ptr = shared.get();
                         adapter.set_ignored_status_item = [shared](void *item) {
                           shared->set_ignored_status_item(item);
                         };
                         adapter.set_frame = [shared](const NvWmRect &r) {
                           shared->set_frame(to_screen_rect(r));
                         };
                         adapter.show = [shared](void *anchorObj, uint8_t edge, const NvWmRect *rel) {
                           if (rel != nullptr) {
                             const auto sr = to_screen_rect(*rel);
                             return shared->show(anchorObj, edge, &sr);
                           }
                           return shared->show(anchorObj, edge, nullptr);
                         };
                         adapter.hide = [shared]() { shared->hide(); };
                         adapter.destroy = [shared]() { shared->reset(); };
                         return adapter;
                       }];
}

inline nv::app_scene::AppleFlyoutWindow *_Nullable apple_flyout_for_surface(
    NvMacWindowManager *_Nonnull wm, uint32_t surface_id) {
  return static_cast<nv::app_scene::AppleFlyoutWindow *>([wm flyoutUserPtrForSurfaceId:surface_id]);
}

/// Measures intrinsic content size for a flyout surface and updates its frame via `app_scene` + `wm`.
inline std::optional<nv::hybrid::ScreenRect> measure_and_resize_apple_flyout(
    NvMacWindowManager *_Nonnull wm,
    nv::app_scene::AppleAppSceneHost &app_scene,
    const std::unordered_map<uint32_t, nv::hybrid::SurfaceOpenSpec> &flyout_specs,
    uint32_t surface_id) {
  auto it = flyout_specs.find(surface_id);
  if (it == flyout_specs.end() || it->second.sizing != nv::hybrid::FlyoutSizing::Intrinsic) {
    return std::nullopt;
  }
  NvAppKitSurfaceView *view = [wm componentViewForSurfaceId:surface_id];
  NvAppleComponentHost *host = view != nil ? [NvAppleComponentHost hostForRootView:view] : nil;
  if (host == nil) return std::nullopt;
  const auto &spec = it->second;
  const float maxW =
      (spec.maxSize.has_value() && spec.maxSize->width > 0.0f) ? spec.maxSize->width : spec.initialBounds.width;
  const float maxH =
      (spec.maxSize.has_value() && spec.maxSize->height > 0.0f) ? spec.maxSize->height : spec.initialBounds.height;
  CGSize measured = CGSizeZero;
  if (![host measureSurfaceWithMaxWidth:maxW maxHeight:maxH outSize:&measured] ||
      measured.width <= 0.0 || measured.height <= 0.0) {
    return std::nullopt;
  }
  float w = static_cast<float>(measured.width);
  float h = static_cast<float>(measured.height);
  if (spec.minSize.has_value() && spec.minSize->width > 0.0f) w = std::max(w, spec.minSize->width);
  if (spec.minSize.has_value() && spec.minSize->height > 0.0f) h = std::max(h, spec.minSize->height);
  if (spec.maxSize.has_value() && spec.maxSize->width > 0.0f) w = std::min(w, spec.maxSize->width);
  if (spec.maxSize.has_value() && spec.maxSize->height > 0.0f) h = std::min(h, spec.maxSize->height);
  const auto rect = app_scene.compute_flyout_bounds_for_size(surface_id, w, h);
  if (rect.has_value()) [wm setFlyoutBounds:to_wm_rect(*rect) forSurfaceId:surface_id];
  return rect;
}

/// Wires the standard main-queue `AppleAppSceneHost` delegate callbacks onto `NvMacWindowManager`.
/// `on_open_surface` stays shell-provided so the shell attaches its module plugins & Escape handler.
template <class ResolveAnchorFn, class OpenSurfaceFn, class MeasureFlyoutFn, class EraseSpecFn, class LookupSpecFn>
inline void wire_apple_app_scene_delegate(
    nv::app_scene::AppleAppSceneHost &app_scene,
    NvMacWindowManager *_Nonnull window_manager,
    ResolveAnchorFn &&resolve_anchor,
    OpenSurfaceFn &&on_open_surface,
    MeasureFlyoutFn &&measure_flyout,
    EraseSpecFn &&erase_spec,
    LookupSpecFn &&lookup_spec) {
  __weak NvMacWindowManager *weakWm = window_manager;
  nv::app_scene::HostDelegate del;
  del.resolve_status_item = resolve_anchor;
  del.on_open_surface = std::forward<OpenSurfaceFn>(on_open_surface);
  del.on_show_surface = [weakWm, measure_flyout](uint32_t sid, const nv::hybrid::SurfaceOpenSpec &spec,
                                                 const nv::hybrid::ScreenRect &bounds, void *nsStatusItem) {
    auto specCopy = spec;
    const auto boundsCopy = bounds;
    dispatch_async(dispatch_get_main_queue(), ^{
      NvMacWindowManager *wm = weakWm;
      if (wm == nil) return;
      if (specCopy.role == nv::hybrid::SurfaceRole::AnchoredFlyout) {
        const auto measuredBounds = measure_flyout(sid, specCopy).value_or(boundsCopy);
        [wm showFlyoutSurfaceId:sid
                         bounds:to_wm_rect(measuredBounds)
                     statusItem:nsStatusItem
                  preferredEdge:static_cast<uint8_t>(specCopy.preferredEdge)];
      } else {
        [wm focusWindowWithSurfaceId:sid];
      }
    });
  };
  del.on_hibernate_surface = [weakWm](uint32_t sid) {
    dispatch_async(dispatch_get_main_queue(), ^{
      [weakWm hibernateSurfaceId:sid];
    });
  };
  del.on_close_surfaces = [weakWm, erase_spec](const std::vector<uint32_t> &ids) {
    auto idsCopy = ids;
    dispatch_async(dispatch_get_main_queue(), ^{
      NvMacWindowManager *wm = weakWm;
      if (wm == nil) return;
      for (uint32_t sid : idsCopy) erase_spec(sid);
      [wm teardownSurfaceIds:idsCopy];
    });
  };
  del.on_focus_surface = [weakWm](uint32_t sid) {
    dispatch_async(dispatch_get_main_queue(), ^{
      [weakWm focusWindowWithSurfaceId:sid];
    });
  };
  del.on_set_title = [weakWm](uint32_t sid, std::string_view title) {
    std::string titleCopy(title);
    dispatch_async(dispatch_get_main_queue(), ^{
      NSString *ns = [[NSString alloc] initWithBytes:titleCopy.data()
                                              length:titleCopy.size()
                                            encoding:NSUTF8StringEncoding];
      if (ns != nil) [weakWm setTitle:ns forSurfaceId:sid];
    });
  };
  del.on_set_bounds = [weakWm](uint32_t sid, const nv::hybrid::ScreenRect &b) {
    const auto boundsCopy = b;
    dispatch_async(dispatch_get_main_queue(), ^{
      NvMacWindowManager *wm = weakWm;
      if (wm == nil) return;
      if ([wm hasFlyoutForSurfaceId:sid]) {
        [wm setFlyoutBounds:to_wm_rect(boundsCopy) forSurfaceId:sid];
      } else {
        const auto cocoa = nv::app_scene::AppleFlyoutWindow::top_left_to_cocoa_frame(boundsCopy);
        [wm setFrame:NSMakeRect(cocoa.x, cocoa.y, cocoa.width, cocoa.height) forSurfaceId:sid];
      }
    });
  };
  del.on_set_state = [weakWm, resolve_anchor, measure_flyout, lookup_spec](
                         uint32_t sid, nv::hybrid::SceneState st) {
    dispatch_async(dispatch_get_main_queue(), ^{
      NvMacWindowManager *wm = weakWm;
      if (wm == nil) return;
      if (st == nv::hybrid::SceneState::Hibernated) {
        [wm hibernateSurfaceId:sid];
        return;
      }
      if (st == nv::hybrid::SceneState::Normal && [wm hasFlyoutForSurfaceId:sid]) {
        void *statusItem = nullptr;
        uint8_t edge = 0u;
        nv::hybrid::ScreenRect bounds{};
        if (auto spec = lookup_spec(sid)) {
          edge = static_cast<uint8_t>(spec->preferredEdge);
          bounds = measure_flyout(sid, *spec).value_or(spec->initialBounds);
          if (spec->anchorKind == nv::hybrid::FlyoutAnchorKind::StatusItem && spec->anchorId != 0u) {
            if (auto resolved = resolve_anchor(spec->anchorId)) {
              statusItem = resolved->ns_status_item;
            }
          }
        }
        [wm showFlyoutSurfaceId:sid bounds:to_wm_rect(bounds) statusItem:statusItem preferredEdge:edge];
        return;
      }
      NSWindow *w = [wm windowForSurfaceId:sid];
      if (w == nil) return;
      if (st == nv::hybrid::SceneState::Minimized) [w miniaturize:nil];
      else if (st == nv::hybrid::SceneState::Maximized) [w zoom:nil];
      else if (st == nv::hybrid::SceneState::Normal) [w makeKeyAndOrderFront:nil];
    });
  };
  del.on_reanchor_flyout = [weakWm](uint32_t sid, const nv::hybrid::ScreenRect &b) {
    const auto boundsCopy = b;
    dispatch_async(dispatch_get_main_queue(), ^{
      [weakWm setFlyoutBounds:to_wm_rect(boundsCopy) forSurfaceId:sid];
    });
  };
  del.on_request_app_quit = ^{
    dispatch_async(dispatch_get_main_queue(), ^{ [NSApp terminate:nil]; });
  };
  app_scene.set_delegate(std::move(del));
}

}  // namespace nv::os_modules
