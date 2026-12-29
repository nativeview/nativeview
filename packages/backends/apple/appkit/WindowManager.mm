#import <nv/apple/window_manager.h>
#import <nv/apple/component_host.h>
#import <nv/apple/sheet_anim_core.h>
#include <nv/host/platform/macos_fast_launch.h>

#include <memory>
#include <optional>
#include <unordered_map>
#include <utility>

namespace {

struct MacSurfaceSlot {
  NSWindow *window = nil;
  NvAppKitSurfaceView *componentView = nil;
  nv::apple::FlyoutAdapter flyout;
  uint32_t parentSurfaceId = 0u;
  bool attachedPopover = false;
  std::optional<NvWmRect> anchorRect;
  bool isSheet = false;
  bool headless = false;
  bool hibernated = false;

  MacSurfaceSlot() = default;
  MacSurfaceSlot(const MacSurfaceSlot &) = delete;
  MacSurfaceSlot &operator=(const MacSurfaceSlot &) = delete;
  MacSurfaceSlot(MacSurfaceSlot &&other) noexcept = default;
  MacSurfaceSlot &operator=(MacSurfaceSlot &&other) noexcept = default;
  ~MacSurfaceSlot() = default;
};

void teardown_surface_slot(MacSurfaceSlot &doomed) {
  if (doomed.componentView != nil) {
    [[NvAppleComponentHost hostForRootView:doomed.componentView] teardownSession];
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

}  // namespace

@implementation NvMacWindowManager {
  nv::host::WindowManagerHost _ownedWm;
  std::optional<nv::apple::WindowPolicyBridge> _bridge;
  std::unordered_map<uint32_t, MacSurfaceSlot> _slots;
  BOOL _closingInternal;
}

- (instancetype)init {
  if ((self = [super init])) {
    _closingInternal = NO;
  }
  return self;
}

- (instancetype)initWithPolicyBridge:(nv::apple::WindowPolicyBridge)bridge {
  if ((self = [super init])) {
    _closingInternal = NO;
    _bridge = std::move(bridge);
  }
  return self;
}

- (void)dealloc {
  _closingInternal = YES;
  _shouldCloseWindow = nil;
  _onAppCloseRequested = nil;
  _onWindowClosed = nil;
  _onAllWindowsClosed = nil;
  _bridge.reset();
  auto slots = std::move(_slots);
  _slots.clear();
  for (auto &[_, slot] : slots) {
    teardown_surface_slot(slot);
  }
}

- (NvAppKitSurfaceView *)_makeSurfaceViewWithFrame:(NSRect)frame {
  Class viewClass = self.surfaceViewClass;
  if (viewClass == Nil || ![viewClass isSubclassOfClass:[NvAppKitSurfaceView class]]) {
    viewClass = [NvAppKitSurfaceView class];
  }
  NvAppKitSurfaceView *view = [[viewClass alloc] initWithFrame:frame];
  view.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
  return view;
}

- (NSUInteger)windowCount {
  NSUInteger n = 0u;
  for (const auto &[_, slot] : _slots) {
    if (!slot.headless) ++n;
  }
  return n;
}

- (NSUInteger)visibleWindowCount {
  if (_bridge.has_value() && _bridge->visible_count) {
    return static_cast<NSUInteger>(_bridge->visible_count());
  }
  return static_cast<NSUInteger>(_ownedWm.visible_count());
}

- (uint32_t)focusedSurfaceId {
  if (_bridge.has_value() && _bridge->focused_surface_id) {
    return _bridge->focused_surface_id();
  }
  return _ownedWm.focused_window();
}

- (void)setAppPresence:(uint8_t)presence {
  if (_bridge.has_value() && _bridge->set_presence) {
    _bridge->set_presence(presence);
  } else {
    (void)_ownedWm.set_presence(presence);
  }
}

- (BOOL)shouldExitOnLastWindowClosed {
  if (_bridge.has_value() && _bridge->should_exit_on_last_window_closed) {
    return _bridge->should_exit_on_last_window_closed() ? YES : NO;
  }
  return _ownedWm.should_exit_on_last_window_closed() ? YES : NO;
}

- (BOOL)_registerSurface:(uint32_t)surfaceId desc:(const NvWmOpenDesc &)desc title:(std::string_view)title {
  if (_bridge.has_value() && _bridge->register_surface) {
    return _bridge->register_surface(surfaceId, desc, title) ? YES : NO;
  }
  if (_ownedWm.open_window(surfaceId, desc, title) != NV_WM_OK) return NO;
  _ownedWm.drain_discard();
  return YES;
}

- (BOOL)openHeadlessSurfaceId:(uint32_t)surfaceId {
  if (surfaceId == 0u || _slots.contains(surfaceId)) return NO;
  NvWmOpenDesc desc{};
  desc.presentation_kind = NV_WM_PRES_HEADLESS;
  if (![self _registerSurface:surfaceId desc:desc title:"controller"]) return NO;
  MacSurfaceSlot slot{};
  slot.headless = true;
  _slots.emplace(surfaceId, std::move(slot));
  return YES;
}

- (nullable NvAppKitSurfaceView *)openWindowWithSurfaceId:(uint32_t)surfaceId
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

- (nullable NvAppKitSurfaceView *)openWindowWithSurfaceId:(uint32_t)surfaceId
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
  NSString *safeTitle = title ?: @"NV macOS Window";
  const bool isSheet = modal && parentSurfaceId != 0u;

  const bool alreadyOpen =
      _bridge.has_value() && _bridge->is_surface_open ? _bridge->is_surface_open(surfaceId) : false;
  if (!alreadyOpen) {
    const uint32_t primaryId =
        (_bridge.has_value() && _bridge->primary_surface_id) ? _bridge->primary_surface_id()
                                                             : _ownedWm.primary_window();
    NvWmOpenDesc desc{};
    if (modal) {
      desc.presentation_kind = isSheet ? NV_WM_PRES_SHEET : NV_WM_PRES_SECONDARY;
      desc.modal = 1u;
    } else if (cascadeClose && parentSurfaceId != 0u) {
      desc.presentation_kind = NV_WM_PRES_FLOATING_PANEL;
    } else {
      desc.presentation_kind =
          (parentSurfaceId == 0u && primaryId == 0u) ? NV_WM_PRES_PRIMARY : NV_WM_PRES_SECONDARY;
    }
    desc.parent_surface_id = parentSurfaceId;
    desc.always_on_top = alwaysOnTop ? 1u : 0u;
    desc.flags = (modal ? (1u << 4u) : 0u) | (alwaysOnTop ? (1u << 3u) : 0u);
    desc.bounds = NvWmRect{static_cast<float>(safeFrame.origin.x),
                           static_cast<float>(safeFrame.origin.y),
                           static_cast<float>(safeFrame.size.width),
                           static_cast<float>(safeFrame.size.height)};
    if (![self _registerSurface:surfaceId desc:desc title:safeTitle.UTF8String ?: ""]) return nil;
  }

  NSWindow *window = [[NSWindow alloc] initWithContentRect:safeFrame
                                                 styleMask:styleMask
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.releasedWhenClosed = NO;
  window.title = safeTitle;
  window.delegate = self;
  if (!isSheet) nv_macos_fast_launch_prepare_window(nullptr, (__bridge void *)window);
  if (alwaysOnTop) window.level = NSFloatingWindowLevel;

  NvAppKitSurfaceView *rootView =
      [self _makeSurfaceViewWithFrame:NSMakeRect(0, 0, safeFrame.size.width, safeFrame.size.height)];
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
      (void)[self presentSheetSurfaceId:surfaceId];
    } else {
      if (safeFrame.origin.x == 0.0 && safeFrame.origin.y == 0.0) [window center];
      [window makeKeyAndOrderFront:nil];
    }
  }
  return rootView;
}

