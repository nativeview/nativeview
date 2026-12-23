#import <UIKit/UIKit.h>
#import <dispatch/dispatch.h>

#import "OsModules.h"
#import "RCTNvComponentView.h"
#import <nv/apple/component_host.h>
#import <nv/apple/text_layout.h>
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
#import <nv/companion/apple/bridge.h>
#endif
#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE
#import "e2e/probe.h"
#endif

#include <nv/host/runtime_session.hpp>

#include <atomic>
#include <cstdint>
#include <future>
#include <memory>
#include <optional>
#include <string>
#if defined(NV_STATIC_APP) && NV_STATIC_APP
extern "C" const void *nv_get_interface(uint32_t interface_id);
#endif

namespace {

void register_opted_in_plugins(NvUiKitSurfaceView *componentView) {
  (void)componentView;
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
  nv::ios::register_view_plugins(componentView);
#endif
}

#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
void register_companion_plugins(void *view, void *) {
  register_opted_in_plugins((__bridge NvUiKitSurfaceView *)view);
}
#endif

std::atomic<uint32_t> gNextIosSurfaceId{1u};

uint32_t NvAllocateIosSurfaceId(void) {
  uint32_t id = gNextIosSurfaceId.fetch_add(1u, std::memory_order_relaxed);
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
  while (id == 0u || id == NV_COMPANION_APPLE_DEV_SHEET_SURFACE_ID)
    id = gNextIosSurfaceId.fetch_add(1u, std::memory_order_relaxed);
#endif
  return id;
}

NSString * _Nullable NvResolveAppDylibPath(void) { return nv::ios::resolve_app_dylib_path(); }

struct NvIosPairConfig {
  NSString * _Nullable endpoint;
  NSString * _Nullable token;
  NSString * _Nullable transport;
};

NvIosPairConfig NvPairConfigFromCpp(const nv::apple::PairUrlConfig &src) {
  return {nv::apple::nsstring_or_nil_from_utf8(src.endpoint),
          nv::apple::nsstring_or_nil_from_utf8(src.token),
          nv::apple::nsstring_or_nil_from_utf8(src.transport)};
}

NvIosPairConfig NvParsePairURL(NSURL * _Nullable url) {
  if (url == nil) return {};
  const auto parsed = nv::apple::parse_pair_url(url.absoluteString.UTF8String ?: "");
  return parsed ? NvPairConfigFromCpp(*parsed) : NvIosPairConfig{};
}

#if (defined(NV_STATIC_APP) && NV_STATIC_APP) || (defined(NV_STATIC_APP_LINKED) && NV_STATIC_APP_LINKED)
constexpr bool kStaticAppLinked = true;
#else
constexpr bool kStaticAppLinked = false;
#endif

constexpr bool NvIsStaticAppLinked(void) noexcept { return kStaticAppLinked; }

bool NvIsE2EProbeEnabled(void) noexcept {
#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE
  return nv::ios::e2e::is_probe_enabled();
#else
  return false;
#endif
}

[[maybe_unused]] bool NvShouldUseCompanionForLaunch(void) {
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
  return !kStaticAppLinked && !NvIsE2EProbeEnabled() && NvResolveAppDylibPath().length == 0;
#else
  return false;
#endif
}

NvIosPairConfig NvResolveLaunchPairConfig(void) {
  // In Companion or static-app mode never fall back to stale saved `NvLastPairURI` in `NSUserDefaults`.
  const bool allowSaved =
      !NvIsStaticAppLinked() && (NvResolveAppDylibPath().length == 0) && !NvShouldUseCompanionForLaunch();
  return NvPairConfigFromCpp(nv::apple::resolve_launch_pair_config(allowSaved));
}

}  // namespace

@class NvIosAppDelegate;

