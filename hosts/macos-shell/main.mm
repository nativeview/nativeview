#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import <dispatch/dispatch.h>
#import <nv/apple/component_host.h>
#import <nv/apple/offscreen_capture.h>
#import <nv/apple/text_layout.h>
#import <nv/apple/window_manager.h>
#import "Modules.h"
#import "Screenshot.h"
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
#import <nv/companion/apple/bridge.h>
#endif
#ifdef NV_HAS_UPDATER
#include <nv/updater/host.hpp>
#endif

#include <nv/apple/demo_app.hpp>
#include <nv/os_modules/apple_app_scene_wiring.hpp>

#include <nv/host/hot_reload_session.hpp>
#include <nv/host/launch_options.hpp>
#include <nv/host/platform/macos_fast_launch.h>
#include <nv/host/runtime_session.hpp>
#if defined(NV_STATIC_APP) && NV_STATIC_APP
extern "C" const void *nv_get_interface(uint32_t interface_id);
#endif

#include <algorithm>
#include <csignal>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <future>
#include <memory>
#include <optional>
#include <unordered_map>

extern "C" bool nv_macos_maybe_auto_install_from_dmg(void);

namespace {

void register_opted_in_plugins(NvAppKitSurfaceView *rootView, nv::macos::DirectOsModules *osModules) {
  if (rootView != nil && osModules != nullptr) {
    nv::host_modules::register_view_plugins(rootView, osModules->optionalModules());
  }
}

#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
void register_companion_plugins(void *view, void *ctx) {
  register_opted_in_plugins((__bridge NvAppKitSurfaceView *)view, static_cast<nv::macos::DirectOsModules *>(ctx));
}
#endif

void headless_runtime_wake_cb(void *ctx) {
  if (ctx == nullptr) return;
  dispatch_source_t source = (__bridge dispatch_source_t)ctx;
  dispatch_source_merge_data(source, 1u);
}

}  // namespace

@interface NvMacAppDelegate : NSObject <NSApplicationDelegate>
@property (nonatomic, copy, nullable) NSString *dylibPath;
@property (nonatomic, copy, nullable) NSString *pairConnect;
@property (nonatomic, copy, nullable) NSString *pairToken;
@property (nonatomic, copy, nullable) NSString *launchUrl;
@property (nonatomic, copy, nullable) NSString *wsUrl;
@property (nonatomic, copy, nullable) NSDictionary<NSString *, id> *launchProps;
@property (nonatomic, copy, nullable) NSString *initialTitle;
@property (nonatomic, assign) CGFloat initialWidth;
@property (nonatomic, assign) CGFloat initialHeight;
@property (nonatomic, assign) nv::hybrid::AppPresence initialPresence;
@property (nonatomic, strong) NvMacWindowManager *windowManager;
@property (nonatomic, assign) uint32_t primarySurfaceId;
@property (nonatomic, strong, nullable) dispatch_source_t sigintSource;
@property (nonatomic, strong, nullable) dispatch_source_t sigtermSource;
@property (nonatomic, strong, nullable) dispatch_source_t headlessWakeSource;
- (void)setPendingModule:(std::future<std::optional<nv::host::AppModule>>)pendingModule;
- (void)setFastLaunchHandle:(NvMacosFastLaunchHandle)handle frame0:(nv::apple::Frame0Cache)frame0;
@end

@implementation NvMacAppDelegate {
  std::unique_ptr<nv::macos::DirectOsModules> _osModules;
  std::future<std::optional<nv::host::AppModule>> _pendingModule;
  nv::host::AppModule _sharedModule;
  std::optional<nv::host::RuntimeSession> _headlessSession;
  std::shared_ptr<std::atomic<bool>> _hotReloadAlive;
  std::unique_ptr<nv::host::HotReloadClient> _hotReload;
  std::unordered_map<uint32_t, nv::hybrid::SurfaceOpenSpec> _flyoutSpecs;
  NvMacosFastLaunchHandle _fastLaunch;
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
  BOOL _launchFinished;
#endif
  BOOL _primaryBooted;
  BOOL _frame0Saved;
  nv::apple::Frame0Cache _frame0;
}

