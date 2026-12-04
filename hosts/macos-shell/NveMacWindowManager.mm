#import "NveMacWindowManager.h"
#import "NveAppleComponentHost.h"

#include <memory>
#include <optional>
#include <unordered_map>

namespace {

constexpr NveSurfaceToken kZeroSurface{0u, 0u};

struct MacSurfaceSlot {
  NSWindow *window = nil;
  RCTNveMacComponentView *componentView = nil;
  nve::app_scene::AppleFlyoutWindow flyout;
  uint32_t parentSurfaceId = 0u;
  nve::hybrid::FlyoutAnchorKind anchorKind = nve::hybrid::FlyoutAnchorKind::None;
  nve::hybrid::FlyoutChrome chrome = nve::hybrid::FlyoutChrome::FloatingPanel;
  std::optional<nve::hybrid::ScreenRect> anchorRect;
  bool isSheet = false;
  bool headless = false;
  bool hibernated = false;
};

}  // namespace

@implementation NveMacWindowManager {
  nve::app_scene::AppleAppSceneHost *_appScene;
  std::unique_ptr<nve::app_scene::AppleAppSceneHost> _ownedAppScene;
  std::unordered_map<uint32_t, MacSurfaceSlot> _slots;
  BOOL _closingInternal;
}

- (instancetype)init {
  return [self initWithAppScene:nullptr];
}

- (instancetype)initWithAppScene:(nullable nve::app_scene::AppleAppSceneHost *)appScene {
  if ((self = [super init])) {
    _closingInternal = NO;
    if (appScene != nullptr) {
      _appScene = appScene;
    } else {
      _ownedAppScene = std::make_unique<nve::app_scene::AppleAppSceneHost>();
      _appScene = _ownedAppScene.get();
      __weak NveMacWindowManager *weakSelf = self;
      nve::app_scene::HostDelegate del;
      del.on_close_surfaces = [weakSelf](const std::vector<uint32_t> &closed) {
        [weakSelf teardownSurfaceIds:closed];
      };
      _ownedAppScene->set_delegate(std::move(del));
    }
  }
  return self;
}

- (void)dealloc {
  [self closeAllWindows];
  if (_ownedAppScene) _ownedAppScene->shutdown();
}

- (NSUInteger)windowCount {
  NSUInteger n = 0u;
  for (const auto &[_, slot] : _slots) {
    if (!slot.headless) ++n;
  }
  return n;
}

- (NSUInteger)visibleWindowCount { return static_cast<NSUInteger>(_appScene->visible_surface_count()); }
- (uint32_t)focusedSurfaceId { return _appScene->focused_surface_id(); }

- (void)setAppPresence:(uint8_t)presence {
  (void)_appScene->window_manager().set_presence(presence);
}

- (BOOL)shouldExitOnLastWindowClosed {
  return _appScene->should_exit_on_last_window_closed() ? YES : NO;
}

- (BOOL)openHeadlessSurfaceId:(uint32_t)surfaceId {
  if (surfaceId == 0u || _slots.contains(surfaceId)) return NO;
  NveWmOpenDesc desc{};
  desc.presentation_kind = NVE_WM_PRES_HEADLESS;
  if (!_appScene->register_host_surface(surfaceId, desc, "controller")) return NO;
  MacSurfaceSlot slot{};
  slot.headless = true;
  _slots.emplace(surfaceId, std::move(slot));
  return YES;
}

- (nullable RCTNveMacComponentView *)openWindowWithSurfaceId:(uint32_t)surfaceId
                                                       title:(NSString *)title
                                                       frame:(NSRect)frame
                                                     present:(BOOL)present {
  const NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                                  NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable;
  return [self openWindowWithSurfaceId:surfaceId
                                 title:title
                                 frame:frame
                             styleMask:style
                       parentSurfaceId:0u
                                 modal:NO
                           alwaysOnTop:NO
                          cascadeClose:NO
                               present:present];
}