@interface NvIosRootViewController : UIViewController
@property (nonatomic, assign) uint32_t surfaceId;
@property (nonatomic, strong) RCTNvComponentView *componentView;
@property (nonatomic, strong, nullable) UIStackView *errorStack;
@property (nonatomic, strong, nullable) UITextView *errorTextView;
@property (nonatomic, copy, nullable) NSString *pairEndpoint;
@property (nonatomic, copy, nullable) NSString *pairToken;
@property (nonatomic, copy, nullable) NSString *pairTransport;
@property (nonatomic, assign) CGSize initialViewportSize;
@property (nonatomic, assign) UIEdgeInsets initialSafeAreaInsets;
@property (nonatomic, assign) CGFloat initialDisplayScale;
@property (nonatomic, assign) BOOL initialDarkMode;
@property (nonatomic, copy, nullable) NSString *initialContentSizeCategory;
@property (nonatomic, assign) BOOL didAttemptLoad;
- (instancetype)initWithSurfaceId:(uint32_t)surfaceId;
- (void)applyPairURL:(NSURL *)url;
- (void)disconnectPairedIfNeeded;
- (void)saveFrame0IfNeeded;
- (void)teardownSurface;
@end

@class NvIosSceneDelegate;

@interface NvIosAppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, readonly) NSUInteger activeSceneCount;
- (uint32_t)registerSceneDelegate:(NvIosSceneDelegate *)sceneDelegate
                       forSession:(UISceneSession *)session;
- (void)unregisterSceneForSurfaceId:(uint32_t)surfaceId session:(UISceneSession *)session;
- (nullable NvIosSceneDelegate *)sceneDelegateForSurfaceId:(uint32_t)surfaceId;
- (NSArray<NSNumber *> *)activeSurfaceIds;
- (nullable NvModuleHandle)resolvePreloadedModule;
@end

@implementation NvIosRootViewController

- (instancetype)initWithSurfaceId:(uint32_t)surfaceId {
  if ((self = [super initWithNibName:nil bundle:nil])) {
    _surfaceId = surfaceId > 0u ? surfaceId : NvAllocateIosSurfaceId();
  }
  return self;
}

// Status bar: the app's `color_scheme` fact (else the OS). Shell surfaces follow the OS appearance.
- (UIStatusBarStyle)preferredStatusBarStyle { return self.componentView.nvHost.preferredStatusBarStyle; }

