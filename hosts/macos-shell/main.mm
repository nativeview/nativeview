#import <AppKit/AppKit.h>
#import <dispatch/dispatch.h>
#import "NveAppleComponentHost.h"
#import "NveAppleImageCache.h"
#import "NveMacOsModules.h"
#import "NveMacWindowManager.h"
#import "RCTNveMacComponentView.h"

#include "NveAppleDemoApp.hpp"

#include <nve/host/launch_options.hpp>
#include <nve/host/runtime_session.hpp>

#include <algorithm>
#include <csignal>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <memory>
#include <optional>
#include <unordered_map>

namespace {

void register_opted_in_plugins(RCTNveMacComponentView *rootView, nve::macos::DirectOsModules *osModules) {
  if (rootView != nil && osModules != nullptr) {
    nve::host_modules::register_view_plugins(rootView, osModules->optionalModules());
  }
}

NSWindowStyleMask style_mask_for_spec(const nve::hybrid::SurfaceOpenSpec &spec) {
  const bool decorated = (spec.flags & (1u << 1u)) != 0u;
  const bool resizable = (spec.flags & (1u << 0u)) != 0u;
  if (!decorated) return NSWindowStyleMaskBorderless;
  NSWindowStyleMask mask = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable;
  if (resizable) mask |= NSWindowStyleMaskResizable;
  if (spec.role == nve::hybrid::SurfaceRole::Primary || spec.role == nve::hybrid::SurfaceRole::Secondary) {
    mask |= NSWindowStyleMaskMiniaturizable;
  }
  return mask;
}

void headless_runtime_wake_cb(void *ctx) {
  if (ctx == nullptr) return;
  dispatch_source_t source = (__bridge dispatch_source_t)ctx;
  dispatch_source_merge_data(source, 1u);
}

}  // namespace

@interface NveMacAppDelegate : NSObject <NSApplicationDelegate>
@property (nonatomic, copy, nullable) NSString *dylibPath;
@property (nonatomic, copy, nullable) NSString *pairConnect;
@property (nonatomic, copy, nullable) NSString *pairToken;
@property (nonatomic, copy, nullable) NSString *launchUrl;
@property (nonatomic, copy, nullable) NSDictionary<NSString *, id> *launchProps;
@property (nonatomic, copy, nullable) NSString *initialTitle;
@property (nonatomic, assign) CGFloat initialWidth;
@property (nonatomic, assign) CGFloat initialHeight;
@property (nonatomic, assign) nve::hybrid::AppPresence initialPresence;
@property (nonatomic, strong) NveMacWindowManager *windowManager;
@property (nonatomic, assign) uint32_t primarySurfaceId;
@property (nonatomic, strong, nullable) dispatch_source_t sigintSource;
@property (nonatomic, strong, nullable) dispatch_source_t sigtermSource;
@property (nonatomic, strong, nullable) dispatch_source_t memoryPressureSource;
@property (nonatomic, strong, nullable) dispatch_source_t headlessWakeSource;
@end

@implementation NveMacAppDelegate {
  std::unique_ptr<nve::macos::DirectOsModules> _osModules;
  nve::host::AppModule _sharedModule;
  std::optional<nve::host::RuntimeSession> _headlessSession;
  std::unordered_map<uint32_t, nve::hybrid::SurfaceOpenSpec> _flyoutSpecs;
}

- (void)_deliverUrl:(nullable NSString *)url {
  const char *utf8 = url.UTF8String;
  if (utf8 != nullptr && _osModules != nullptr) (void)_osModules->linking().handleIncomingUrl(utf8);
}

- (void)applicationWillFinishLaunching:(NSNotification *)notification {
  (void)notification;
  _osModules = std::make_unique<nve::macos::DirectOsModules>();
  [self _deliverUrl:self.launchUrl];
}

- (void)application:(NSApplication *)application openURLs:(NSArray<NSURL *> *)urls {
  (void)application;
  for (NSURL *url in urls) [self _deliverUrl:url.absoluteString];
}