- (void)setPendingModule:(std::future<std::optional<nv::host::AppModule>>)pendingModule { _pendingModule = std::move(pendingModule); }
- (void)setFastLaunchHandle:(NvMacosFastLaunchHandle)handle frame0:(nv::apple::Frame0Cache)frame0 {
  _fastLaunch = handle;
  _frame0 = std::move(frame0);
}

- (void)_deliverUrl:(nullable NSString *)url {
  if (url.length == 0) return;
  if (_osModules == nullptr) _osModules = std::make_unique<nv::macos::DirectOsModules>();
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
  const bool preAttach = !_launchFinished && self.dylibPath.length == 0 &&
                         (self.initialPresence == nv::hybrid::AppPresence::Standard || self.pairConnect.length > 0) &&
                         nv_companion_apple_should_attach_for_pair(self.pairConnect);
  if (nv_companion_apple_route_url(url, preAttach)) return;
#endif
  if (const char *utf8 = url.UTF8String; utf8 != nullptr) (void)_osModules->linking().handleIncomingUrl(utf8);
}

- (void)applicationWillFinishLaunching:(NSNotification *)notification {
  (void)notification;
  nv_macos_fast_launch_trace(_fastLaunch, "will_finish_launching");
  if (_osModules == nullptr) _osModules = std::make_unique<nv::macos::DirectOsModules>();
  [self _deliverUrl:self.launchUrl];
  const bool isStandardWindow =
      self.initialPresence == nv::hybrid::AppPresence::Standard || self.pairConnect.length > 0;
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION && !(defined(NV_STATIC_APP_LINKED) && NV_STATIC_APP_LINKED) && !(defined(NV_STATIC_APP) && NV_STATIC_APP)
  const bool deferForColdUrls = (self.dylibPath.length == 0);
#else
  NSAppleEventDescriptor *ae = [[NSAppleEventManager sharedAppleEventManager] currentAppleEvent];
  const AEEventID eid = ae != nil ? ae.eventID : 0u;
  const bool deferForColdUrls = (eid == 0x4755524Cu /* kAEGetURL */ || eid == 0x6F646F63u /* kAEOpenDocuments */);
#endif
  if (isStandardWindow && !deferForColdUrls && nv_macos_fast_launch_is_enabled(_fastLaunch)) {
    const NvRuntimeApi *api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    [self _setupWindowManagerWithApi:api];
    [self _bootPrimaryWindowWithApi:api];
    _primaryBooted = YES;
  }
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
}

- (void)_cancelSignalSources {
  if (self.headlessWakeSource != nil) { dispatch_source_cancel(self.headlessWakeSource); self.headlessWakeSource = nil; }
  if (self.sigintSource != nil) { dispatch_source_cancel(self.sigintSource); self.sigintSource = nil; }
  if (self.sigtermSource != nil) { dispatch_source_cancel(self.sigtermSource); self.sigtermSource = nil; }
}

- (void)_teardownAll {
  if (_hotReloadAlive) _hotReloadAlive->store(false, std::memory_order_release);
  _hotReload.reset();
  if (_headlessSession.has_value()) {
    (void)_headlessSession->clear_wake_callback();
    _headlessSession.reset();
  }
  [self _cancelSignalSources];
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
  nv_companion_apple_teardown();
#endif
  _flyoutSpecs.clear();
  @autoreleasepool { [self.windowManager closeAllWindows]; self.windowManager = nil; }
  if (_pendingModule.valid()) (void)_pendingModule.get();
  _sharedModule.reset();
  _osModules.reset();
  nv_macos_fast_launch_destroy(_fastLaunch);
  _fastLaunch = nullptr;
}

- (void)dealloc { [self _teardownAll]; }