- (void)viewDidLoad {
  [super viewDidLoad];
  if (self.surfaceId == 0u) self.surfaceId = NvAllocateIosSurfaceId();
  self.view.backgroundColor = UIColor.systemBackgroundColor;
  if (self.pairEndpoint.length == 0) {
    const NvIosPairConfig launchPair = NvResolveLaunchPairConfig();
    self.pairEndpoint = launchPair.endpoint;
    self.pairToken = launchPair.token;
    if (self.pairTransport.length == 0) self.pairTransport = launchPair.transport;
  }

  CGRect initialFrame = CGRectZero;
  if (self.initialViewportSize.width > 0.0 && self.initialViewportSize.height > 0.0) {
    initialFrame = CGRectMake(0.0, 0.0, self.initialViewportSize.width, self.initialViewportSize.height);
  } else if (CGRectGetWidth(self.view.bounds) > 0.0 && CGRectGetHeight(self.view.bounds) > 0.0) {
    initialFrame = self.view.bounds;
  }

  RCTNvComponentView *componentView = [[RCTNvComponentView alloc] initWithFrame:initialFrame];
  register_opted_in_plugins(componentView);
  componentView.translatesAutoresizingMaskIntoConstraints = NO;
  componentView.backgroundColor = UIColor.systemBackgroundColor;
  [self.view addSubview:componentView];
  self.componentView = componentView;

  // Full-bleed edge-to-edge root bounds: safe-area & keyboard insets are pushed dynamically to the
  // runtime via `NV_SERVICE_WINDOW` so backgrounds bleed behind system bars while chrome avoids them.
  [NSLayoutConstraint activateConstraints:@[
    [componentView.topAnchor constraintEqualToAnchor:self.view.topAnchor],
    [componentView.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
    [componentView.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
    [componentView.bottomAnchor constraintEqualToAnchor:self.view.bottomAnchor],
  ]];

  if (!NvIsE2EProbeEnabled() && CGRectGetWidth(initialFrame) > 0.0 && CGRectGetHeight(initialFrame) > 0.0) {
    const CGFloat scale = self.initialDisplayScale > 0.0 ? self.initialDisplayScale
                                                         : [componentView nvCurrentDisplayScale];
    [componentView seedInitialSafeAreaInsets:self.initialSafeAreaInsets];
    [componentView.nvHost updateSurfaceWidth:static_cast<float>(CGRectGetWidth(initialFrame))
                                      height:static_cast<float>(CGRectGetHeight(initialFrame))
                                 scaleFactor:static_cast<float>(scale)];
    self.didAttemptLoad = YES;
    [self _loadBundledApp];
  }
}

- (void)viewDidLayoutSubviews {
  [super viewDidLayoutSubviews];
  if (!self.didAttemptLoad && CGRectGetWidth(self.componentView.bounds) > 0.0 &&
      CGRectGetHeight(self.componentView.bounds) > 0.0) {
    self.didAttemptLoad = YES;
    [self _loadBundledApp];
  }
}

- (void)viewSafeAreaInsetsDidChange {
  [super viewSafeAreaInsetsDidChange];
  [self.componentView setNeedsLayout];
}

- (void)applyPairURL:(NSURL *)url {
  const NvIosPairConfig parsed = NvParsePairURL(url);
  if (parsed.endpoint.length == 0) return;
  self.pairEndpoint = parsed.endpoint;
  self.pairToken = parsed.token;
  // Always replace (including nil) so a previous deep link's transport is never sticky.
  self.pairTransport = parsed.transport;
  nv::apple::remember_pair_uri(url.absoluteString.UTF8String ?: "");
  if (self.didAttemptLoad && self.componentView != nil) [self _connectPairedHost];
}

- (void)disconnectPairedIfNeeded { [self.componentView disconnectPaired]; }

- (void)_bootFrame0IfAvailableForDylibPath:(nullable NSString *)dylibPath {
  const CGFloat scale = self.initialDisplayScale > 0.0 ? self.initialDisplayScale
                                                       : [self.componentView nvCurrentDisplayScale];
  NSString *cat = self.initialContentSizeCategory ?: self.traitCollection.preferredContentSizeCategory;
  nv::ios::boot_frame0_if_available(self.componentView.nvHost, dylibPath, self.initialDarkMode, scale, cat);
}

- (void)saveFrame0IfNeeded {
  if (NvIsE2EProbeEnabled() || self.pairEndpoint.length > 0) return;
  NSString *dylibPath = NvResolveAppDylibPath();
  if (dylibPath.length == 0 && !NvIsStaticAppLinked()) return;
  nv::ios::save_frame0_if_applicable(self.componentView.nvHost, dylibPath,
                                     self.traitCollection.userInterfaceStyle == UIUserInterfaceStyleDark,
                                     [self.componentView nvCurrentDisplayScale],
                                     self.traitCollection.preferredContentSizeCategory);
}

- (void)teardownSurface {
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
  nv_companion_apple_teardown_if_primary((__bridge const void *)self.componentView);
#endif
  [self.componentView teardownNvSession];
}

- (void)_connectPairedHost {
  NSString *resolvedEndpoint = self.pairEndpoint;
  if (self.pairTransport.length > 0) {
    const auto rewritten = nv::apple::apply_pair_transport(
        resolvedEndpoint.UTF8String ?: "", self.pairTransport.UTF8String ?: "");
    if (!rewritten.has_value()) {
      NSString *msg = [NSString stringWithFormat:@"NvIosShell: Invalid --pair-transport '%@' (expected auto|quic|wt|wss|ws)", self.pairTransport];
      NSLog(@"%@", msg);
      [self _showErrorMessage:msg];
      return;
    }
    resolvedEndpoint = [NSString stringWithUTF8String:rewritten->c_str()];
  }
  NSError *err = nil;
  if (![self.componentView connectPairedEndpoint:resolvedEndpoint token:(self.pairToken ?: @"") surfaceId:self.surfaceId error:&err]) {
    NSString *msg = [NSString stringWithFormat:@"NvIosShell: Failed to connect paired host %@: %@",
                                               resolvedEndpoint, err.localizedDescription ?: @"unknown error"];
    NSLog(@"%@", msg);
    [self _showErrorMessage:msg];
    return;
  }
  self.errorStack.hidden = YES;
  nv::apple::remember_pair_uri(resolvedEndpoint.UTF8String ?: "");
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
  nv::ios::notify_splash_first_frame();
#endif
  NSLog(@"NvIosShell: Connected paired host %@ (nodes=%u)", resolvedEndpoint, self.componentView.nvNodeCount);
}

- (void)_loadBundledApp {
#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE
  if (nv::ios::e2e::is_probe_enabled()) {
    nv::ios::e2e::run_probe(self.componentView, self.surfaceId, ^{
      [self teardownSurface];
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
      nv::ios::unregister_os_modules();
#endif
    });
    return;
  }
#endif
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
  if (NvShouldUseCompanionForLaunch() &&
      nv_companion_apple_ios_try_attach((__bridge void *)self.componentView, self.surfaceId,
                                        (__bridge void *)self, self.pairEndpoint,
                                        self.pairTransport, &register_companion_plugins, nullptr)) {
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
    nv::ios::notify_splash_first_frame();
#endif
    return;
  }
#endif
  if (self.pairEndpoint.length > 0) {
    [self _connectPairedHost];
    return;
  }

  NSString *dylibPath = NvResolveAppDylibPath();
  NSError *err = nil;
  BOOL loaded = NO;
  NSString *loadedLabel = nil;
  if (dylibPath.length > 0) {
    [self _bootFrame0IfAvailableForDylibPath:dylibPath];
    id<UIApplicationDelegate> appDelegate = UIApplication.sharedApplication.delegate;
    NvModuleHandle sharedHandle = [appDelegate isKindOfClass:[NvIosAppDelegate class]]
                                      ? [(NvIosAppDelegate *)appDelegate resolvePreloadedModule]
                                      : nullptr;
    NvAppleComponentHost *host = self.componentView.nvHost;
    if (sharedHandle != nullptr && host != nil) {
      if (!host.hasReplayedFrame0) [self.componentView propagateBoundsToNvHost];
      loaded = [host attachModule:sharedHandle surfaceId:self.surfaceId surfaceKey:@"main" initialProps:nil error:&err];
    } else {
      loaded = [self.componentView loadNvDylibAtPath:dylibPath surfaceId:self.surfaceId error:&err];
    }
    loadedLabel = [NSString stringWithFormat:@"app dylib %@", dylibPath];
#if defined(NV_STATIC_APP) && NV_STATIC_APP
  } else {
    [self _bootFrame0IfAvailableForDylibPath:nil];
    NvAppleComponentHost *host = self.componentView.nvHost;
    if (host != nil) {
      if (!host.hasReplayedFrame0) [self.componentView propagateBoundsToNvHost];
      loaded = [host attachInterface:&nv_get_interface surfaceId:self.surfaceId];
    } else {
      loaded = [self.componentView attachNvInterface:&nv_get_interface surfaceId:self.surfaceId];
    }
    loadedLabel = @"static app";
  }
#elif defined(NV_STATIC_APP_LINKED) && NV_STATIC_APP_LINKED
  } else {
    [self _bootFrame0IfAvailableForDylibPath:nil];
    NvAppleComponentHost *host = self.componentView.nvHost;
    if (host != nil) {
      if (!host.hasReplayedFrame0) [self.componentView propagateBoundsToNvHost];
      loaded = [host attachSymbol:@"nv_get_interface" surfaceId:self.surfaceId error:&err];
    } else {
      loaded = [self.componentView attachNvSymbol:@"nv_get_interface" surfaceId:self.surfaceId error:&err];
    }
    loadedLabel = @"static app";
  }
#else
  } else {
    NSString *msg =
        @"NvIosShell: No app framework/dylib found. Pass --pair-connect / NV_PAIR_CONNECT, scan the `nv dev` QR code, or bundle NvApp.framework.";
    NSLog(@"%@", msg);
    [self _showErrorMessage:msg];
    return;
  }
#endif

  if (!loaded) {
    NSString *detail = err.localizedDescription ?: @"unknown error";
    NSString *msg = [NSString stringWithFormat:@"NvIosShell: Failed to load NV %@: %@", loadedLabel, detail];
    NSLog(@"%@", msg);
    [self _showErrorMessage:msg];
    return;
  }
  self.errorStack.hidden = YES;
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
  nv::ios::notify_splash_first_frame();
#endif
  NSLog(@"NvIosShell: Loaded NV %@ (nodes=%u)", loadedLabel, self.componentView.nvNodeCount);
}