- (nullable RCTNveMacComponentView *)openWindowWithSurfaceId:(uint32_t)surfaceId
                                                       title:(NSString *)title
                                                       frame:(NSRect)frame
                                                   styleMask:(NSWindowStyleMask)styleMask
                                             parentSurfaceId:(uint32_t)parentSurfaceId
                                                       modal:(BOOL)modal
                                                 alwaysOnTop:(BOOL)alwaysOnTop
                                                cascadeClose:(BOOL)cascadeClose
                                                     present:(BOOL)present {
  if (surfaceId == 0u || _slots.contains(surfaceId)) return nil;
  const NSRect safeFrame = NSMakeRect(
      frame.origin.x, frame.origin.y,
      frame.size.width > 0.0 ? frame.size.width : 640.0,
      frame.size.height > 0.0 ? frame.size.height : 420.0);
  NSString *safeTitle = title ?: @"NVE macOS Window";
  const bool isSheet = modal && parentSurfaceId != 0u;

  if (!_appScene->is_surface_open(surfaceId)) {
    NveWmOpenDesc desc{};
    if (modal) {
      desc.presentation_kind = isSheet ? NVE_WM_PRES_SHEET : NVE_WM_PRES_SECONDARY;
      desc.modal = 1u;
    } else if (cascadeClose && parentSurfaceId != 0u) {
      desc.presentation_kind = NVE_WM_PRES_FLOATING_PANEL;
    } else {
      desc.presentation_kind =
          (parentSurfaceId == 0u && _appScene->primary_surface_id() == 0u) ? NVE_WM_PRES_PRIMARY
                                                                           : NVE_WM_PRES_SECONDARY;
    }
    desc.parent_surface_id = parentSurfaceId;
    desc.always_on_top = alwaysOnTop ? 1u : 0u;
    desc.flags = (modal ? (1u << 4u) : 0u) | (alwaysOnTop ? (1u << 3u) : 0u);
    desc.bounds = NveWmRect{static_cast<float>(safeFrame.origin.x),
                            static_cast<float>(safeFrame.origin.y),
                            static_cast<float>(safeFrame.size.width),
                            static_cast<float>(safeFrame.size.height)};
    if (!_appScene->register_host_surface(surfaceId, desc, safeTitle.UTF8String ?: "")) return nil;
  }

  NSWindow *window = [[NSWindow alloc] initWithContentRect:safeFrame
                                                 styleMask:styleMask
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.releasedWhenClosed = NO;
  window.title = safeTitle;
  window.delegate = self;
  if (alwaysOnTop) window.level = NSFloatingWindowLevel;

  RCTNveMacComponentView *rootView =
      [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, safeFrame.size.width,
                                                               safeFrame.size.height)];
  rootView.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
  window.contentView = rootView;

  MacSurfaceSlot slot{};
  slot.window = window;
  slot.componentView = rootView;
  slot.parentSurfaceId = parentSurfaceId;
  slot.isSheet = isSheet;
  _slots.emplace(surfaceId, std::move(slot));

  if (present) {
    NSWindow *parentWin = isSheet ? [self windowForSurfaceId:parentSurfaceId] : nil;
    if (parentWin != nil) {
      [parentWin beginSheet:window completionHandler:nil];
    } else {
      if (safeFrame.origin.x == 0.0 && safeFrame.origin.y == 0.0) [window center];
      [window makeKeyAndOrderFront:nil];
    }
  }
  return rootView;
}

- (void *)_anchorHandleForSlot:(const MacSurfaceSlot &)slot statusItem:(nullable void *)nsStatusItem {
  if (nsStatusItem != nullptr) return nsStatusItem;
  if (slot.chrome != nve::hybrid::FlyoutChrome::AttachedPopover) return nullptr;
  NSView *view = slot.parentSurfaceId != 0u ? [self componentViewForSurfaceId:slot.parentSurfaceId] : nil;
  if (view == nil) view = [NSApp keyWindow].contentView;
  return (__bridge void *)view;
}

- (nullable RCTNveMacComponentView *)openFlyoutWithSurfaceId:(uint32_t)surfaceId
                                               rawAppleCore:(void *)rawAppleCore
                                                       spec:(const nve::hybrid::SurfaceOpenSpec &)spec
                                                     bounds:(const nve::hybrid::ScreenRect &)bounds
                                                 statusItem:(nullable void *)nsStatusItem
                                                    present:(BOOL)present {
  if (surfaceId == 0u || _slots.contains(surfaceId)) return nil;
  RCTNveMacComponentView *rootView =
      [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, bounds.width, bounds.height)];
  rootView.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;

  auto flyout = nve::app_scene::AppleFlyoutWindow::create(
      rawAppleCore, surfaceId, spec, bounds, (__bridge void *)rootView, nsStatusItem);
  if (!flyout.valid()) return nil;

  MacSurfaceSlot slot{};
  slot.window = (__bridge NSWindow *)flyout.nswindow();
  slot.componentView = rootView;
  slot.flyout = std::move(flyout);
  slot.parentSurfaceId = spec.parentSurfaceId;
  slot.anchorKind = spec.anchorKind;
  slot.chrome = spec.chrome;
  slot.anchorRect = spec.anchorRect;
  if (present) {
    void *anchorObj = [self _anchorHandleForSlot:slot statusItem:nsStatusItem];
    const auto *relRect = (nsStatusItem == nullptr && slot.anchorRect.has_value()) ? &(*slot.anchorRect) : nullptr;
    (void)slot.flyout.show(anchorObj, static_cast<uint8_t>(spec.preferredEdge), relRect);
  }
  _slots.emplace(surfaceId, std::move(slot));
  return rootView;
}

