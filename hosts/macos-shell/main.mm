#import <AppKit/AppKit.h>
#import <dispatch/dispatch.h>
#import "NveAppleComponentHost.h"
#import "NveAppleImageCache.h"
#import "NveMacOsModules.h"
#import "NveMacWindowManager.h"
#import "RCTNveMacComponentView.h"

#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
#import "NveAppleBlurSurfaceView.h"
#import "NveAppleVideoPlayerView.h"
#import "NveAppleWebView.h"
#endif

#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
#import "NveAppleCamera.h"
#endif

#include "NveAppleDemoApp.hpp"

#include <nve/host/launch_options.hpp>
#include <nve/host/runtime_session.hpp>

#include <csignal>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <memory>

namespace {

void register_opted_in_plugins(RCTNveMacComponentView *rootView, nve::macos::DirectOsModules *osModules) {
  (void)rootView;
  (void)osModules;
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
  [rootView registerTablePlugin:nve::blur::apple::make_blur_table_plugin()];
  [rootView registerTablePlugin:nve::video::apple::make_video_table_plugin()];
  [rootView registerTablePlugin:nve::webview::apple::make_webview_table_plugin()];
#endif
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
  [rootView registerTablePlugin:nve::apple::make_camera_table_plugin(osModules ? osModules->cameraCore() : nullptr)];
#endif
}

}  // namespace

@interface NveMacAppDelegate : NSObject <NSApplicationDelegate>
@property (nonatomic, copy, nullable) NSString *dylibPath;
@property (nonatomic, copy, nullable) NSString *pairConnect;
@property (nonatomic, copy, nullable) NSString *pairToken;
@property (nonatomic, copy, nullable) NSString *launchUrl;
/// `--prop key=value` string props applied to the dylib app right after it loads.
@property (nonatomic, copy, nullable) NSDictionary<NSString *, id> *launchProps;
@property (nonatomic, strong) NveMacWindowManager *windowManager;
@property (nonatomic, assign) uint32_t primarySurfaceId;
@property (nonatomic, strong, nullable) dispatch_source_t sigintSource;
@property (nonatomic, strong, nullable) dispatch_source_t sigtermSource;
@property (nonatomic, strong, nullable) dispatch_source_t memoryPressureSource;
@end

@implementation NveMacAppDelegate {
  std::unique_ptr<nve::macos::DirectOsModules> _osModules;
}

/// The one inbound deep-link path: OS URLs are not window-specific, so every entry is broadcast
/// and claimed by whichever surface drains it first.
- (void)_deliverUrl:(nullable NSString *)url {
  const char *utf8 = url.UTF8String;
  if (utf8 != nullptr && _osModules != nullptr) (void)_osModules->linking().handleIncomingUrl(utf8);
}

/// Creates the OS modules before AppKit delivers a cold launch's `application:openURLs:` (which
/// arrives before `applicationDidFinishLaunching:`), so launch URLs queue directly.
- (void)applicationWillFinishLaunching:(NSNotification *)notification {
  (void)notification;
  _osModules = std::make_unique<nve::macos::DirectOsModules>();
  [self _deliverUrl:self.launchUrl];
}