- (void)_showErrorMessage:(NSString *)message {
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
  nv::ios::force_hide_splash();
#endif
  if (self.errorStack == nil) {
    UITextView *tv = nil;
    self.errorStack = nv::ios::install_error_overlay(self.view, &tv);
    self.errorTextView = tv;
  }
  self.errorStack.hidden = NO;
  self.errorTextView.text = message;
}

#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
- (BOOL)canBecomeFirstResponder { return YES; }
- (void)viewDidAppear:(BOOL)animated { [super viewDidAppear:animated]; [self becomeFirstResponder]; }
- (void)motionEnded:(UIEventSubtype)motion withEvent:(UIEvent *)event {
  if (!nv_companion_apple_ios_handle_motion(static_cast<int64_t>(motion), (__bridge void *)self)) {
    [super motionEnded:motion withEvent:event];
  }
}
#endif

@end

@interface NvIosSceneDelegate : UIResponder <UIWindowSceneDelegate>
@property (nonatomic, strong, nullable) UIWindow *window;
@property (nonatomic, assign, readonly) uint32_t surfaceId;
@end

@implementation NvIosSceneDelegate

- (void)_handleIncomingURL:(nullable NSURL *)url rootVC:(nullable NvIosRootViewController *)rootVC {
  if (url == nil) return;
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
  const bool preAttach = (rootVC == nil || !rootVC.didAttemptLoad) && NvShouldUseCompanionForLaunch();
  if (nv_companion_apple_route_url(url.absoluteString, preAttach)) return;
#endif
  // `nv://pair?...` configures the thin-client pairing session; it is never an app deep link.
  if (NvParsePairURL(url).endpoint.length > 0) {
    [rootVC applyPairURL:url];
    return;
  }
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
  const uint32_t targetSurfaceId =
      (rootVC != nil && rootVC.surfaceId != 0u) ? rootVC.surfaceId : _surfaceId;
  nv::ios::notify_incoming_url(url.absoluteString, NvSurfaceToken{targetSurfaceId, 0u});
#endif
}