- (BOOL)application:(NSApplication *)application
    continueUserActivity:(NSUserActivity *)userActivity
      restorationHandler:(void (^)(NSArray<id<NSUserActivityRestoring>> * _Nonnull))restorationHandler {
  (void)application;
  (void)restorationHandler;
  if ([userActivity.activityType isEqualToString:NSUserActivityTypeBrowsingWeb] &&
      userActivity.webpageURL != nil) {
    [self _deliverUrl:userActivity.webpageURL.absoluteString];
    return YES;
  }
  return NO;
}

- (void)_installSignalHandlers {
  std::signal(SIGINT, SIG_IGN);
  std::signal(SIGTERM, SIG_IGN);
  auto makeSource = [](int sig) -> dispatch_source_t {
    dispatch_source_t src = dispatch_source_create(
        DISPATCH_SOURCE_TYPE_SIGNAL, static_cast<uintptr_t>(sig), 0, dispatch_get_main_queue());
    dispatch_source_set_event_handler(src, ^{ [NSApp terminate:nil]; });
    dispatch_resume(src);
    return src;
  };
  self.sigintSource = makeSource(SIGINT);
  self.sigtermSource = makeSource(SIGTERM);

  dispatch_source_t memSrc = dispatch_source_create(
      DISPATCH_SOURCE_TYPE_MEMORYPRESSURE, 0,
      DISPATCH_MEMORYPRESSURE_WARN | DISPATCH_MEMORYPRESSURE_CRITICAL, dispatch_get_main_queue());
  if (memSrc != nil) {
    __weak NveMacAppDelegate *weakSelf = self;
    dispatch_source_set_event_handler(memSrc, ^{
      NveMacAppDelegate *strongSelf = weakSelf;
      if (strongSelf == nil || strongSelf.memoryPressureSource == nil) return;
      const unsigned long flags = dispatch_source_get_data(strongSelf.memoryPressureSource);
      const auto level = (flags & DISPATCH_MEMORYPRESSURE_CRITICAL) != 0u
                             ? nve::apple::MemoryPressureLevel::Critical
                             : nve::apple::MemoryPressureLevel::Moderate;
      nve::apple::trim_all_image_caches(level);
    });
    dispatch_resume(memSrc);
    self.memoryPressureSource = memSrc;
  }
}

- (void)_cancelSignalSources {
  if (self.headlessWakeSource != nil) dispatch_source_cancel(self.headlessWakeSource);
  if (self.sigintSource != nil) dispatch_source_cancel(self.sigintSource);
  if (self.sigtermSource != nil) dispatch_source_cancel(self.sigtermSource);
  if (self.memoryPressureSource != nil) dispatch_source_cancel(self.memoryPressureSource);
  self.headlessWakeSource = nil;
  self.sigintSource = nil;
  self.sigtermSource = nil;
  self.memoryPressureSource = nil;
}

- (void)_teardownAll {
  if (_headlessSession.has_value()) {
    (void)_headlessSession->clear_wake_callback();
    _headlessSession.reset();
  }
  [self _cancelSignalSources];
  _flyoutSpecs.clear();
  @autoreleasepool {
    [self.windowManager closeAllWindows];
    self.windowManager = nil;
  }
  _sharedModule.reset();
  _osModules.reset();
}

- (void)dealloc {
  [self _teardownAll];
}

- (void)_attachSurfaceView:(RCTNveMacComponentView *)rootView
                 surfaceId:(uint32_t)surfaceId
                surfaceKey:(NSString *)surfaceKey
              initialProps:(nullable NSData *)initialProps {
  register_opted_in_plugins(rootView, _osModules.get());
  NveAppleComponentHost *host = [NveAppleComponentHost hostForRootView:rootView];
  if (_sharedModule.valid() && host != nil) {
    NSError *err = nil;
    if (![host attachModule:_sharedModule.handle()
                  surfaceId:surfaceId
                 surfaceKey:surfaceKey
               initialProps:initialProps
                      error:&err]) {
      NSLog(@"Failed to attach shared module for surface %u (%@): %@",
            surfaceId, surfaceKey, err.localizedDescription ?: @"unknown error");
    }
  } else if (self.dylibPath.length == 0) {
    [rootView attachNveInterface:&nve::apple::DemoApp::get_interface surfaceId:surfaceId];
  }
}