- (void)_resolvePendingModuleWithApi:(const NvRuntimeApi *)api {
#ifdef NV_HAS_UPDATER
  if (!_sharedModule.valid() && self.pairConnect.length == 0) {
    if (NvGetInterfaceFn otaIface = nv::updater::load_ota_app_interface()) {
      if (auto mod = nv::host::AppModule::from_interface(api, otaIface); mod && mod->valid() && nv::updater::commit_prepared_ota_boot()) _sharedModule = std::move(*mod);
      else { nv::updater::abort_prepared_ota_boot(); NSLog(@"Failed to initialize OTA guest module; falling back to bundled app"); }
    }
  }
#endif
  if (_sharedModule.valid()) {
    if (_pendingModule.valid()) (void)_pendingModule.get();
    return;
  }
  if (_pendingModule.valid()) {
    if (auto mod = _pendingModule.get()) _sharedModule = std::move(*mod);
    else NSLog(@"Failed to load shared NV dylib %@", self.dylibPath);
  } else if (self.dylibPath.length > 0 && self.pairConnect.length == 0) {
    if (auto mod = nv::host::AppModule::load(api, self.dylibPath.UTF8String ?: "")) _sharedModule = std::move(*mod);
    else NSLog(@"Failed to load shared NV dylib %@", self.dylibPath);
  }
#if defined(NV_STATIC_APP) && NV_STATIC_APP
  if (!_sharedModule.valid() && self.dylibPath.length == 0 && self.pairConnect.length == 0) {
    if (auto mod = nv::host::AppModule::from_interface(api, &nv_get_interface)) _sharedModule = std::move(*mod);
    else NSLog(@"Failed to initialize static NV app module");
  }
#endif
}

- (nv::apple::Frame0Look)_lookOfView:(NvAppKitSurfaceView *)view window:(NSWindow *)window {
  return nv::macos::first_window_look(view.bounds.size, window.backingScaleFactor,
                                      nv::macos::appearance_is_dark(window.effectiveAppearance) == YES);
}

- (void)_saveFrame0ForPrimaryIfNeeded {
  if (_frame0Saved) return;
  NvAppKitSurfaceView *rootView = [self.windowManager componentViewForSurfaceId:self.primarySurfaceId];
  NSWindow *win = [self.windowManager windowForSurfaceId:self.primarySurfaceId];
  const auto look = [self _lookOfView:rootView window:win];
  if (!_frame0.opened_as(look)) return;
  const auto key = _frame0.save([NvAppleComponentHost hostForRootView:rootView], look);
  if (!key) return;
  (void)nv::apple::save_view_frame0_snapshot(_frame0.path(), rootView, win, static_cast<float>(look.scale),
                                             key->app_build_id, key->env_hash, look.dark);
  _frame0Saved = YES;
}

- (void)_attachSurfaceView:(NvAppKitSurfaceView *)rootView
                 surfaceId:(uint32_t)surfaceId
                surfaceKey:(NSString *)surfaceKey
              initialProps:(nullable NSData *)initialProps
               launchProps:(nullable NSDictionary<NSString *, id> *)launchProps {
  register_opted_in_plugins(rootView, _osModules.get());
  const NvRuntimeApi *api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  NSString *staticSymbol = nil;
  NvGetInterfaceFn fallbackIface = nullptr;
  if (!_sharedModule.valid() && self.dylibPath.length == 0) {
#if defined(NV_STATIC_APP_LINKED) && NV_STATIC_APP_LINKED
    staticSymbol = @"nv_get_interface";
#else
    fallbackIface = &nv::apple::DemoApp::get_interface;
#endif
  }
  BOOL propsRejected = NO;
  NSError *err = nil;
  if (!nv::macos::attach_surface_with_props(
          rootView, api, _sharedModule.valid() ? _sharedModule.handle() : nullptr, surfaceId,
          surfaceKey, initialProps, launchProps, staticSymbol, fallbackIface, &propsRejected, &err)) {
    if (_sharedModule.valid() || staticSymbol != nil) {
      NSLog(@"Failed to attach NV app for surface %u (%@): %@",
            surfaceId, surfaceKey, err.localizedDescription ?: @"unknown error");
    }
  } else if (propsRejected) {
    NSLog(@"NV app %@ rejected --prop values %@", self.dylibPath ?: @"(in-process)", launchProps);
  }
}