- (void)_handleUserActivity:(nullable NSUserActivity *)activity
                     rootVC:(nullable NvIosRootViewController *)rootVC {
  if (activity == nil || ![activity.activityType isEqualToString:NSUserActivityTypeBrowsingWeb]) return;
  [self _handleIncomingURL:activity.webpageURL rootVC:rootVC];
}

- (nullable NvIosRootViewController *)_currentRootViewController {
  UIViewController *root = self.window.rootViewController;
  return [root isKindOfClass:[NvIosRootViewController class]]
             ? (NvIosRootViewController *)root
             : nil;
}

- (void)scene:(UIScene *)scene
    willConnectToSession:(UISceneSession *)session
                 options:(UISceneConnectionOptions *)connectionOptions {
  if (![scene isKindOfClass:[UIWindowScene class]]) return;

  id<UIApplicationDelegate> appDelegate = UIApplication.sharedApplication.delegate;
  if ([appDelegate isKindOfClass:[NvIosAppDelegate class]]) {
    _surfaceId = [(NvIosAppDelegate *)appDelegate registerSceneDelegate:self forSession:session];
  } else {
    _surfaceId = NvAllocateIosSurfaceId();
  }

  UIWindowScene *windowScene = (UIWindowScene *)scene;
  UIWindow *window = [[UIWindow alloc] initWithWindowScene:windowScene];
  window.backgroundColor = UIColor.systemBackgroundColor;
  NvIosRootViewController *rootVC = [[NvIosRootViewController alloc] initWithSurfaceId:_surfaceId];
  rootVC.initialViewportSize = windowScene.coordinateSpace.bounds.size;
  rootVC.initialSafeAreaInsets = window.safeAreaInsets;
  rootVC.initialDisplayScale = windowScene.screen.scale > 0.0 ? windowScene.screen.scale : 2.0;
  rootVC.initialDarkMode = windowScene.traitCollection.userInterfaceStyle == UIUserInterfaceStyleDark;
  rootVC.initialContentSizeCategory = windowScene.traitCollection.preferredContentSizeCategory;
  for (UIOpenURLContext *ctx in connectionOptions.URLContexts) {
    [self _handleIncomingURL:ctx.URL rootVC:rootVC];
  }
  for (NSUserActivity *activity in connectionOptions.userActivities) {
    [self _handleUserActivity:activity rootVC:rootVC];
  }
  if (connectionOptions.URLContexts.count == 0 && connectionOptions.userActivities.count == 0) {
    NSString *clipUrlEnv = NSProcessInfo.processInfo.environment[@"_XCAppClipURL"];
    if (clipUrlEnv.length > 0) {
      NSURL *clipUrl = [NSURL URLWithString:clipUrlEnv];
      if (clipUrl != nil) {
        [self _handleIncomingURL:clipUrl rootVC:rootVC];
      }
    }
  }
  window.rootViewController = rootVC;
  self.window = window;
  [window makeKeyAndVisible];
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
  nv::ios::attach_splash_window((__bridge void *)window);
#endif
}