- (CGSize)measureAndSizeSheetSurfaceId:(uint32_t)surfaceId maxSize:(CGSize)maxSize {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end() || it->second.window == nil) return CGSizeZero;
  NSWindow *window = it->second.window;
  NvAppKitSurfaceView *rootView = it->second.componentView;
  NSWindow *parentWin = it->second.parentSurfaceId != 0u
                            ? [self windowForSurfaceId:it->second.parentSurfaceId] : nil;
  const NSSize visible = (parentWin.screen ?: window.screen ?: NSScreen.mainScreen).visibleFrame.size;
  const CGFloat reqMaxW = (std::isfinite(maxSize.width) && maxSize.width > 0.0) ? maxSize.width : 0.0;
  const CGFloat reqMaxH = (std::isfinite(maxSize.height) && maxSize.height > 0.0) ? maxSize.height : 0.0;
  const CGFloat visW = visible.width > 0.0 ? visible.width : window.contentLayoutRect.size.width;
  const CGFloat visH = visible.height > 0.0 ? visible.height * 0.9 : window.contentLayoutRect.size.height;
  CGFloat availW = (reqMaxW > 0.0 && visW > 0.0) ? std::min(reqMaxW, visW) : (reqMaxW > 0.0 ? reqMaxW : visW);
  CGFloat availH = (reqMaxH > 0.0 && visH > 0.0) ? std::min(reqMaxH, visH) : (reqMaxH > 0.0 ? reqMaxH : visH);
  const NSSize cMin = window.contentMinSize;
  const NSSize cMax = window.contentMaxSize;
  if (std::isfinite(cMax.width) && cMax.width > 0.0 && cMax.width < 1e6) availW = availW > 0.0 ? std::min(availW, cMax.width) : cMax.width;
  if (std::isfinite(cMax.height) && cMax.height > 0.0 && cMax.height < 1e6) availH = availH > 0.0 ? std::min(availH, cMax.height) : cMax.height;
  const CGFloat minW = (std::isfinite(cMin.width) && cMin.width > 0.0) ? cMin.width : 0.0;
  const CGFloat minH = (std::isfinite(cMin.height) && cMin.height > 0.0) ? std::max<CGFloat>(44.0, cMin.height) : 44.0;
  CGSize measured = window.contentLayoutRect.size;
  if (rootView != nil) {
    CGSize intrinsic = CGSizeZero;
    if ([rootView measureNvSurfaceWithMaxWidth:availW maxHeight:availH outSize:&intrinsic] &&
        std::isfinite(intrinsic.width) && std::isfinite(intrinsic.height) &&
        intrinsic.width > 0.0 && intrinsic.height > 0.0) {
      measured = intrinsic;
    }
  }
  const NvAppleSheetFirstFrameMetrics metrics = nv_apple_compute_sheet_first_frame_metrics(
      CGSizeMake(std::max(measured.width, minW), measured.height),
      CGSizeMake(availW, availH), 0.0, 0.0, minH, availH);
  const CGFloat scale = window.backingScaleFactor > 0.0 ? window.backingScaleFactor
                      : (parentWin.backingScaleFactor > 0.0 ? parentWin.backingScaleFactor : 1.0);
  const CGSize snapped = CGSizeMake(
      metrics.content_size.width > 0.0 ? std::ceil(metrics.content_size.width * scale) / scale : 0.0,
      metrics.content_size.height > 0.0 ? std::ceil(metrics.content_size.height * scale) / scale : 0.0);
  if (snapped.width > 0.0 && snapped.height > 0.0) {
    [window setContentSize:snapped];
    if (rootView != nil) {
      rootView.frame = NSMakeRect(0.0, 0.0, snapped.width, snapped.height);
    }
  }
  return snapped;
}