- (void)application:(NSApplication *)application openURLs:(NSArray<NSURL *> *)urls {
  (void)application;
  for (NSURL *url in urls) {
    [self _deliverUrl:url.absoluteString];
  }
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

/// SIGINT / SIGTERM terminate through AppKit so windows (and their runtimes) tear down in order.
- (void)_installSignalHandlers {
  std::signal(SIGINT, SIG_IGN);
  std::signal(SIGTERM, SIG_IGN);
  auto makeSource = [](int sig) -> dispatch_source_t {
    dispatch_source_t src =
        dispatch_source_create(DISPATCH_SOURCE_TYPE_SIGNAL, static_cast<uintptr_t>(sig), 0, dispatch_get_main_queue());
    dispatch_source_set_event_handler(src, ^{
      [NSApp terminate:nil];
    });
    dispatch_resume(src);
    return src;
  };
  self.sigintSource = makeSource(SIGINT);
  self.sigtermSource = makeSource(SIGTERM);

  dispatch_source_t memSrc = dispatch_source_create(
      DISPATCH_SOURCE_TYPE_MEMORYPRESSURE,
      0,
      DISPATCH_MEMORYPRESSURE_WARN | DISPATCH_MEMORYPRESSURE_CRITICAL,
      dispatch_get_main_queue());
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
  if (self.sigintSource != nil) dispatch_source_cancel(self.sigintSource);
  if (self.sigtermSource != nil) dispatch_source_cancel(self.sigtermSource);
  if (self.memoryPressureSource != nil) dispatch_source_cancel(self.memoryPressureSource);
  self.sigintSource = nil;
  self.sigtermSource = nil;
  self.memoryPressureSource = nil;
}

- (void)dealloc {
  [self _cancelSignalSources];
  @autoreleasepool {
    [self.windowManager closeAllWindows];
    self.windowManager = nil;
  }
  _osModules.reset();
}

- (void)applicationDidFinishLaunching:(NSNotification *)notification {
  (void)notification;
  (void)_osModules->registerAll(nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION));
  self.windowManager = [[NveMacWindowManager alloc] init];
  self.primarySurfaceId = 1u;
  self.windowManager.onAllWindowsClosed = ^{
    [NSApp terminate:nil];
  };

  RCTNveMacComponentView *rootView = [self.windowManager openWindowWithSurfaceId:self.primarySurfaceId
                                                                           title:@"NVE macOS Host Shell"
                                                                           frame:NSMakeRect(0, 0, 640, 420)
                                                                         present:NO];
  NSWindow *window = [self.windowManager windowForSurfaceId:self.primarySurfaceId];
  if (rootView == nil || window == nil) return;
  register_opted_in_plugins(rootView, _osModules.get());
  [self _installSignalHandlers];

  [window center];
  [window makeKeyAndOrderFront:nil];
  [NSApp activate];

  if (self.pairConnect.length > 0) {
    NveAppleComponentHost *host = [NveAppleComponentHost hostForRootView:rootView];
    NSError *err = nil;
    if (!host || ![host connectPairedEndpoint:self.pairConnect
                                        token:(self.pairToken ?: @"")
                                    surfaceId:self.primarySurfaceId
                                        error:&err]) {
      NSLog(@"Failed to connect paired client to %@: %@", self.pairConnect, err.localizedDescription ?: @"unknown error");
    } else {
      [self.windowManager setTitle:[NSString stringWithFormat:@"NVE macOS Host Shell (Paired: %@)", self.pairConnect]
                      forSurfaceId:self.primarySurfaceId];
    }
  } else if (self.dylibPath.length > 0) {
    NSError *err = nil;
    if (![rootView loadNveDylibAtPath:self.dylibPath surfaceId:self.primarySurfaceId error:&err]) {
      NSLog(@"Failed to load NVE dylib %@: %@", self.dylibPath, err.localizedDescription);
    } else if (self.launchProps.count > 0 && ![rootView applyPropsDictionary:self.launchProps]) {
      NSLog(@"NVE dylib %@ rejected --prop values %@", self.dylibPath, self.launchProps);
    }
  } else {
    [rootView attachNveInterface:&nve::apple::DemoApp::get_interface surfaceId:self.primarySurfaceId];
  }
}

- (void)applicationWillTerminate:(NSNotification *)notification {
  (void)notification;
  [self _cancelSignalSources];
  @autoreleasepool {
    [self.windowManager closeAllWindows];
    self.windowManager = nil;
  }
  _osModules.reset();
}

- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)sender {
  (void)sender;
  return self.windowManager.windowCount == 0u;
}

@end

