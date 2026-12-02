#import <UIKit/UIKit.h>

#import "NveAppleImageCache.h"
#import "NveIosOsModules.h"
#import "RCTNveComponentView.h"

#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
#import "NveAppleBlurSurfaceView.h"
#import "NveAppleVideoPlayerView.h"
#import "NveAppleWebView.h"
#endif

#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
#import "NveAppleCamera.h"
#endif

#include <atomic>
#include <cstdint>

namespace {

void register_opted_in_plugins(RCTNveComponentView *componentView) {
  (void)componentView;
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
  [componentView registerTablePlugin:nve::blur::apple::make_blur_table_plugin()];
  [componentView registerTablePlugin:nve::video::apple::make_video_table_plugin()];
  [componentView registerTablePlugin:nve::webview::apple::make_webview_table_plugin()];
#endif
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES
  [componentView registerTablePlugin:nve::apple::make_camera_table_plugin(nve::ios::active_camera_core())];
#else
  [componentView registerTablePlugin:nve::apple::make_camera_table_plugin()];
#endif
#endif
}

std::atomic<uint32_t> gNextIosSurfaceId{1u};

uint32_t NveAllocateIosSurfaceId(void) {
  return gNextIosSurfaceId.fetch_add(1u, std::memory_order_relaxed);
}

NSString * _Nullable NveResolveAppDylibPath(void) {
  NSString *envOverride = NSProcessInfo.processInfo.environment[@"NVE_APP_DYLIB"];
  if (envOverride.length > 0) {
    return envOverride;
  }
  return [[NSBundle mainBundle] pathForResource:@"libnve_app" ofType:@"dylib"];
}

struct NveIosPairConfig {
  NSString * _Nullable endpoint;
  NSString * _Nullable token;
  NSString * _Nullable transport;
};

NveIosPairConfig NveParsePairURL(NSURL * _Nullable url) {
  NveIosPairConfig cfg{};
  if (url == nil) return cfg;
  const auto parsed = nve::apple::parse_pair_url(url.absoluteString.UTF8String ?: "");
  if (!parsed) return cfg;
  cfg.endpoint = nve::apple::nsstring_or_nil_from_utf8(parsed->endpoint);
  cfg.token = nve::apple::nsstring_or_nil_from_utf8(parsed->token);
  cfg.transport = nve::apple::nsstring_or_nil_from_utf8(parsed->transport);
  return cfg;
}

NveIosPairConfig NveResolveLaunchPairConfig(void) {
  NveIosPairConfig cfg{};
  NSDictionary<NSString *, NSString *> *env = NSProcessInfo.processInfo.environment;
  if (env[@"NVE_PAIR_CONNECT"].length > 0) {
    cfg.endpoint = env[@"NVE_PAIR_CONNECT"];
  }
  if (env[@"NVE_PAIR_TOKEN"].length > 0) {
    cfg.token = env[@"NVE_PAIR_TOKEN"];
  }
  if (env[@"NVE_PAIR_TRANSPORT"].length > 0) {
    cfg.transport = env[@"NVE_PAIR_TRANSPORT"];
  }
  NSArray<NSString *> *args = NSProcessInfo.processInfo.arguments;
  for (NSUInteger i = 1; i < args.count; ++i) {
    NSString *flag = args[i];
    if ([flag isEqualToString:@"--pair-connect"] && i + 1 < args.count) {
      cfg.endpoint = args[++i];
    } else if ([flag isEqualToString:@"--pair-token"] && i + 1 < args.count) {
      cfg.token = args[++i];
    } else if ([flag isEqualToString:@"--pair-transport"] && i + 1 < args.count) {
      cfg.transport = args[++i];
    } else if ([flag hasPrefix:@"--pair-transport="]) {
      cfg.transport = [flag substringFromIndex:17];
    }
  }
  return cfg;
}

}  // namespace