- (void)_wireAppSceneDelegate {
  __weak NvMacAppDelegate *weakSelf = self;
  auto resolveAnchor = [weakSelf](uint32_t tray_id) -> std::optional<nv::app_scene::StatusItemAnchor> {
    NvMacAppDelegate *s = weakSelf;
    if (s == nil || s->_osModules == nullptr) return std::nullopt;
    return s->_osModules->resolveStatusItemAnchor(tray_id);
  };
  auto measureFlyout = [weakSelf](uint32_t sid, const nv::hybrid::SurfaceOpenSpec &spec)
      -> std::optional<nv::hybrid::ScreenRect> {
    NvMacAppDelegate *self = weakSelf;
    if (self == nil || self->_osModules == nullptr) return std::nullopt;
    self->_flyoutSpecs[sid] = spec;
    return nv::os_modules::measure_and_resize_apple_flyout(
        self.windowManager, self->_osModules->appScene(), self->_flyoutSpecs, sid);
  };
  auto openSurface = [weakSelf](uint32_t sid, const nv::hybrid::SurfaceOpenSpec &spec,
                                const nv::hybrid::ScreenRect &bounds, void *nsStatusItem) {
    auto specCopy = spec;
    const auto boundsCopy = bounds;
    dispatch_async(dispatch_get_main_queue(), ^{
      NvMacAppDelegate *self = weakSelf;
      if (self == nil || self->_osModules == nullptr) return;
      NSString *key = [NSString stringWithUTF8String:specCopy.surfaceKey.c_str()] ?: @"surface";
      NSData *props = specCopy.initialProps.empty()
                          ? nil
                          : [NSData dataWithBytes:specCopy.initialProps.data()
                                           length:specCopy.initialProps.size()];
      if (specCopy.role == nv::hybrid::SurfaceRole::AnchoredFlyout) {
        self->_flyoutSpecs[sid] = specCopy;
        NvAppKitSurfaceView *view = nv::os_modules::open_apple_app_scene_flyout(
            self.windowManager, sid, self->_osModules->appScene().raw_apple_core(),
            specCopy, boundsCopy, nsStatusItem, NO);
        if (view == nil) return;
        if (specCopy.dismiss == nv::hybrid::DismissPolicy::Transient) {
          view.onUnconsumedEscape = ^{
            NvMacAppDelegate *s = weakSelf;
            if (s != nil && s->_osModules != nullptr) {
              s->_osModules->appScene().handle_transient_dismiss(sid, true);
            }
          };
        }
        [self _attachSurfaceView:view surfaceId:sid surfaceKey:key initialProps:props launchProps:nil];
        if (NvAppleComponentHost *host = [NvAppleComponentHost hostForRootView:view]) {
          host.onIntrinsicSizeInvalidated = ^{
            NvMacAppDelegate *s = weakSelf;
            if (s != nil && s->_osModules != nullptr) {
              (void)nv::os_modules::measure_and_resize_apple_flyout(
                  s.windowManager, s->_osModules->appScene(), s->_flyoutSpecs, sid);
            }
          };
        }
        const auto measuredBounds = nv::os_modules::measure_and_resize_apple_flyout(
            self.windowManager, self->_osModules->appScene(), self->_flyoutSpecs, sid).value_or(boundsCopy);
        [self.windowManager showFlyoutSurfaceId:sid
                                         bounds:nv::os_modules::to_wm_rect(measuredBounds)
                                     statusItem:nsStatusItem
                                  preferredEdge:static_cast<uint8_t>(specCopy.preferredEdge)];
        return;
      }
      NSString *title = [NSString stringWithUTF8String:specCopy.title.c_str()] ?: @"NV";
      const auto cocoa = nv::app_scene::AppleFlyoutWindow::top_left_to_cocoa_frame(boundsCopy);
      const NSRect frame = NSMakeRect(cocoa.x, cocoa.y, cocoa.width, cocoa.height);
      const BOOL isModal =
          (specCopy.flags & (1u << 4u)) != 0u || specCopy.role == nv::hybrid::SurfaceRole::Sheet;
      const BOOL alwaysOnTop = (specCopy.flags & (1u << 3u)) != 0u;
      const BOOL cascade = specCopy.parentSurfaceId != 0u &&
                           (specCopy.role == nv::hybrid::SurfaceRole::Sheet ||
                            specCopy.role == nv::hybrid::SurfaceRole::FloatingPanel || isModal);
      NvAppKitSurfaceView *view =
          [self.windowManager openWindowWithSurfaceId:sid
                                                title:title
                                                frame:frame
                                            styleMask:nv::os_modules::apple_style_mask_for_spec(specCopy)
                                      parentSurfaceId:specCopy.parentSurfaceId
                                                modal:isModal
                                          alwaysOnTop:alwaysOnTop
                                         cascadeClose:cascade
                                              present:YES];
      if (view != nil) [self _attachSurfaceView:view surfaceId:sid surfaceKey:key initialProps:props launchProps:nil];
    });
  };
  auto eraseSpec = [weakSelf](uint32_t sid) {
    if (NvMacAppDelegate *s = weakSelf) s->_flyoutSpecs.erase(sid);
  };
  auto lookupSpec = [weakSelf](uint32_t sid) -> std::optional<nv::hybrid::SurfaceOpenSpec> {
    NvMacAppDelegate *s = weakSelf;
    if (s == nil) return std::nullopt;
    auto it = s->_flyoutSpecs.find(sid);
    return it != s->_flyoutSpecs.end() ? std::optional(it->second) : std::nullopt;
  };
  nv::os_modules::wire_apple_app_scene_delegate(
      _osModules->appScene(), self.windowManager,
      std::move(resolveAnchor), std::move(openSurface), std::move(measureFlyout),
      std::move(eraseSpec), std::move(lookupSpec));
}