- (BOOL)showFlyoutSurfaceId:(uint32_t)surfaceId
                     bounds:(const nve::hybrid::ScreenRect &)bounds
                 statusItem:(nullable void *)nsStatusItem
              preferredEdge:(uint8_t)preferredEdge {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end() || !it->second.flyout.valid()) return NO;
  it->second.hibernated = false;
  if (nsStatusItem != nullptr) it->second.flyout.set_ignored_status_item(nsStatusItem);
  it->second.flyout.set_frame(bounds);
  void *anchorObj = [self _anchorHandleForSlot:it->second statusItem:nsStatusItem];
  const auto *relRect =
      (nsStatusItem == nullptr && it->second.anchorRect.has_value()) ? &(*it->second.anchorRect) : nullptr;
  return it->second.flyout.show(anchorObj, preferredEdge, relRect) ? YES : NO;
}

- (BOOL)setFlyoutBounds:(const nve::hybrid::ScreenRect &)bounds forSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end() || !it->second.flyout.valid()) return NO;
  it->second.flyout.set_frame(bounds);
  return YES;
}

- (nullable nve::app_scene::AppleFlyoutWindow *)flyoutForSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  return (it != _slots.end() && it->second.flyout.valid()) ? &it->second.flyout : nullptr;
}

- (BOOL)hibernateSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end() || it->second.headless) return NO;
  it->second.hibernated = true;
  if (it->second.flyout.valid()) {
    it->second.flyout.hide();
  } else if (it->second.window != nil) {
    [it->second.window orderOut:nil];
  }
  if (it->second.componentView != nil) {
    [[NveAppleComponentHost hostForRootView:it->second.componentView]
        notifyMemoryPressure:NVE_MEMORY_PRESSURE_BACKGROUND];
  }
  return YES;
}

- (nullable NSWindow *)windowForSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  return it != _slots.end() ? it->second.window : nil;
}

- (nullable RCTNveMacComponentView *)componentViewForSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  return it != _slots.end() ? it->second.componentView : nil;
}

- (NSArray<NSNumber *> *)activeSurfaceIds {
  NSMutableArray<NSNumber *> *ids = [NSMutableArray arrayWithCapacity:_slots.size()];
  for (const auto &[sid, slot] : _slots) {
    if (!slot.headless) [ids addObject:@(sid)];
  }
  return [ids sortedArrayUsingSelector:@selector(compare:)];
}

- (uint32_t)activeModalBlockerForSurfaceId:(uint32_t)surfaceId {
  return _appScene->active_modal_blocker(surfaceId);
}

- (BOOL)focusWindowWithSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end()) return NO;
  uint32_t blocker = 0u;
  if (!_appScene->on_os_surface_focused(surfaceId, true, &blocker) && blocker != 0u) return NO;
  if (it->second.window != nil && it->second.window.visible) {
    [it->second.window makeKeyAndOrderFront:nil];
  }
  return YES;
}

- (BOOL)setTitle:(NSString *)title forSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end()) return NO;
  NSString *safe = title ?: @"";
  if (it->second.window != nil) it->second.window.title = safe;
  return YES;
}

- (BOOL)setFrame:(NSRect)frame forSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end() || frame.size.width <= 0.0 || frame.size.height <= 0.0) return NO;
  if (it->second.window != nil) [it->second.window setFrame:frame display:NO];
  return YES;
}

- (BOOL)setAlwaysOnTop:(BOOL)alwaysOnTop forSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end() || it->second.window == nil) return NO;
  it->second.window.level = alwaysOnTop ? NSFloatingWindowLevel : NSNormalWindowLevel;
  return YES;
}