int main(int argc, const char *argv[]) {
  @autoreleasepool {
    NSString *dylibPath = nil;
    NSString *pairConnect = nil;
    NSString *pairToken = nil;
    NSString *launchUrl = nil;
    NSMutableDictionary<NSString *, id> *launchProps = [NSMutableDictionary dictionary];
    NSString *pairTransport = NSProcessInfo.processInfo.environment[@"NVE_PAIR_TRANSPORT"];
    for (int i = 1; i < argc; ++i) {
      if (std::strcmp(argv[i], "--help") == 0 || std::strcmp(argv[i], "-h") == 0) {
        std::printf(
            "Usage: %s [--dylib <path/to/libapp.dylib> [--prop <key=value>]...]"
            " [--pair-connect <nve://pair?...|ws(s)://...>] [--pair-token <token>]"
            " [--pair-transport <auto|quic|wt|wss|ws>] [<deep-link-url>]\n",
            argv[0]);
        return 0;
      } else if (std::strcmp(argv[i], "--dylib") == 0 && i + 1 < argc) {
        dylibPath = [NSString stringWithUTF8String:argv[++i]];
      } else if (std::strcmp(argv[i], "--prop") == 0) {
        NSString *kv = i + 1 < argc ? [NSString stringWithUTF8String:argv[++i]] : nil;
        const NSRange eq = kv != nil ? [kv rangeOfString:@"="] : NSMakeRange(NSNotFound, 0);
        if (eq.location == NSNotFound || eq.location == 0) {
          std::fprintf(stderr, "error: --prop requires a UTF-8 key=value (e.g. --prop section=vector)\n");
          return 2;
        }
        launchProps[[kv substringToIndex:eq.location]] = [kv substringFromIndex:NSMaxRange(eq)];
      } else if (std::strcmp(argv[i], "--pair-connect") == 0 && i + 1 < argc) {
        pairConnect = [NSString stringWithUTF8String:argv[++i]];
      } else if (std::strcmp(argv[i], "--pair-token") == 0 && i + 1 < argc) {
        pairToken = [NSString stringWithUTF8String:argv[++i]];
      } else if (std::strcmp(argv[i], "--pair-transport") == 0) {
        if (i + 1 >= argc) {
          std::fprintf(stderr, "error: --pair-transport requires a value (auto|quic|wt|wss|ws)\n");
          return 2;
        }
        pairTransport = [NSString stringWithUTF8String:argv[++i]];
      } else if (std::strncmp(argv[i], "--pair-transport=", 17) == 0) {
        pairTransport = [NSString stringWithUTF8String:argv[i] + 17];
      } else if (launchUrl == nil && argv[i] != nullptr) {
        if (const auto parsed = nve::host::launch_detail::parse_positional_deep_link_url(argv[i]);
            parsed.has_value()) {
          launchUrl = [[NSString alloc] initWithBytes:parsed->data()
                                                length:parsed->size()
                                              encoding:NSUTF8StringEncoding];
        }
      }
    }

    if (launchProps.count > 0 && dylibPath.length == 0) {
      std::fprintf(stderr, "error: --prop applies to the app loaded with --dylib\n");
      return 2;
    }

    if (pairTransport.length > 0) {
      const char *rawTransport = pairTransport.UTF8String ?: "";
      if (!nve::apple::canonical_pair_transport(rawTransport).has_value()) {
        std::fprintf(stderr,
                     "error: invalid --pair-transport '%s' (expected auto|quic|wt|wss|ws)\n",
                     rawTransport);
        return 2;
      }
      if (pairConnect.length > 0) {
        const auto rewritten = nve::apple::apply_pair_transport(pairConnect.UTF8String ?: "", rawTransport);
        if (!rewritten.has_value()) {
          std::fprintf(stderr, "error: failed to apply --pair-transport '%s' to '%s'\n",
                       rawTransport, pairConnect.UTF8String ?: "");
          return 2;
        }
        pairConnect = [NSString stringWithUTF8String:rewritten->c_str()];
      }
    }

    NSApplication *app = [NSApplication sharedApplication];
    [app setActivationPolicy:NSApplicationActivationPolicyRegular];
    NveMacAppDelegate *delegate = [[NveMacAppDelegate alloc] init];
    delegate.dylibPath = dylibPath;
    delegate.pairConnect = pairConnect;
    delegate.pairToken = pairToken;
    delegate.launchUrl = launchUrl;
    delegate.launchProps = launchProps;
    app.delegate = delegate;
    [app run];
  }
  return 0;
}