- (void)sceneDidEnterBackground:(UIScene *)scene {
  (void)scene;
  [[self _currentRootViewController] saveFrame0IfNeeded];
}

- (void)sceneDidDisconnect:(UIScene *)scene {
  @autoreleasepool {
    UIViewController *root = self.window.rootViewController;
    if ([root isKindOfClass:[NvIosRootViewController class]]) {
      [(NvIosRootViewController *)root saveFrame0IfNeeded];
      [(NvIosRootViewController *)root teardownSurface];
    }
    self.window.rootViewController = nil;
    self.window = nil;
  }
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
  // Undrained deep links targeted at this scene's surface can never be delivered.
  nv::ios::discard_surface_urls(_surfaceId);
#endif
  id<UIApplicationDelegate> appDelegate = UIApplication.sharedApplication.delegate;
  if ([appDelegate isKindOfClass:[NvIosAppDelegate class]] && _surfaceId != 0u) {
    [(NvIosAppDelegate *)appDelegate unregisterSceneForSurfaceId:_surfaceId session:scene.session];
  }
}

- (void)scene:(UIScene *)scene openURLContexts:(NSSet<UIOpenURLContext *> *)URLContexts {
  (void)scene;
  NvIosRootViewController *rootVC = [self _currentRootViewController];
  for (UIOpenURLContext *ctx in URLContexts) {
    [self _handleIncomingURL:ctx.URL rootVC:rootVC];
  }
}

- (void)scene:(UIScene *)scene continueUserActivity:(NSUserActivity *)userActivity {
  (void)scene;
  [self _handleUserActivity:userActivity rootVC:[self _currentRootViewController]];
}

@end

@implementation NvIosAppDelegate {
  NSMutableDictionary<NSNumber *, NvIosSceneDelegate *> *_activeScenes;
  NSMutableDictionary<NSString *, NSNumber *> *_sessionSurfaceIds;
  std::future<std::optional<nv::host::AppModule>> _pendingModule;
  nv::host::AppModule _sharedModule;
}

- (instancetype)init {
  self = [super init];
  if (self) {
    _activeScenes = [NSMutableDictionary dictionary];
    _sessionSurfaceIds = [NSMutableDictionary dictionary];
  }
  return self;
}

- (NSUInteger)activeSceneCount { return _activeScenes.count; }

- (uint32_t)registerSceneDelegate:(NvIosSceneDelegate *)sceneDelegate forSession:(UISceneSession *)session {
  NSString *persistentId = session.persistentIdentifier;
  NSNumber *existing = persistentId.length > 0 ? _sessionSurfaceIds[persistentId] : nil;
  const uint32_t surfaceId = existing != nil ? existing.unsignedIntValue : NvAllocateIosSurfaceId();
  if (persistentId.length > 0) _sessionSurfaceIds[persistentId] = @(surfaceId);
  _activeScenes[@(surfaceId)] = sceneDelegate;
  return surfaceId;
}

