#import "SceneDelegate.h"

#import "OsModules.h"
#import <nv/apple/privacy_screen.h>
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
#import <nv/companion/apple/bridge.h>
#endif

@implementation NvIosSceneDelegate

- (void)_handleIncomingURL:(nullable NSURL *)url rootVC:(nullable NvIosRootViewController *)rootVC {
  if (url == nil) return;
#if defined(NV_ENABLE_COMPANION) && NV_ENABLE_COMPANION
  const bool preAttach = (rootVC == nil || !rootVC.didAttemptLoad) && NvShouldUseCompanionForLaunch();
  if (nv_companion_apple_route_url(url.absoluteString, preAttach)) return;
#endif
  // `nv://pair?...` configures the thin-client pairing session; it is never an app deep link.
  if (NvIsPairURL(url)) { [rootVC applyPairURL:url]; return; }
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
  const uint32_t targetSurfaceId = (rootVC != nil && rootVC.surfaceId != 0u) ? rootVC.surfaceId : _surfaceId;
  nv::ios::notify_incoming_url(url.absoluteString, NvSurfaceToken{targetSurfaceId, 0u});
#endif
}

- (void)_handleUserActivity:(nullable NSUserActivity *)activity rootVC:(nullable NvIosRootViewController *)rootVC {
  if (activity == nil || ![activity.activityType isEqualToString:NSUserActivityTypeBrowsingWeb]) return;
  [self _handleIncomingURL:activity.webpageURL rootVC:rootVC];
}

- (nullable NvIosRootViewController *)_currentRootViewController {
  UIViewController *root = self.window.rootViewController;
  return [root isKindOfClass:[NvIosRootViewController class]] ? (NvIosRootViewController *)root : nil;
}

- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session options:(UISceneConnectionOptions *)connectionOptions {
  if (![scene isKindOfClass:[UIWindowScene class]]) return;
  nv::apple::privacy_screen_install();

  id<UIApplicationDelegate> appDelegate = UIApplication.sharedApplication.delegate;
  _surfaceId = [appDelegate isKindOfClass:[NvIosAppDelegate class]]
                   ? [(NvIosAppDelegate *)appDelegate registerSceneDelegate:self forSession:session]
                   : NvAllocateIosSurfaceId();

  UIWindowScene *windowScene = (UIWindowScene *)scene;
  UIWindow *window = [[UIWindow alloc] initWithWindowScene:windowScene];
  window.backgroundColor = UIColor.systemBackgroundColor;
  NvIosRootViewController *rootVC = [[NvIosRootViewController alloc] initWithSurfaceId:_surfaceId];
  rootVC.initialViewportSize = windowScene.coordinateSpace.bounds.size;
  rootVC.initialSafeAreaInsets = window.safeAreaInsets;
  rootVC.initialDisplayScale = windowScene.screen.scale > 0.0 ? windowScene.screen.scale : 2.0;
  rootVC.initialDarkMode = windowScene.traitCollection.userInterfaceStyle == UIUserInterfaceStyleDark;
  rootVC.initialContentSizeCategory = windowScene.traitCollection.preferredContentSizeCategory;
  for (UIOpenURLContext *ctx in connectionOptions.URLContexts) [self _handleIncomingURL:ctx.URL rootVC:rootVC];
  for (NSUserActivity *activity in connectionOptions.userActivities) [self _handleUserActivity:activity rootVC:rootVC];
  if (connectionOptions.URLContexts.count == 0 && connectionOptions.userActivities.count == 0) {
    NSString *clipUrlEnv = NSProcessInfo.processInfo.environment[@"_XCAppClipURL"];
    if (clipUrlEnv.length > 0) [self _handleIncomingURL:[NSURL URLWithString:clipUrlEnv] rootVC:rootVC];
  }
  window.rootViewController = rootVC;
  self.window = window;
  [window makeKeyAndVisible];
#if defined(NV_ENABLE_OS_MODULES) && NV_ENABLE_OS_MODULES
  nv::ios::attach_splash_window((__bridge void *)window);
#endif
}

- (void)sceneWillResignActive:(UIScene *)scene {
  if ([scene isKindOfClass:[UIWindowScene class]]) nv::apple::privacy_screen_show((UIWindowScene *)scene);
}

- (void)sceneDidBecomeActive:(UIScene *)scene {
  if ([scene isKindOfClass:[UIWindowScene class]]) nv::apple::privacy_screen_hide((UIWindowScene *)scene);
}

- (void)sceneDidEnterBackground:(UIScene *)scene {
  if ([scene isKindOfClass:[UIWindowScene class]]) nv::apple::privacy_screen_show((UIWindowScene *)scene);
  [[self _currentRootViewController] saveFrame0IfNeeded];
}

- (void)sceneDidDisconnect:(UIScene *)scene {
  if ([scene isKindOfClass:[UIWindowScene class]]) nv::apple::privacy_screen_disconnect((UIWindowScene *)scene);
  @autoreleasepool {
    if (NvIosRootViewController *root = [self _currentRootViewController]) { [root saveFrame0IfNeeded]; [root teardownSurface]; }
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
  for (UIOpenURLContext *ctx in URLContexts) [self _handleIncomingURL:ctx.URL rootVC:rootVC];
}

- (void)scene:(UIScene *)scene continueUserActivity:(NSUserActivity *)userActivity {
  (void)scene;
  [self _handleUserActivity:userActivity rootVC:[self _currentRootViewController]];
}

@end