- (void)_bootHeadlessControllerWithApi:(const NvRuntimeApi *)api {
  (void)_osModules->appScene().register_initial_surface(
      self.primarySurfaceId, "controller", NV_WM_PRES_HEADLESS, self.initialPresence);
  [self.windowManager setAppPresence:static_cast<uint8_t>(self.initialPresence)];
  [self.windowManager openHeadlessSurfaceId:self.primarySurfaceId];

  NvRuntimeConfig cfg =
      nv::host::RuntimeSession::default_config(self.primarySurfaceId, 1.0f, 1.0f, 1.0f);
  cfg.flags = NV_RUNTIME_FLAG_HEADLESS;
  _headlessSession = nv::host::RuntimeSession::create(api, cfg);
  if (!_headlessSession.has_value()) return;

  dispatch_source_t wakeSrc =
      dispatch_source_create(DISPATCH_SOURCE_TYPE_DATA_OR, 0, 0, dispatch_get_main_queue());
  if (wakeSrc != nil) {
    __weak NvMacAppDelegate *weakSelf = self;
    dispatch_source_set_event_handler(wakeSrc, ^{
      NvMacAppDelegate *s = weakSelf;
      if (s != nil && s->_headlessSession.has_value()) (void)s->_headlessSession->tick(0.0f);
    });
    dispatch_resume(wakeSrc);
    self.headlessWakeSource = wakeSrc;
    (void)_headlessSession->set_wake_callback(&headless_runtime_wake_cb, (__bridge void *)wakeSrc);
  }
  if (_sharedModule.valid()) {
    (void)_headlessSession->attach_module(_sharedModule.handle(), "controller");
  } else {
#if defined(NV_STATIC_APP_LINKED) && NV_STATIC_APP_LINKED
    (void)_headlessSession->load_app_module_symbol("", "nv_get_interface", false);
#else
    (void)_headlessSession->attach_app_interface(&nv::apple::DemoApp::get_interface);
#endif
  }
  (void)_headlessSession->tick(0.0f);
}

- (void)_startHotReloadIfConfigured {
  _hotReloadAlive = std::make_shared<std::atomic<bool>>(true);
  _hotReload = nv::macos_shell::make_hot_reload_client(
      self.wsUrl, self.windowManager, self.primarySurfaceId, &_sharedModule, &_headlessSession,
      self.launchProps, _hotReloadAlive, &_hotReload);
}