- (std::optional<nve::hybrid::ScreenRect>)_measureAndResizeFlyout:(uint32_t)surfaceId {
  auto it = _flyoutSpecs.find(surfaceId);
  if (it == _flyoutSpecs.end() || it->second.sizing != nve::hybrid::FlyoutSizing::Intrinsic) {
    return std::nullopt;
  }
  RCTNveMacComponentView *view = [self.windowManager componentViewForSurfaceId:surfaceId];
  NveAppleComponentHost *host = view != nil ? [NveAppleComponentHost hostForRootView:view] : nil;
  if (host == nil || _osModules == nullptr) return std::nullopt;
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
  const auto rect = _osModules->appScene().compute_flyout_bounds_for_size(surfaceId, w, h);
  if (rect.has_value()) [self.windowManager setFlyoutBounds:*rect forSurfaceId:surfaceId];
  return rect;
}

- (void)_wireAppSceneDelegate {
  __weak NveMacAppDelegate *weakSelf = self;
  nve::app_scene::HostDelegate del;
  del.resolve_status_item = [modules = _osModules.get()](uint32_t tray_id) {
    return modules->resolveStatusItemAnchor(tray_id);
  };
  del.on_open_surface = [weakSelf](uint32_t sid, const nve::hybrid::SurfaceOpenSpec &spec,
                                   const nve::hybrid::ScreenRect &bounds, void *nsStatusItem) {
    auto specCopy = spec;
    const auto boundsCopy = bounds;
    dispatch_async(dispatch_get_main_queue(), ^{
      NveMacAppDelegate *self = weakSelf;
      if (self == nil || self->_osModules == nullptr) return;
      NSString *key = [NSString stringWithUTF8String:specCopy.surfaceKey.c_str()] ?: @"surface";
      NSData *props = specCopy.initialProps.empty()
                          ? nil
                          : [NSData dataWithBytes:specCopy.initialProps.data()
                                           length:specCopy.initialProps.size()];
      if (specCopy.role == nve::hybrid::SurfaceRole::AnchoredFlyout) {
        self->_flyoutSpecs[sid] = specCopy;
        RCTNveMacComponentView *view =
            [self.windowManager openFlyoutWithSurfaceId:sid
                                           rawAppleCore:self->_osModules->appScene().raw_apple_core()
                                                   spec:specCopy
                                                 bounds:boundsCopy
                                             statusItem:nsStatusItem
                                                present:NO];
        if (view == nil) return;
        if (specCopy.dismiss == nve::hybrid::DismissPolicy::Transient) {
          view.onUnconsumedEscape = ^{
            NveMacAppDelegate *s = weakSelf;
            if (s != nil && s->_osModules != nullptr) {
              s->_osModules->appScene().handle_transient_dismiss(sid, true);
            }
          };
        }
        [self _attachSurfaceView:view surfaceId:sid surfaceKey:key initialProps:props];
        NveAppleComponentHost *host = [NveAppleComponentHost hostForRootView:view];
        if (host != nil) {
          host.onIntrinsicSizeInvalidated = ^{
            NveMacAppDelegate *s = weakSelf;
            if (s != nil) (void)[s _measureAndResizeFlyout:sid];
          };
        }
        const auto measuredBounds = [self _measureAndResizeFlyout:sid].value_or(boundsCopy);
        [self.windowManager showFlyoutSurfaceId:sid
                                         bounds:measuredBounds
                                     statusItem:nsStatusItem
                                  preferredEdge:static_cast<uint8_t>(specCopy.preferredEdge)];
        return;
      }
      NSString *title = [NSString stringWithUTF8String:specCopy.title.c_str()] ?: @"NVE";
      const auto cocoa = nve::app_scene::AppleFlyoutWindow::top_left_to_cocoa_frame(boundsCopy);
      const NSRect frame = NSMakeRect(cocoa.x, cocoa.y, cocoa.width, cocoa.height);
      const BOOL isModal =
          (specCopy.flags & (1u << 4u)) != 0u || specCopy.role == nve::hybrid::SurfaceRole::Sheet;
      const BOOL alwaysOnTop = (specCopy.flags & (1u << 3u)) != 0u;
      const BOOL cascade = specCopy.parentSurfaceId != 0u &&
                           (specCopy.role == nve::hybrid::SurfaceRole::Sheet ||
                            specCopy.role == nve::hybrid::SurfaceRole::FloatingPanel || isModal);
      RCTNveMacComponentView *view =
          [self.windowManager openWindowWithSurfaceId:sid
                                                title:title
                                                frame:frame
                                            styleMask:style_mask_for_spec(specCopy)
                                      parentSurfaceId:specCopy.parentSurfaceId
                                                modal:isModal
                                          alwaysOnTop:alwaysOnTop
                                         cascadeClose:cascade
                                              present:YES];
      if (view != nil) [self _attachSurfaceView:view surfaceId:sid surfaceKey:key initialProps:props];
    });
  };
  del.on_show_surface = [weakSelf](uint32_t sid, const nve::hybrid::SurfaceOpenSpec &spec,
                                   const nve::hybrid::ScreenRect &bounds, void *nsStatusItem) {
    auto specCopy = spec;
    const auto boundsCopy = bounds;
    dispatch_async(dispatch_get_main_queue(), ^{
      NveMacAppDelegate *self = weakSelf;
      if (self == nil) return;
      if (specCopy.role == nve::hybrid::SurfaceRole::AnchoredFlyout) {
        self->_flyoutSpecs[sid] = specCopy;
        const auto measuredBounds = [self _measureAndResizeFlyout:sid].value_or(boundsCopy);
        [self.windowManager showFlyoutSurfaceId:sid
                                         bounds:measuredBounds
                                     statusItem:nsStatusItem
                                  preferredEdge:static_cast<uint8_t>(specCopy.preferredEdge)];
      } else {
        [self.windowManager focusWindowWithSurfaceId:sid];
      }
    });
  };
  del.on_hibernate_surface = [weakSelf](uint32_t sid) {
    dispatch_async(dispatch_get_main_queue(), ^{
      [weakSelf.windowManager hibernateSurfaceId:sid];
    });
  };
  del.on_close_surfaces = [weakSelf](const std::vector<uint32_t> &ids) {
    auto idsCopy = ids;
    dispatch_async(dispatch_get_main_queue(), ^{
      NveMacAppDelegate *self = weakSelf;
      if (self == nil) return;
      for (uint32_t sid : idsCopy) self->_flyoutSpecs.erase(sid);
      [self.windowManager teardownSurfaceIds:idsCopy];
    });
  };
  del.on_focus_surface = [weakSelf](uint32_t sid) {
    dispatch_async(dispatch_get_main_queue(), ^{
      [weakSelf.windowManager focusWindowWithSurfaceId:sid];
    });
  };
  del.on_set_title = [weakSelf](uint32_t sid, std::string_view title) {
    std::string titleCopy(title);
    dispatch_async(dispatch_get_main_queue(), ^{
      NSString *ns = [[NSString alloc] initWithBytes:titleCopy.data() length:titleCopy.size()
                                            encoding:NSUTF8StringEncoding];
      if (ns != nil) [weakSelf.windowManager setTitle:ns forSurfaceId:sid];
    });
  };
  del.on_set_bounds = [weakSelf](uint32_t sid, const nve::hybrid::ScreenRect &b) {
    const auto boundsCopy = b;
    dispatch_async(dispatch_get_main_queue(), ^{
      NveMacAppDelegate *self = weakSelf;
      if (self == nil) return;
      if ([self.windowManager flyoutForSurfaceId:sid] != nullptr) {
        [self.windowManager setFlyoutBounds:boundsCopy forSurfaceId:sid];
      } else {
        const auto cocoa = nve::app_scene::AppleFlyoutWindow::top_left_to_cocoa_frame(boundsCopy);
        [self.windowManager setFrame:NSMakeRect(cocoa.x, cocoa.y, cocoa.width, cocoa.height)
                        forSurfaceId:sid];
      }
    });
  };
  del.on_set_state = [weakSelf](uint32_t sid, nve::hybrid::SceneState st) {
    dispatch_async(dispatch_get_main_queue(), ^{
      NveMacAppDelegate *self = weakSelf;
      if (self == nil) return;
      if (st == nve::hybrid::SceneState::Hibernated) {
        [self.windowManager hibernateSurfaceId:sid];
        return;
      }
      if (st == nve::hybrid::SceneState::Normal &&
          [self.windowManager flyoutForSurfaceId:sid] != nullptr) {
        auto it = self->_flyoutSpecs.find(sid);
        void *statusItem = nullptr;
        uint8_t edge = 0u;
        nve::hybrid::ScreenRect bounds{};
        if (it != self->_flyoutSpecs.end()) {
          edge = static_cast<uint8_t>(it->second.preferredEdge);
          bounds = [self _measureAndResizeFlyout:sid].value_or(it->second.initialBounds);
          if (self->_osModules != nullptr &&
              it->second.anchorKind == nve::hybrid::FlyoutAnchorKind::StatusItem &&
              it->second.anchorId != 0u) {
            if (auto resolved = self->_osModules->resolveStatusItemAnchor(it->second.anchorId)) {
              statusItem = resolved->ns_status_item;
            }
          }
        }
        [self.windowManager showFlyoutSurfaceId:sid
                                         bounds:bounds
                                     statusItem:statusItem
                                  preferredEdge:edge];
        return;
      }
      NSWindow *w = [self.windowManager windowForSurfaceId:sid];
      if (w == nil) return;
      if (st == nve::hybrid::SceneState::Minimized) [w miniaturize:nil];
      else if (st == nve::hybrid::SceneState::Maximized) [w zoom:nil];
      else if (st == nve::hybrid::SceneState::Normal) [w makeKeyAndOrderFront:nil];
    });
  };
  del.on_reanchor_flyout = [weakSelf](uint32_t sid, const nve::hybrid::ScreenRect &b) {
    const auto boundsCopy = b;
    dispatch_async(dispatch_get_main_queue(), ^{
      [weakSelf.windowManager setFlyoutBounds:boundsCopy forSurfaceId:sid];
    });
  };
  del.on_request_app_quit = ^{
    dispatch_async(dispatch_get_main_queue(), ^{ [NSApp terminate:nil]; });
  };
  _osModules->appScene().set_delegate(std::move(del));
}