@interface NveIosRootViewController : UIViewController
@property (nonatomic, assign) uint32_t surfaceId;
@property (nonatomic, strong) RCTNveComponentView *componentView;
@property (nonatomic, strong, nullable) UILabel *errorLabel;
@property (nonatomic, copy, nullable) NSString *pairEndpoint;
@property (nonatomic, copy, nullable) NSString *pairToken;
@property (nonatomic, copy, nullable) NSString *pairTransport;
@property (nonatomic, assign) BOOL didAttemptLoad;
- (instancetype)initWithSurfaceId:(uint32_t)surfaceId;
- (void)applyPairURL:(NSURL *)url;
- (void)disconnectPairedIfNeeded;
- (void)teardownSurface;
@end

@implementation NveIosRootViewController

- (instancetype)initWithSurfaceId:(uint32_t)surfaceId {
  self = [super initWithNibName:nil bundle:nil];
  if (self) {
    _surfaceId = surfaceId > 0u ? surfaceId : NveAllocateIosSurfaceId();
  }
  return self;
}

// The status bar keeps UIKit's default style: dark glyphs in light appearance, light in dark, the
// same appearance the runtime reports to the app (`prefers-color-scheme`). The shell's own
// surfaces (shown before the app paints, and behind its error label) follow it too.
- (void)viewDidLoad {
  [super viewDidLoad];
  if (self.surfaceId == 0u) {
    self.surfaceId = NveAllocateIosSurfaceId();
  }
  self.view.backgroundColor = UIColor.systemBackgroundColor;
  if (self.pairEndpoint.length == 0) {
    const NveIosPairConfig launchPair = NveResolveLaunchPairConfig();
    self.pairEndpoint = launchPair.endpoint;
    self.pairToken = launchPair.token;
    if (self.pairTransport.length == 0) {
      self.pairTransport = launchPair.transport;
    }
  }

  RCTNveComponentView *componentView = [[RCTNveComponentView alloc] initWithFrame:CGRectZero];
  register_opted_in_plugins(componentView);
  componentView.translatesAutoresizingMaskIntoConstraints = NO;
  componentView.backgroundColor = UIColor.systemBackgroundColor;
  [self.view addSubview:componentView];
  self.componentView = componentView;

  // Full-bleed edge-to-edge root bounds: safe-area & keyboard insets are pushed dynamically to the
  // runtime via `NVE_SERVICE_WINDOW` so backgrounds bleed behind system bars while chrome avoids them.
  [NSLayoutConstraint activateConstraints:@[
    [componentView.topAnchor constraintEqualToAnchor:self.view.topAnchor],
    [componentView.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
    [componentView.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
    [componentView.bottomAnchor constraintEqualToAnchor:self.view.bottomAnchor],
  ]];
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

- (void)didReceiveMemoryWarning {
  [super didReceiveMemoryWarning];
  nve::apple::trim_all_image_caches(nve::apple::MemoryPressureLevel::Critical);
}

- (void)applyPairURL:(NSURL *)url {
  const NveIosPairConfig parsed = NveParsePairURL(url);
  if (parsed.endpoint.length == 0) {
    return;
  }
  self.pairEndpoint = parsed.endpoint;
  self.pairToken = parsed.token;
  // Always replace (including nil) so a previous deep link's transport is never sticky.
  self.pairTransport = parsed.transport;
  if (self.didAttemptLoad && self.componentView != nil) {
    [self _connectPairedHost];
  }
}

- (void)disconnectPairedIfNeeded {
  [self.componentView disconnectPaired];
}

- (void)teardownSurface {
  [self.componentView teardownNveSession];
}

- (void)_connectPairedHost {
  NSString *resolvedEndpoint = self.pairEndpoint;
  if (self.pairTransport.length > 0) {
    const auto rewritten = nve::apple::apply_pair_transport(
        resolvedEndpoint.UTF8String ?: "", self.pairTransport.UTF8String ?: "");
    if (!rewritten.has_value()) {
      NSString *msg = [NSString
          stringWithFormat:@"NveIosShell: Invalid --pair-transport '%@' (expected auto|quic|wt|wss|ws)",
                           self.pairTransport];
      NSLog(@"%@", msg);
      [self _showErrorMessage:msg];
      return;
    }
    resolvedEndpoint = [NSString stringWithUTF8String:rewritten->c_str()];
  }
  NSError *err = nil;
  if (![self.componentView connectPairedEndpoint:resolvedEndpoint
                                           token:(self.pairToken ?: @"")
                                       surfaceId:self.surfaceId
                                           error:&err]) {
    NSString *detail = err.localizedDescription ?: @"unknown error";
    NSString *msg =
        [NSString stringWithFormat:@"NveIosShell: Failed to connect paired host %@: %@",
                                   resolvedEndpoint,
                                   detail];
    NSLog(@"%@", msg);
    [self _showErrorMessage:msg];
    return;
  }
  self.errorLabel.hidden = YES;
  NSLog(@"NveIosShell: Connected paired host %@ (nodes=%u)",
        resolvedEndpoint,
        self.componentView.nveNodeCount);
}

- (void)_loadBundledApp {
  if (self.pairEndpoint.length > 0) {
    [self _connectPairedHost];
    return;
  }

  NSString *dylibPath = NveResolveAppDylibPath();
  if (dylibPath.length == 0) {
    NSString *msg =
        @"NveIosShell: No app dylib found. Pass --pair-connect / NVE_PAIR_CONNECT or bundle libnve_app.dylib.";
    NSLog(@"%@", msg);
    [self _showErrorMessage:msg];
    return;
  }

  NSError *err = nil;
  if (![self.componentView loadNveDylibAtPath:dylibPath surfaceId:self.surfaceId error:&err]) {
    NSString *detail = err.localizedDescription ?: @"unknown error";
    NSString *msg =
        [NSString stringWithFormat:@"NveIosShell: Failed to load NVE dylib at %@: %@",
                                   dylibPath,
                                   detail];
    NSLog(@"%@", msg);
    [self _showErrorMessage:msg];
    return;
  }

  self.errorLabel.hidden = YES;
  NSLog(@"NveIosShell: Loaded NVE app dylib %@ (nodes=%u)",
        dylibPath,
        self.componentView.nveNodeCount);
}

- (void)_showErrorMessage:(NSString *)message {
  if (self.errorLabel == nil) {
    UILabel *label = [[UILabel alloc] initWithFrame:CGRectZero];
    label.translatesAutoresizingMaskIntoConstraints = NO;
    label.numberOfLines = 0;
    label.textAlignment = NSTextAlignmentCenter;
    label.textColor = [UIColor colorWithRed:0.97 green:0.44 blue:0.44 alpha:1.0];
    label.font = [UIFont monospacedSystemFontOfSize:13.0 weight:UIFontWeightMedium];
    [self.view addSubview:label];
    UILayoutGuide *safeArea = self.view.safeAreaLayoutGuide;
    [NSLayoutConstraint activateConstraints:@[
      [label.centerYAnchor constraintEqualToAnchor:safeArea.centerYAnchor],
      [label.leadingAnchor constraintEqualToAnchor:safeArea.leadingAnchor constant:24.0],
      [label.trailingAnchor constraintEqualToAnchor:safeArea.trailingAnchor constant:-24.0],
    ]];
    self.errorLabel = label;
  }
  self.errorLabel.hidden = NO;
  self.errorLabel.text = message;
}

@end

@class NveIosSceneDelegate;

@interface NveIosAppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, readonly) NSUInteger activeSceneCount;
- (uint32_t)registerSceneDelegate:(NveIosSceneDelegate *)sceneDelegate
                       forSession:(UISceneSession *)session;
- (void)unregisterSceneForSurfaceId:(uint32_t)surfaceId session:(UISceneSession *)session;
- (nullable NveIosSceneDelegate *)sceneDelegateForSurfaceId:(uint32_t)surfaceId;
- (NSArray<NSNumber *> *)activeSurfaceIds;
@end

@interface NveIosSceneDelegate : UIResponder <UIWindowSceneDelegate>
@property (nonatomic, strong, nullable) UIWindow *window;
@property (nonatomic, assign, readonly) uint32_t surfaceId;
@end

@implementation NveIosSceneDelegate

- (void)_handleIncomingURL:(nullable NSURL *)url rootVC:(nullable NveIosRootViewController *)rootVC {
  if (url == nil) {
    return;
  }
  // `nve://pair?...` configures the thin-client pairing session; it is never an app deep link.
  if (NveParsePairURL(url).endpoint.length > 0) {
    [rootVC applyPairURL:url];
    return;
  }
#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES
  const uint32_t targetSurfaceId =
      (rootVC != nil && rootVC.surfaceId != 0u) ? rootVC.surfaceId : _surfaceId;
  nve::ios::notify_incoming_url(url.absoluteString, NveSurfaceToken{targetSurfaceId, 0u});
#endif
}

- (void)_handleUserActivity:(nullable NSUserActivity *)activity
                     rootVC:(nullable NveIosRootViewController *)rootVC {
  if (activity == nil || ![activity.activityType isEqualToString:NSUserActivityTypeBrowsingWeb]) {
    return;
  }
  [self _handleIncomingURL:activity.webpageURL rootVC:rootVC];
}

- (nullable NveIosRootViewController *)_currentRootViewController {
  UIViewController *root = self.window.rootViewController;
  return [root isKindOfClass:[NveIosRootViewController class]]
             ? (NveIosRootViewController *)root
             : nil;
}

- (void)scene:(UIScene *)scene
    willConnectToSession:(UISceneSession *)session
                 options:(UISceneConnectionOptions *)connectionOptions {
  if (![scene isKindOfClass:[UIWindowScene class]]) {
    return;
  }

  id<UIApplicationDelegate> appDelegate = UIApplication.sharedApplication.delegate;
  if ([appDelegate isKindOfClass:[NveIosAppDelegate class]]) {
    _surfaceId = [(NveIosAppDelegate *)appDelegate registerSceneDelegate:self forSession:session];
  } else {
    _surfaceId = NveAllocateIosSurfaceId();
  }

  UIWindowScene *windowScene = (UIWindowScene *)scene;
  UIWindow *window = [[UIWindow alloc] initWithWindowScene:windowScene];
  window.backgroundColor = UIColor.systemBackgroundColor;
  NveIosRootViewController *rootVC = [[NveIosRootViewController alloc] initWithSurfaceId:_surfaceId];
  for (UIOpenURLContext *ctx in connectionOptions.URLContexts) {
    [self _handleIncomingURL:ctx.URL rootVC:rootVC];
  }
  for (NSUserActivity *activity in connectionOptions.userActivities) {
    [self _handleUserActivity:activity rootVC:rootVC];
  }
  window.rootViewController = rootVC;
  self.window = window;
  [window makeKeyAndVisible];
}

- (void)sceneDidEnterBackground:(UIScene *)scene {
  (void)scene;
  nve::apple::trim_all_image_caches(nve::apple::MemoryPressureLevel::Background);
}

- (void)sceneDidDisconnect:(UIScene *)scene {
  @autoreleasepool {
    UIViewController *root = self.window.rootViewController;
    if ([root isKindOfClass:[NveIosRootViewController class]]) {
      [(NveIosRootViewController *)root teardownSurface];
    }
    self.window.rootViewController = nil;
    self.window = nil;
  }
#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES
  // Undrained deep links targeted at this scene's surface can never be delivered.
  nve::ios::discard_surface_urls(_surfaceId);
#endif
  id<UIApplicationDelegate> appDelegate = UIApplication.sharedApplication.delegate;
  if ([appDelegate isKindOfClass:[NveIosAppDelegate class]] && _surfaceId != 0u) {
    [(NveIosAppDelegate *)appDelegate unregisterSceneForSurfaceId:_surfaceId session:scene.session];
  }
}

- (void)scene:(UIScene *)scene openURLContexts:(NSSet<UIOpenURLContext *> *)URLContexts {
  (void)scene;
  NveIosRootViewController *rootVC = [self _currentRootViewController];
  for (UIOpenURLContext *ctx in URLContexts) {
    [self _handleIncomingURL:ctx.URL rootVC:rootVC];
  }
}

- (void)scene:(UIScene *)scene continueUserActivity:(NSUserActivity *)userActivity {
  (void)scene;
  [self _handleUserActivity:userActivity rootVC:[self _currentRootViewController]];
}

@end

@implementation NveIosAppDelegate {
  NSMutableDictionary<NSNumber *, NveIosSceneDelegate *> *_activeScenes;
  NSMutableDictionary<NSString *, NSNumber *> *_sessionSurfaceIds;
}

- (instancetype)init {
  self = [super init];
  if (self) {
    _activeScenes = [NSMutableDictionary dictionary];
    _sessionSurfaceIds = [NSMutableDictionary dictionary];
  }
  return self;
}

- (NSUInteger)activeSceneCount {
  return _activeScenes.count;
}

- (uint32_t)registerSceneDelegate:(NveIosSceneDelegate *)sceneDelegate
                       forSession:(UISceneSession *)session {
  NSString *persistentId = session.persistentIdentifier;
  NSNumber *existing = persistentId.length > 0 ? _sessionSurfaceIds[persistentId] : nil;
  const uint32_t surfaceId =
      existing != nil ? existing.unsignedIntValue : NveAllocateIosSurfaceId();
  if (persistentId.length > 0) {
    _sessionSurfaceIds[persistentId] = @(surfaceId);
  }
  _activeScenes[@(surfaceId)] = sceneDelegate;
  return surfaceId;
}

- (void)unregisterSceneForSurfaceId:(uint32_t)surfaceId session:(UISceneSession *)session {
  [_activeScenes removeObjectForKey:@(surfaceId)];
  if (session.persistentIdentifier.length > 0) {
    [_sessionSurfaceIds removeObjectForKey:session.persistentIdentifier];
  }
}

- (nullable NveIosSceneDelegate *)sceneDelegateForSurfaceId:(uint32_t)surfaceId {
  return _activeScenes[@(surfaceId)];
}

- (NSArray<NSNumber *> *)activeSurfaceIds {
  return [_activeScenes.allKeys sortedArrayUsingSelector:@selector(compare:)];
}

- (BOOL)application:(UIApplication *)application
    didFinishLaunchingWithOptions:(NSDictionary<UIApplicationLaunchOptionsKey, id> *)launchOptions {
  (void)application;
  (void)launchOptions;
#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES
  (void)nve::ios::register_os_modules(nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION));
#endif
  return YES;
}

- (void)application:(UIApplication *)application
    didDiscardSceneSessions:(NSSet<UISceneSession *> *)sceneSessions {
  (void)application;
  for (UISceneSession *session in sceneSessions) {
    NSString *persistentId = session.persistentIdentifier;
    if (persistentId.length > 0) {
      NSNumber *sid = _sessionSurfaceIds[persistentId];
      if (sid != nil) {
        [_activeScenes removeObjectForKey:sid];
        [_sessionSurfaceIds removeObjectForKey:persistentId];
      }
    }
  }
}

- (void)applicationDidReceiveMemoryWarning:(UIApplication *)application {
  (void)application;
  nve::apple::trim_all_image_caches(nve::apple::MemoryPressureLevel::Critical);
}

- (void)applicationWillTerminate:(UIApplication *)application {
  @autoreleasepool {
    for (UIScene *scene in application.connectedScenes) {
      if (![scene isKindOfClass:[UIWindowScene class]]) {
        continue;
      }
      UIWindowScene *windowScene = (UIWindowScene *)scene;
      for (UIWindow *window in windowScene.windows) {
        UIViewController *root = window.rootViewController;
        if ([root isKindOfClass:[NveIosRootViewController class]]) {
          [(NveIosRootViewController *)root teardownSurface];
        }
        window.rootViewController = nil;
      }
    }
    [_activeScenes removeAllObjects];
    [_sessionSurfaceIds removeAllObjects];
  }
#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES
  nve::ios::unregister_os_modules();
#endif
}

- (UISceneConfiguration *)application:(UIApplication *)application
    configurationForConnectingSceneSession:(UISceneSession *)connectingSceneSession
                                   options:(UISceneConnectionOptions *)options {
  (void)application;
  (void)options;
  UISceneConfiguration *config =
      [[UISceneConfiguration alloc] initWithName:@"Default Configuration"
                                     sessionRole:connectingSceneSession.role];
  config.delegateClass = [NveIosSceneDelegate class];
  return config;
}

@end

int main(int argc, char *argv[]) {
  @autoreleasepool {
    return UIApplicationMain(argc, argv, nil, NSStringFromClass([NveIosAppDelegate class]));
  }
}