- (void)_setupWindowManagerWithApi:(const NvRuntimeApi *)api {
  (void)_osModules->registerAll(api);
  self.windowManager = [[NvMacWindowManager alloc]
      initWithPolicyBridge:nv::os_modules::make_apple_window_policy_bridge(_osModules->appScene())];
  self.primarySurfaceId = 1u;
  __weak NvMacAppDelegate *weakSelf = self;
  self.windowManager.onAppCloseRequested = ^(uint32_t sid) {
    NvMacAppDelegate *s = weakSelf;
    if (s == nil || s->_osModules == nullptr) return;
    if (NvAppKitSurfaceView *v = [s.windowManager componentViewForSurfaceId:sid]) [v renderNvFrame];
    if (s->_headlessSession.has_value()) (void)s->_headlessSession->tick(0.0f);
    if (s->_osModules->appScene().is_surface_open(sid)) {
      if (sid == s.primarySurfaceId) [s _saveFrame0ForPrimaryIfNeeded];
      try {
        s->_osModules->appScene().respondCloseRequest(NvSurfaceToken{0u, 0u}, sid, true);
      } catch (...) {
      }
    }
  };
  self.windowManager.onWindowClosed = ^(uint32_t sid) {
    if (NvMacAppDelegate *s = weakSelf) s->_flyoutSpecs.erase(sid);
  };
  self.windowManager.onAllWindowsClosed = ^{
    NvMacAppDelegate *s = weakSelf;
    if (s != nil && s->_osModules != nullptr &&
        s->_osModules->appScene().should_exit_on_last_window_closed()) {
      [NSApp terminate:nil];
    }
  };
  [self _wireAppSceneDelegate];
  [self _installSignalHandlers];
}

- (void)_bootPrimaryWindowWithApi:(const NvRuntimeApi *)api {
  const CGFloat initW = self.initialWidth >= 1.0 ? self.initialWidth : 640.0;
  const CGFloat initH = self.initialHeight >= 1.0 ? self.initialHeight : 420.0;
  NSString *initTitle = self.initialTitle.length > 0 ? self.initialTitle : @"NV macOS Host Shell";
  (void)_osModules->appScene().register_initial_surface(
      self.primarySurfaceId, "main", NV_WM_PRES_PRIMARY, nv::hybrid::AppPresence::Standard,
      static_cast<float>(initW), static_cast<float>(initH));
  const NvMacosFastLaunchRect planned = nv_macos_fast_launch_planned_rect(_fastLaunch);
  const NSRect contentRect = planned.valid
      ? NSMakeRect(planned.content_x, planned.content_y, planned.content_w, planned.content_h)
      : NSMakeRect(0, 0, initW, initH);
  NvAppKitSurfaceView *rootView =
      [self.windowManager openWindowWithSurfaceId:self.primarySurfaceId
                                            title:initTitle
                                            frame:contentRect
                                          present:NO];
  NSWindow *window = [self.windowManager windowForSurfaceId:self.primarySurfaceId];
  if (rootView == nil || window == nil) {
    nv_macos_fast_launch_handoff(_fastLaunch, nullptr, false);
    return;
  }
  if (!planned.valid) [window center];
  nv_macos_fast_launch_prepare_window(_fastLaunch, (__bridge void *)window);
  nv::macos::attach_splash_window((__bridge void *)window);

  __block BOOL windowPresented = NO;
  void (^presentWindow)(void) = ^{
    if (!windowPresented) {
      windowPresented = YES;
      [rootView layoutSubtreeIfNeeded];
      [window displayIfNeeded];
      [CATransaction flush];
      nv_macos_fast_launch_handoff(self->_fastLaunch, (__bridge void *)window, true);
    }
  };

#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION && !(defined(NV_STATIC_APP_LINKED) && NV_STATIC_APP_LINKED) && !(defined(NV_STATIC_APP) && NV_STATIC_APP)
  if (self.dylibPath.length == 0 && nv_companion_apple_should_attach_for_pair(self.pairConnect)) {
    register_opted_in_plugins(rootView, _osModules.get());
    (void)nv_companion_apple_macos_try_attach((__bridge void *)rootView, self.primarySurfaceId,
                                              self.pairConnect, &register_companion_plugins,
                                              _osModules.get());
    presentWindow();
    nv::macos::notify_splash_first_frame();
  } else
#endif
  if (self.pairConnect.length > 0) {
    register_opted_in_plugins(rootView, _osModules.get());
    NvAppleComponentHost *host = [NvAppleComponentHost hostForRootView:rootView];
    NSError *err = nil;
    if (!host || ![host connectPairedEndpoint:self.pairConnect token:(self.pairToken ?: @"")
                                    surfaceId:self.primarySurfaceId error:&err]) {
      NSLog(@"Failed to connect paired client to %@: %@", self.pairConnect, err.localizedDescription ?: @"unknown error");
    } else {
      [self.windowManager setTitle:[NSString stringWithFormat:@"NV macOS Host Shell (Paired: %@)", self.pairConnect]
                      forSurfaceId:self.primarySurfaceId];
    }
    presentWindow();
    nv::macos::notify_splash_first_frame();
  } else {
    if (_frame0.enabled()) {
      [rootView propagateBoundsToNvHost];
      if (_frame0.boot([NvAppleComponentHost hostForRootView:rootView], [self _lookOfView:rootView window:window]) &&
          !planned.skylight_active) {
        presentWindow();
      }
    }
    [self _resolvePendingModuleWithApi:api];
    [self _attachSurfaceView:rootView
                   surfaceId:self.primarySurfaceId
                  surfaceKey:@"main"
                initialProps:nil
                 launchProps:self.launchProps];
    presentWindow();
    nv::macos::notify_splash_first_frame();
  }
}