- (BOOL)presentSheetSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end() || !it->second.isSheet || it->second.window == nil) return NO;
  NSWindow *window = it->second.window;
  NSWindow *parentWin = [self windowForSurfaceId:it->second.parentSurfaceId];
  if (parentWin == nil || window.sheetParent != nil || parentWin.attachedSheet != nil) return NO;
  (void)[self measureAndSizeSheetSurfaceId:surfaceId maxSize:CGSizeZero];
  [parentWin beginSheet:window completionHandler:nil];
  return YES;
}

- (void *)_anchorHandleForSlot:(const MacSurfaceSlot &)slot statusItem:(nullable void *)nsStatusItem {
  if (nsStatusItem != nullptr) return nsStatusItem;
  if (!slot.attachedPopover) return nullptr;
  NSView *view = slot.parentSurfaceId != 0u ? [self componentViewForSurfaceId:slot.parentSurfaceId] : nil;
  if (view == nil) view = [NSApp keyWindow].contentView;
  return (__bridge void *)view;
}

- (nullable NvAppKitSurfaceView *)openFlyoutWithSurfaceId:(uint32_t)surfaceId
                                                   params:(const nv::apple::FlyoutSlotParams &)params
                                               statusItem:(nullable void *)nsStatusItem
                                                  present:(BOOL)present
                                            createAdapter:(const std::function<nv::apple::FlyoutAdapter(NvAppKitSurfaceView *)> &)createAdapter {
  if (surfaceId == 0u || _slots.contains(surfaceId) || !createAdapter) return nil;
  NvAppKitSurfaceView *rootView =
      [self _makeSurfaceViewWithFrame:NSMakeRect(0, 0, params.initial_bounds.width, params.initial_bounds.height)];

  auto flyout = createAdapter(rootView);
  if (!flyout.valid()) return nil;

  MacSurfaceSlot slot{};
  slot.window = (__bridge NSWindow *)flyout.nswindow;
  slot.componentView = rootView;
  slot.flyout = std::move(flyout);
  slot.parentSurfaceId = params.parent_surface_id;
  slot.attachedPopover = params.attached_popover;
  slot.anchorRect = params.anchor_rect;
  if (present && slot.flyout.show) {
    void *anchorObj = [self _anchorHandleForSlot:slot statusItem:nsStatusItem];
    const auto *relRect = (nsStatusItem == nullptr && slot.anchorRect.has_value()) ? &(*slot.anchorRect) : nullptr;
    (void)slot.flyout.show(anchorObj, params.preferred_edge, relRect);
  }
  _slots.emplace(surfaceId, std::move(slot));
  return rootView;
}