- (void)_bootHeadlessControllerWithApi:(const NveRuntimeApi *)api {
  (void)_osModules->appScene().register_initial_surface(
      self.primarySurfaceId, "controller", NVE_WM_PRES_HEADLESS, self.initialPresence);
  [self.windowManager setAppPresence:static_cast<uint8_t>(self.initialPresence)];
  [self.windowManager openHeadlessSurfaceId:self.primarySurfaceId];

  NveRuntimeConfig cfg =
      nve::host::RuntimeSession::default_config(self.primarySurfaceId, 1.0f, 1.0f, 1.0f);
  cfg.flags = NVE_RUNTIME_FLAG_HEADLESS;
  _headlessSession = nve::host::RuntimeSession::create(api, cfg);
  if (!_headlessSession.has_value()) return;

  dispatch_source_t wakeSrc =
      dispatch_source_create(DISPATCH_SOURCE_TYPE_DATA_OR, 0, 0, dispatch_get_main_queue());
  if (wakeSrc != nil) {
    __weak NveMacAppDelegate *weakSelf = self;
    dispatch_source_set_event_handler(wakeSrc, ^{
      NveMacAppDelegate *s = weakSelf;
      if (s != nil && s->_headlessSession.has_value()) (void)s->_headlessSession->tick(0.0f);
    });
    dispatch_resume(wakeSrc);
    self.headlessWakeSource = wakeSrc;
    (void)_headlessSession->set_wake_callback(&headless_runtime_wake_cb, (__bridge void *)wakeSrc);
  }
  if (_sharedModule.valid()) {
    (void)_headlessSession->attach_module(_sharedModule.handle(), "controller");
  } else {
    (void)_headlessSession->attach_app_interface(&nve::apple::DemoApp::get_interface);
  }
  (void)_headlessSession->tick(0.0f);
}