- (void)teardownSurfaceIds:(const std::vector<uint32_t> &)closed {
  const BOOL prevClosing = _closingInternal;
  _closingInternal = YES;
  for (uint32_t sid : closed) {
    auto it = _slots.find(sid);
    if (it == _slots.end()) continue;
    MacSurfaceSlot doomed = std::move(it->second);
    _slots.erase(it);
    if (doomed.componentView != nil) {
      [[NveAppleComponentHost hostForRootView:doomed.componentView] teardownSession];
    }
    if (doomed.flyout.valid()) {
      doomed.flyout.reset();
    } else if (doomed.window != nil) {
      if (doomed.isSheet && doomed.window.sheetParent != nil) {
        [doomed.window.sheetParent endSheet:doomed.window];
      }
      doomed.window.contentView = nil;
      doomed.window.delegate = nil;
      [doomed.window close];
    }
  }
  _closingInternal = prevClosing;

  if (self.onWindowClosed != nil) {
    for (uint32_t sid : closed) self.onWindowClosed(sid);
  }
  if (self.windowCount == 0u && _appScene->should_exit_on_last_window_closed() &&
      self.onAllWindowsClosed != nil) {
    self.onAllWindowsClosed();
  }
}

- (BOOL)requestCloseSurfaceId:(uint32_t)surfaceId {
  if (!_slots.contains(surfaceId)) return NO;
  if (!_appScene->request_os_close(surfaceId)) return NO;
  const BOOL allow = self.shouldCloseWindow == nil || self.shouldCloseWindow(surfaceId);
  try {
    _appScene->respondCloseRequest(kZeroSurface, surfaceId, allow == YES);
  } catch (...) {
    return NO;
  }
  return allow;
}

- (BOOL)closeWindowWithSurfaceId:(uint32_t)surfaceId {
  if (!_slots.contains(surfaceId)) return NO;
  std::vector<uint32_t> closed = _appScene->on_os_surface_closed(surfaceId);
  if (closed.empty()) closed.push_back(surfaceId);
  [self teardownSurfaceIds:closed];
  return YES;
}

- (void)closeAllWindows {
  std::vector<uint32_t> ids;
  ids.reserve(_slots.size());
  for (const auto &[sid, _] : _slots) ids.push_back(sid);
  for (uint32_t sid : ids) {
    if (_slots.contains(sid)) [self closeWindowWithSurfaceId:sid];
  }
}

- (uint32_t)_surfaceIdForWindow:(NSWindow *)window {
  for (const auto &[sid, slot] : _slots) {
    if (slot.window == window) return sid;
  }
  return 0u;
}

#pragma mark - NSWindowDelegate

- (BOOL)windowShouldClose:(NSWindow *)sender {
  const uint32_t sid = [self _surfaceIdForWindow:sender];
  if (sid == 0u) return YES;
  if (self.shouldCloseWindow != nil) {
    (void)[self requestCloseSurfaceId:sid];
    return NO;
  }
  if (const uint32_t blocker = _appScene->active_modal_blocker(sid); blocker != 0u) {
    if (NSWindow *mw = [self windowForSurfaceId:blocker]; mw != nil && mw.visible) {
      [mw makeKeyAndOrderFront:nil];
    }
    return NO;
  }
  if (!_appScene->request_os_close(sid)) return NO;
  if (self.onAppCloseRequested != nil) self.onAppCloseRequested(sid);
  return NO;
}

- (void)windowWillClose:(NSNotification *)notification {
  if (_closingInternal) return;
  NSWindow *sender = notification.object;
  if (![sender isKindOfClass:[NSWindow class]]) return;
  const uint32_t sid = [self _surfaceIdForWindow:sender];
  if (sid != 0u) [self closeWindowWithSurfaceId:sid];
}

- (void)windowDidBecomeKey:(NSNotification *)notification {
  NSWindow *sender = notification.object;
  if (![sender isKindOfClass:[NSWindow class]]) return;
  const uint32_t sid = [self _surfaceIdForWindow:sender];
  if (sid == 0u) return;
  uint32_t blocker = 0u;
  if (!_appScene->on_os_surface_focused(sid, true, &blocker) && blocker != 0u) {
    NSWindow *modalWin = [self windowForSurfaceId:blocker];
    if (modalWin != nil && modalWin.visible) [modalWin makeKeyAndOrderFront:nil];
  }
}

@end