- (BOOL)showFlyoutSurfaceId:(uint32_t)surfaceId
                     bounds:(const NvWmRect &)bounds
                 statusItem:(nullable void *)nsStatusItem
              preferredEdge:(uint8_t)preferredEdge {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end() || !it->second.flyout.valid()) return NO;
  it->second.hibernated = false;
  if (nsStatusItem != nullptr && it->second.flyout.set_ignored_status_item) {
    it->second.flyout.set_ignored_status_item(nsStatusItem);
  }
  if (it->second.flyout.set_frame) it->second.flyout.set_frame(bounds);
  void *anchorObj = [self _anchorHandleForSlot:it->second statusItem:nsStatusItem];
  const auto *relRect =
      (nsStatusItem == nullptr && it->second.anchorRect.has_value()) ? &(*it->second.anchorRect) : nullptr;
  return (it->second.flyout.show && it->second.flyout.show(anchorObj, preferredEdge, relRect)) ? YES : NO;
}

- (BOOL)setFlyoutBounds:(const NvWmRect &)bounds forSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end() || !it->second.flyout.valid()) return NO;
  if (it->second.flyout.set_frame) it->second.flyout.set_frame(bounds);
  return YES;
}

- (BOOL)hasFlyoutForSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  return (it != _slots.end() && it->second.flyout.valid()) ? YES : NO;
}

- (nullable void *)flyoutUserPtrForSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  return (it != _slots.end() && it->second.flyout.valid()) ? it->second.flyout.user_ptr : nullptr;
}

- (BOOL)hibernateSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end() || it->second.headless) return NO;
  it->second.hibernated = true;
  if (it->second.flyout.valid()) {
    if (it->second.flyout.hide) it->second.flyout.hide();
  } else if (it->second.window != nil) {
    [it->second.window orderOut:nil];
  }
  if (it->second.componentView != nil) {
    [[NvAppleComponentHost hostForRootView:it->second.componentView]
        notifyMemoryPressure:NV_MEMORY_PRESSURE_BACKGROUND];
  }
  return YES;
}

- (nullable NSWindow *)windowForSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  return it != _slots.end() ? it->second.window : nil;
}

- (nullable NvAppKitSurfaceView *)componentViewForSurfaceId:(uint32_t)surfaceId {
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
  if (_bridge.has_value() && _bridge->active_modal_blocker) {
    return _bridge->active_modal_blocker(surfaceId);
  }
  return _ownedWm.active_modal_blocker(surfaceId);
}

- (BOOL)_notifyFocused:(uint32_t)surfaceId blocker:(uint32_t *)outBlocker {
  if (outBlocker != nullptr) *outBlocker = 0u;
  if (_bridge.has_value() && _bridge->on_focused) {
    return _bridge->on_focused(surfaceId, true, outBlocker) ? YES : NO;
  }
  uint32_t blocker = 0u;
  const int32_t rc = _ownedWm.focus_window(surfaceId, &blocker);
  _ownedWm.drain_discard();
  if (rc == NV_WM_BLOCKED_BY_MODAL) {
    if (outBlocker != nullptr) *outBlocker = blocker;
    return NO;
  }
  return rc == NV_WM_OK ? YES : NO;
}