- (void)applicationDidFinishLaunching:(NSNotification *)notification {
  (void)notification;
  const NveRuntimeApi *api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  (void)_osModules->registerAll(api);
  self.windowManager = [[NveMacWindowManager alloc] initWithAppScene:&_osModules->appScene()];
  self.primarySurfaceId = 1u;
  __weak NveMacAppDelegate *weakSelf = self;
  self.windowManager.onAppCloseRequested = ^(uint32_t sid) {
    NveMacAppDelegate *s = weakSelf;
    if (s == nil || s->_osModules == nullptr) return;
    // Pump attached surface(s) so any `EVENT_SURFACE_LIFECYCLE` subscriber sees `CloseRequested`.
    if (RCTNveMacComponentView *v = [s.windowManager componentViewForSurfaceId:sid]) [v renderNveFrame];
    if (s->_headlessSession.has_value()) (void)s->_headlessSession->tick(0.0f);
    // If no subscriber vetoed or closed synchronously, auto-confirm so standard apps still close.
    if (s->_osModules->appScene().is_surface_open(sid)) {
      try {
        s->_osModules->appScene().respondCloseRequest(NveSurfaceToken{0u, 0u}, sid, true);
      } catch (...) {
      }
    }
  };
  self.windowManager.onWindowClosed = ^(uint32_t sid) {
    NveMacAppDelegate *s = weakSelf;
    if (s != nil) s->_flyoutSpecs.erase(sid);
  };
  self.windowManager.onAllWindowsClosed = ^{
    NveMacAppDelegate *s = weakSelf;
    if (s != nil && s->_osModules != nullptr &&
        s->_osModules->appScene().should_exit_on_last_window_closed()) {
      [NSApp terminate:nil];
    }
  };
  [self _wireAppSceneDelegate];
  [self _installSignalHandlers];

  if (self.dylibPath.length > 0 && self.pairConnect.length == 0) {
    if (auto mod = nve::host::AppModule::load(api, self.dylibPath.UTF8String ?: "")) {
      _sharedModule = std::move(*mod);
    } else {
      NSLog(@"Failed to load shared NVE dylib %@", self.dylibPath);
    }
  }

  if (self.initialPresence != nve::hybrid::AppPresence::Standard && self.pairConnect.length == 0) {
    [self _bootHeadlessControllerWithApi:api];
    return;
  }

  const CGFloat initW = self.initialWidth >= 1.0 ? self.initialWidth : 640.0;
  const CGFloat initH = self.initialHeight >= 1.0 ? self.initialHeight : 420.0;
  NSString *initTitle = self.initialTitle.length > 0 ? self.initialTitle : @"NVE macOS Host Shell";
  (void)_osModules->appScene().register_initial_surface(
      self.primarySurfaceId, "main", NVE_WM_PRES_PRIMARY, nve::hybrid::AppPresence::Standard,
      static_cast<float>(initW), static_cast<float>(initH));
  RCTNveMacComponentView *rootView =
      [self.windowManager openWindowWithSurfaceId:self.primarySurfaceId
                                            title:initTitle
                                            frame:NSMakeRect(0, 0, initW, initH)
                                          present:NO];
  NSWindow *window = [self.windowManager windowForSurfaceId:self.primarySurfaceId];
  if (rootView == nil || window == nil) return;
  [window center];
  [window makeKeyAndOrderFront:nil];
  [NSApp activate];

  if (self.pairConnect.length > 0) {
    register_opted_in_plugins(rootView, _osModules.get());
    NveAppleComponentHost *host = [NveAppleComponentHost hostForRootView:rootView];
    NSError *err = nil;
    if (!host || ![host connectPairedEndpoint:self.pairConnect token:(self.pairToken ?: @"")
                                    surfaceId:self.primarySurfaceId error:&err]) {
      NSLog(@"Failed to connect paired client to %@: %@", self.pairConnect, err.localizedDescription ?: @"unknown error");
    } else {
      [self.windowManager setTitle:[NSString stringWithFormat:@"NVE macOS Host Shell (Paired: %@)", self.pairConnect]
                      forSurfaceId:self.primarySurfaceId];
    }
  } else {
    [self _attachSurfaceView:rootView surfaceId:self.primarySurfaceId surfaceKey:@"main" initialProps:nil];
    if (self.launchProps.count > 0 && ![rootView applyPropsDictionary:self.launchProps]) {
      NSLog(@"NVE dylib %@ rejected --prop values %@", self.dylibPath, self.launchProps);
    }
  }
}