- (void)unregisterSceneForSurfaceId:(uint32_t)surfaceId session:(UISceneSession *)session {
  [_activeScenes removeObjectForKey:@(surfaceId)];
  if (session.persistentIdentifier.length > 0) [_sessionSurfaceIds removeObjectForKey:session.persistentIdentifier];
}

- (nullable NvIosSceneDelegate *)sceneDelegateForSurfaceId:(uint32_t)surfaceId { return _activeScenes[@(surfaceId)]; }
- (NSArray<NSNumber *> *)activeSurfaceIds { return [_activeScenes.allKeys sortedArrayUsingSelector:@selector(compare:)]; }

- (nullable NvModuleHandle)resolvePreloadedModule {
  if (_pendingModule.valid()) {
    if (auto mod = _pendingModule.get()) {
      _sharedModule = std::move(*mod);
    }
  }
  return _sharedModule.valid() ? _sharedModule.handle() : nullptr;
}

- (BOOL)application:(UIApplication *)application
    didFinishLaunchingWithOptions:(NSDictionary<UIApplicationLaunchOptionsKey, id> *)launchOptions {
  (void)application;
  (void)launchOptions;
  nv::apple::prewarm_text_stack_async();
  const NvRuntimeApi *api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
  (void)nv::ios::register_os_modules(api);
#endif
  if (!NvIsE2EProbeEnabled() && NvResolveLaunchPairConfig().endpoint.length == 0) {
    NSString *dylibPath = NvResolveAppDylibPath();
    if (dylibPath.length > 0 && dylibPath.UTF8String != nullptr) {
      std::string pathCopy(dylibPath.UTF8String);
      auto promise = std::make_shared<std::promise<std::optional<nv::host::AppModule>>>();
      _pendingModule = promise->get_future();
      dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        promise->set_value(nv::host::AppModule::load(api, pathCopy));
      });
    }
  }
  return YES;
}

- (void)application:(UIApplication *)application didDiscardSceneSessions:(NSSet<UISceneSession *> *)sceneSessions {
  (void)application;
  for (UISceneSession *session in sceneSessions) {
    NSString *pid = session.persistentIdentifier;
    if (pid.length == 0) continue;
    if (NSNumber *sid = _sessionSurfaceIds[pid]) {
      [_activeScenes removeObjectForKey:sid];
      [_sessionSurfaceIds removeObjectForKey:pid];
    }
  }
}

- (void)applicationWillTerminate:(UIApplication *)application {
  @autoreleasepool {
    for (UIScene *scene in application.connectedScenes) {
      if (![scene isKindOfClass:[UIWindowScene class]]) continue;
      for (UIWindow *window in ((UIWindowScene *)scene).windows) {
        if ([window.rootViewController isKindOfClass:[NvIosRootViewController class]]) {
          [(NvIosRootViewController *)window.rootViewController saveFrame0IfNeeded];
          [(NvIosRootViewController *)window.rootViewController teardownSurface];
        }
        window.rootViewController = nil;
      }
    }
    [_activeScenes removeAllObjects];
    [_sessionSurfaceIds removeAllObjects];
  }
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
  nv_companion_apple_teardown();
#endif
  if (_pendingModule.valid()) (void)_pendingModule.get();
  _sharedModule.reset();
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
  nv::ios::unregister_os_modules();
#endif
}

- (UISceneConfiguration *)application:(UIApplication *)application
    configurationForConnectingSceneSession:(UISceneSession *)connectingSceneSession
                                   options:(UISceneConnectionOptions *)options {
  (void)application;
  (void)options;
  UISceneConfiguration *config = [[UISceneConfiguration alloc] initWithName:@"Default Configuration"
                                                               sessionRole:connectingSceneSession.role];
  config.delegateClass = [NvIosSceneDelegate class];
  return config;
}

@end

extern "C" int nv_ios_shell_main(int argc, char *argv[]) {
  @autoreleasepool {
    nv::apple::prewarm_text_stack_async();
    return UIApplicationMain(argc, argv, nil, NSStringFromClass([NvIosAppDelegate class]));
  }
}

#if !defined(NV_IOS_SHELL_LIBRARY) || !NV_IOS_SHELL_LIBRARY
int main(int argc, char *argv[]) { return nv_ios_shell_main(argc, argv); }
#endif