- (BOOL)focusWindowWithSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end()) return NO;
  uint32_t blocker = 0u;
  if (![self _notifyFocused:surfaceId blocker:&blocker] && blocker != 0u) return NO;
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
  if (!_bridge.has_value()) {
    (void)_ownedWm.set_title(surfaceId, safe.UTF8String ?: "");
    _ownedWm.drain_discard();
  }
  return YES;
}

- (BOOL)setFrame:(NSRect)frame forSurfaceId:(uint32_t)surfaceId {
  auto it = _slots.find(surfaceId);
  if (it == _slots.end() || frame.size.width <= 0.0 || frame.size.height <= 0.0) return NO;
  if (it->second.window != nil) [it->second.window setFrame:frame display:NO];
  if (!_bridge.has_value()) {
    (void)_ownedWm.set_bounds(
        surfaceId,
        NvWmRect{static_cast<float>(frame.origin.x), static_cast<float>(frame.origin.y),
                 static_cast<float>(frame.size.width), static_cast<float>(frame.size.height)});
    _ownedWm.drain_discard();
  }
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
    teardown_surface_slot(doomed);
  }
  _closingInternal = prevClosing;

  if (self.onWindowClosed != nil) {
    for (uint32_t sid : closed) self.onWindowClosed(sid);
  }
  if (self.windowCount == 0u && [self shouldExitOnLastWindowClosed] &&
      self.onAllWindowsClosed != nil) {
    self.onAllWindowsClosed();
  }
}

- (BOOL)requestCloseSurfaceId:(uint32_t)surfaceId {
  if (!_slots.contains(surfaceId)) return NO;
  if (_bridge.has_value()) {
    if (!_bridge->request_close || !_bridge->respond_close_request) return NO;
    if (!_bridge->request_close(surfaceId)) return NO;
    const BOOL allow = self.shouldCloseWindow == nil || self.shouldCloseWindow(surfaceId);
    if (!_bridge->respond_close_request(surfaceId, allow == YES)) return NO;
    return allow;
  }
  std::vector<uint32_t> closed;
  const bool allowed = _ownedWm.request_close_with_veto(
      surfaceId,
      [self](uint32_t sid) { return self.shouldCloseWindow == nil || self.shouldCloseWindow(sid) == YES; },
      closed);
  _ownedWm.drain_discard();
  if (allowed && !closed.empty()) [self teardownSurfaceIds:closed];
  return allowed ? YES : NO;
}

- (BOOL)closeWindowWithSurfaceId:(uint32_t)surfaceId {
  if (!_slots.contains(surfaceId)) return NO;
  std::vector<uint32_t> closed;
  if (_bridge.has_value() && _bridge->on_closed) {
    closed = _bridge->on_closed(surfaceId);
  } else {
    (void)_ownedWm.close_window(surfaceId, closed);
    _ownedWm.drain_discard();
  }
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
  if (const uint32_t blocker = [self activeModalBlockerForSurfaceId:sid]; blocker != 0u) {
    if (NSWindow *mw = [self windowForSurfaceId:blocker]; mw != nil && mw.visible) {
      [mw makeKeyAndOrderFront:nil];
    }
    return NO;
  }
  if (_bridge.has_value()) {
    if (self.shouldCloseWindow != nil) {
      if (_bridge->request_close && _bridge->respond_close_request) {
        (void)[self requestCloseSurfaceId:sid];
      }
      return NO;
    }
    if (!_bridge->request_close || !_bridge->request_close(sid)) return NO;
    if (self.onAppCloseRequested != nil) self.onAppCloseRequested(sid);
    return NO;
  }
  if (self.shouldCloseWindow != nil || self.onAppCloseRequested == nil) {
    (void)[self requestCloseSurfaceId:sid];
    return NO;
  }
  bool emitted = false;
  const bool ok = (_ownedWm.request_close(sid, emitted) == NV_WM_OK);
  _ownedWm.drain_discard();
  if (!ok) return NO;
  self.onAppCloseRequested(sid);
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
  if (![self _notifyFocused:sid blocker:&blocker] && blocker != 0u) {
    NSWindow *modalWin = [self windowForSurfaceId:blocker];
    if (modalWin != nil && modalWin.visible) [modalWin makeKeyAndOrderFront:nil];
  }
}

@end