- (void)applicationWillTerminate:(NSNotification *)notification {
  (void)notification;
  [self _teardownAll];
}

- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)sender {
  (void)sender;
  if (_osModules != nullptr) {
    return _osModules->appScene().should_exit_on_last_window_closed() &&
           self.windowManager.visibleWindowCount == 0u;
  }
  return self.windowManager.windowCount == 0u;
}

@end

int main(int argc, const char *argv[]) {
  @autoreleasepool {
    nve::host::LaunchOptions opts;
    std::string parseError;
    switch (nve::host::parse_launch_args(argc, argv, opts, &parseError)) {
      case nve::host::LaunchParse::Help:
        std::printf("Usage: %s %.*s\n", argv[0], static_cast<int>(nve::host::kLaunchUsage.size()),
                    nve::host::kLaunchUsage.data());
        return 0;
      case nve::host::LaunchParse::Error:
        std::fprintf(stderr, "error: %s\n", parseError.c_str());
        return 2;
      case nve::host::LaunchParse::Run:
        break;
    }

    if (opts.pair_transport.empty()) {
      if (const char *env = std::getenv("NVE_PAIR_TRANSPORT"); env != nullptr && env[0] != '\0') {
        const auto canonical = nve::host::canonical_pair_transport(env);
        if (!canonical.has_value()) {
          std::fprintf(stderr, "error: invalid --pair-transport '%s'\n", env);
          return 2;
        }
        opts.pair_transport.assign(*canonical);
        if (!opts.pair_uri.empty()) {
          const auto rewritten = nve::host::apply_pair_transport(opts.pair_uri, opts.pair_transport);
          if (!rewritten.has_value()) {
            std::fprintf(stderr, "error: invalid --pair URI for NVE_PAIR_TRANSPORT='%s'\n", env);
            return 2;
          }
          opts.pair_uri = *rewritten;
        }
      }
    }

    NSString *initialTitle = nil;
    nve::macos::apply_main_bundle_defaults(opts, &initialTitle);

    if (!opts.props.empty() && opts.dylib_path.empty()) {
      std::fprintf(stderr, "error: --prop applies to the app loaded with --dylib\n");
      return 2;
    }

    NSMutableDictionary<NSString *, id> *launchProps = [NSMutableDictionary dictionary];
    for (const auto &[k, v] : opts.props) {
      NSString *key = [[NSString alloc] initWithBytes:k.data() length:k.size() encoding:NSUTF8StringEncoding];
      NSString *val = [[NSString alloc] initWithBytes:v.data() length:v.size() encoding:NSUTF8StringEncoding];
      if (key == nil || val == nil) {
        std::fprintf(stderr, "error: --prop requires a UTF-8 key=value\n");
        return 2;
      }
      launchProps[key] = val;
    }

    const auto toNSString = [](const std::string &s) -> NSString * {
      return s.empty() ? nil : [NSString stringWithUTF8String:s.c_str()];
    };
    const auto presence = static_cast<nve::hybrid::AppPresence>(opts.presence);
    const bool regularPolicy =
        !opts.pair_uri.empty() || (presence == nve::hybrid::AppPresence::Standard);
    NSApplication *app = [NSApplication sharedApplication];
    [app setActivationPolicy:regularPolicy ? NSApplicationActivationPolicyRegular
                                           : NSApplicationActivationPolicyAccessory];
    NveMacAppDelegate *delegate = [[NveMacAppDelegate alloc] init];
    delegate.dylibPath = toNSString(opts.dylib_path);
    delegate.pairConnect = toNSString(opts.pair_uri);
    delegate.pairToken = toNSString(opts.pair_token);
    delegate.launchUrl = toNSString(opts.launch_url);
    delegate.launchProps = launchProps;
    delegate.initialTitle = initialTitle;
    delegate.initialWidth = static_cast<CGFloat>(opts.width);
    delegate.initialHeight = static_cast<CGFloat>(opts.height);
    delegate.initialPresence = presence;
    app.delegate = delegate;
    [app run];
  }
  return 0;
}