- (void)applicationDidFinishLaunching:(NSNotification *)notification {
  (void)notification;
  nv_macos_fast_launch_trace(_fastLaunch, "did_finish_launching");
  if (!_primaryBooted) {
    const NvRuntimeApi *api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    [self _setupWindowManagerWithApi:api];
    if (self.initialPresence != nv::hybrid::AppPresence::Standard && self.pairConnect.length == 0) {
      [self _resolvePendingModuleWithApi:api];
      [self _bootHeadlessControllerWithApi:api];
    } else {
      [self _bootPrimaryWindowWithApi:api];
    }
    _primaryBooted = YES;
  }
  nv_macos_fast_launch_complete_deferred_init(_fastLaunch);
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
  _launchFinished = YES;
#endif
  [self _startHotReloadIfConfigured];
}

- (void)applicationWillTerminate:(NSNotification *)notification {
  (void)notification;
  [self _saveFrame0ForPrimaryIfNeeded];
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
  const uint64_t processStartNs = nv_macos_fast_launch_now_ns();
  @autoreleasepool {
    nv::host::LaunchOptions opts;
    std::string parseError;
    switch (nv::host::parse_launch_args(argc, argv, opts, &parseError)) {
      case nv::host::LaunchParse::Help:
        std::printf("Usage: %s %.*s\n", argv[0], static_cast<int>(nv::host::kLaunchUsage.size()),
                    nv::host::kLaunchUsage.data());
        return 0;
      case nv::host::LaunchParse::Error:
        std::fprintf(stderr, "error: %s\n", parseError.c_str());
        return 2;
      case nv::host::LaunchParse::Run:
        break;
    }

    NSString *initialTitle = nil;
    nv::macos::apply_main_bundle_defaults(opts, &initialTitle);
#ifdef NV_HAS_UPDATER
    nv::updater::boot_and_log(opts.dylib_path, "nv-macos-shell");
#endif
    nv::apple::prewarm_text_stack_async();
    if (opts.screenshot_path.empty() && nv_macos_maybe_auto_install_from_dmg()) {
      return 0;
    }
    nv::host::apply_launch_theme_env(opts);

    NSMutableDictionary<NSString *, id> *launchProps =
        nv::macos_shell::prepare_launch_props_and_transport(opts);
    if (launchProps == nil) return 2;

    if (!opts.screenshot_path.empty()) {
      return nv::macos_shell::run_headless_screenshot(opts, launchProps);
    }

    const auto toNSString = [](const std::string &s) -> NSString * {
      return s.empty() ? nil : [NSString stringWithUTF8String:s.c_str()];
    };
    std::future<std::optional<nv::host::AppModule>> pendingModule;
    bool otaPrecedence = false;
#ifdef NV_HAS_UPDATER
    otaPrecedence = nv::updater::active_boot_slot().is_ota_slot;
#endif
    if (!otaPrecedence && !opts.dylib_path.empty() && opts.pair_uri.empty()) {
      const NvRuntimeApi *api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
      std::string dylibCopy = opts.dylib_path;
      auto promise = std::make_shared<std::promise<std::optional<nv::host::AppModule>>>();
      pendingModule = promise->get_future();
      dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        promise->set_value(nv::host::AppModule::load(api, dylibCopy));
      });
    }
    const auto presence = static_cast<nv::hybrid::AppPresence>(opts.presence);
    const bool regularPolicy =
        !opts.pair_uri.empty() || (presence == nv::hybrid::AppPresence::Standard);
    NvMacosFastLaunchConfig fastCfg{
        .content_width = opts.width,
        .content_height = opts.height,
        .disable_fast_launch = static_cast<uint8_t>(opts.disable_fast_launch ? 1u : 0u),
        .headless = static_cast<uint8_t>(regularPolicy ? 0u : 1u),
        .theme = static_cast<uint8_t>(opts.theme == "dark" ? NV_MACOS_FAST_LAUNCH_THEME_DARK
                                      : opts.theme == "light" ? NV_MACOS_FAST_LAUNCH_THEME_LIGHT
                                                              : NV_MACOS_FAST_LAUNCH_THEME_SYSTEM),
        .process_start_ns = processStartNs,
    };
    nv::apple::Frame0Cache frame0(opts.pair_uri.empty() ? toNSString(opts.frame0_path) : nil, toNSString(opts.dylib_path), launchProps);
    if (const auto key = frame0.enabled() ? frame0.key(nv::macos::first_window_look(CGSizeMake(opts.width, opts.height), nv_macos_fast_launch_primary_scale(), nv_macos_fast_launch_resolve_dark(fastCfg.theme))) : std::nullopt) {
      fastCfg.frame0_path = reinterpret_cast<const uint8_t*>(opts.frame0_path.c_str()); fastCfg.app_build_id = key->app_build_id; fastCfg.env_hash = key->env_hash;
    }
    NvMacosFastLaunchHandle fastLaunch = nv_macos_fast_launch_begin(&fastCfg);

    NSApplication *app = [NSApplication sharedApplication];
    nv_macos_fast_launch_trace(fastLaunch, "shared_application");
    nv::macos_shell::apply_launch_appearance(opts);
    [app setActivationPolicy:regularPolicy ? NSApplicationActivationPolicyRegular : NSApplicationActivationPolicyAccessory];
    NvMacAppDelegate *delegate = [[NvMacAppDelegate alloc] init];
    delegate.dylibPath = toNSString(opts.dylib_path); delegate.pairConnect = toNSString(opts.pair_uri); delegate.pairToken = toNSString(opts.pair_token);
    delegate.launchUrl = toNSString(opts.launch_url); delegate.wsUrl = opts.no_ws ? nil : toNSString(opts.ws_url); delegate.launchProps = launchProps;
    delegate.initialTitle = initialTitle; delegate.initialWidth = static_cast<CGFloat>(opts.width); delegate.initialHeight = static_cast<CGFloat>(opts.height);
    delegate.initialPresence = presence; [delegate setPendingModule:std::move(pendingModule)];
    [delegate setFastLaunchHandle:fastLaunch frame0:std::move(frame0)];
    app.delegate = delegate; [app run];
  }
  return 0;
}
