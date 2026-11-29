// Real macOS Direct-FFI OS modules test under ASan/UBSan: exercises all 6 Apple ObjC++ leaves
// (`NSPasteboard`, `NSFileManager`, `Security.framework` Keychain, `NSWorkspace`, `NSAppearance`/
// `NSLocale`, `NSHapticFeedbackManager`) through real `libnve_runtime` v8 + a real loaded `cdylib`,
// including >16 KiB payloads, async cancel, incoming deep-link push, and retained `theme_changed`
// replay surviving a Tier-2 `cdylib` hot reload.
#import <AppKit/AppKit.h>
#import "NveAppleComponentHost.h"
#import "NveMacOsModules.h"
#import "NveMacWindowManager.h"
#import "RCTNveMacComponentView.h"

#include <nve/host/owned_events.hpp>

#include <cstdio>
#include <string>
#include <unistd.h>

static int g_failures = 0;
#define CHECK(...)                                                                         \
  do {                                                                                     \
    if (!(__VA_ARGS__)) {                                                                  \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #__VA_ARGS__); \
      ++g_failures;                                                                        \
    }                                                                                      \
  } while (0)

namespace {

NSString *label_text(RCTNveMacComponentView *view, uint32_t node) {
  NSView *v = [view nativeViewForNodeId:node];
  return [v isKindOfClass:[NSTextField class]] ? ((NSTextField *)v).stringValue : nil;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];

    const NveRuntimeApi *api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
    CHECK(api != nullptr);
    if (api == nullptr) return 1;

    // Isolated named macOS NSPasteboard so the user's system clipboard is never clobbered.
    const std::string pb_name = "dev.nve.test.clipboard." + std::to_string(static_cast<long>(::getpid()));
    nve::macos::DirectOsModules modules(pb_name);
    CHECK(modules.registerAll(api));

    // Direct C++ leaf assertions before loading the cdylib.
    {
      const NveSurfaceToken root_tok{0u, 0u};
      modules.clipboard().clear(root_tok);
      CHECK(!modules.clipboard().hasText(root_tok));
      CHECK(!modules.clipboard().readText(root_tok).has_value());
      modules.clipboard().writeText(root_tok, "hello-mac-pasteboard-🚀");
      CHECK(modules.clipboard().hasText(root_tok));
      auto read_back = modules.clipboard().readText(root_tok);
      CHECK(read_back.has_value() && *read_back == "hello-mac-pasteboard-🚀");
      modules.clipboard().clear(root_tok);
      CHECK(!modules.clipboard().hasText(root_tok));

      // Real Keychain round-trip under ephemeral service `dev.nve.test.<pid>`.
      const std::string test_svc = "dev.nve.test." + std::to_string(static_cast<long>(::getpid()));
      (void)modules.secureStore().delete_(root_tok, test_svc, "acct");
      CHECK(!modules.secureStore().get(root_tok, test_svc, "acct").has_value());
      const std::vector<uint8_t> secret = {0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02};
      modules.secureStore().set(root_tok, test_svc, "acct", secret);
      auto fetched = modules.secureStore().get(root_tok, test_svc, "acct");
      CHECK(fetched.has_value() && *fetched == secret);
      const std::vector<uint8_t> updated = {0xCA, 0xFE, 0xBA, 0xBE};
      modules.secureStore().set(root_tok, test_svc, "acct", updated);
      fetched = modules.secureStore().get(root_tok, test_svc, "acct");
      CHECK(fetched.has_value() && *fetched == updated);
      CHECK(modules.secureStore().delete_(root_tok, test_svc, "acct"));
      CHECK(!modules.secureStore().delete_(root_tok, test_svc, "acct"));

      // SecureStore rejects embedded NUL bytes via shared `validate_secure_store_key`.
      bool nul_rejected = false;
      try {
        (void)modules.secureStore().get(root_tok, std::string("svc\0bad", 7u), "acct");
      } catch (const nve::host::DirectError &e) {
        nul_rejected = (e.code() == NVE_MOD_INVALID_ARG);
      }
      CHECK(nul_rejected);

      // Clipboard tombstone cancel suppresses subsequent readTextAsync for that request ID.
      bool clip_cancel_fired = false;
      modules.clipboard().cancel(root_tok, 999u);
      modules.clipboard().readTextAsync(
          root_tok, 999u, [&](int32_t, std::optional<std::string>) { clip_cancel_fired = true; });
      CHECK(!clip_cancel_fired);

      // Real NSWorkspace URL check + targetless scheme rejection via shared `validate_linking_url`.
      CHECK(modules.linking().canOpenUrl(root_tok, "  https://example.com  "));
      CHECK(!modules.linking().canOpenUrl(root_tok, "nve-unregistered-scheme-12345://open"));
      bool targetless_rejected = false;
      try {
        (void)modules.linking().canOpenUrl(root_tok, "https:");
      } catch (const nve::host::DirectError &e) {
        targetless_rejected = (e.code() == NVE_MOD_INVALID_ARG);
      }
      CHECK(targetless_rejected);

      // Non-blocking async filesystem cancel must resolve the pending callback with NVE_MOD_CANCELLED.
      int cancel_calls = 0;
      int32_t cancel_status = 0;
      nve::hybrid::FilePickerOptions opts{};
      opts.title = "Cancel Test";
      opts.filters.push_back(nve::hybrid::FileFilter{"Images", {"*.png", ".jpg", "webp"}});
      modules.filesystem().pickFiles(
          root_tok, 777u, opts, [&](int32_t st, std::vector<std::string>) {
            ++cancel_calls;
            cancel_status = st;
          });
      modules.filesystem().cancel(root_tok, 777u);
      [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.03]];
      CHECK(cancel_calls == 1);
      CHECK(cancel_status == NVE_MOD_CANCELLED);
    }

    // Load real Direct-FFI cdylib through RCTNveMacComponentView / libnve_runtime.
    RCTNveMacComponentView *view = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 200)];
    CHECK(view.nveHost != nil);

    __block BOOL exercise_called = NO;
    __block BOOL exercise_ok = NO;
    __block NSString *exercise_detail = @"";
    view.onNveEvent = ^(NSString *name, NSDictionary *payload) {
      if ([name isEqualToString:@"onExerciseAll"]) {
        exercise_called = YES;
        exercise_ok = [payload[@"value"][@"ok"] boolValue];
        exercise_detail = payload[@"value"][@"detail"] ?: @"";
      }
    };

    NSError *err = nil;
    CHECK([view loadNveDylibAtPath:@NVE_TEST_DIRECT_FFI_DYLIB surfaceId:42u error:&err]);
    if (err != nil) {
      std::fprintf(stderr, "loadNveDylibAtPath error: %s\n", err.localizedDescription.UTF8String);
    }

    // Dispatch custom event `exercise_all` to invoke all 6 registered OS modules from inside the cdylib.
    {
      NSData *nameData = [@"exercise_all" dataUsingEncoding:NSUTF8StringEncoding];
      const uint32_t words[1] = {static_cast<uint32_t>(nameData.length)};
      [view.nveHost dispatchTableEvent:0u
                              forTable:NVE_TABLE_CUSTOM
                                nodeId:1u
                                 flags:NVE_EVENT_FLAG_CUSTOM_NAMED
                               payload:words
                          payloadCount:1u
                                 bytes:nameData];
      // Pump runloop + tick so inline async completion & emitted events flush cleanly.
      [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
      [view.nveHost renderFrame];
    }

    CHECK(exercise_called);
    if (!exercise_ok) {
      std::fprintf(stderr, "exercise_all failed: %s\n", exercise_detail.UTF8String ?: "");
    }
    CHECK(exercise_ok);
    NSString *summary1 = label_text(view, 2u);
    CHECK(summary1 != nil && [summary1 containsString:@"async=1"]);
    CHECK([summary1 containsString:@"theme_ev="]);

    // Push incoming deep-link URL and verify `initial_url` + `url_received` push delivery.
    CHECK(modules.linking().handleIncomingUrl("nve://demo/route?id=9") >= 0);
    [view.nveHost renderFrame];
    NSString *summary_url = label_text(view, 2u);
    CHECK(summary_url != nil && [summary_url containsString:@"url_ev=1"]);
    CHECK([summary_url containsString:@"url=nve://demo/route?id=9"]);
    auto init_url = modules.linking().initialUrl(NveSurfaceToken{0u, 0u});
    CHECK(init_url.has_value() && *init_url == "nve://demo/route?id=9");

    // Push a distinct retained `theme_changed` snapshot and mark state, then execute a REAL Tier-2
    // `cdylib` hot reload and prove the newly reloaded app automatically receives the retained
    // `theme_changed` snapshot via `DirectEventHub` replay!
    {
      NSData *markName = [@"mark_state" dataUsingEncoding:NSUTF8StringEncoding];
      const uint32_t words[1] = {static_cast<uint32_t>(markName.length)};
      [view.nveHost dispatchTableEvent:0u
                              forTable:NVE_TABLE_CUSTOM
                                nodeId:1u
                                 flags:NVE_EVENT_FLAG_CUSTOM_NAMED
                               payload:words
                          payloadCount:1u
                                 bytes:markName];
      [view.nveHost renderFrame];
    }
    nve::hybrid::RawThemeSnapshot dark_snap{};
    dark_snap.colorScheme = nve::hybrid::RawColorScheme::Dark;
    dark_snap.contrast = nve::hybrid::RawContrastLevel::High;
    dark_snap.reducedMotion = true;
    dark_snap.reducedTransparency = false;
    dark_snap.accentRgba = 0x123456FFu;
    dark_snap.fontScaleX1000 = 1000u;
    dark_snap.scaleFactorX100 = 200u;
    CHECK(modules.systemEnv().notifyThemeChanged(dark_snap) >= 0);
    [view.nveHost renderFrame];
    NSString *pre_reload = label_text(view, 2u);
    CHECK(pre_reload != nil && [pre_reload containsString:@"state=reloaded_ok"]);
    CHECK([pre_reload containsString:@"scheme=2"]);
    CHECK([pre_reload containsString:@"accent=123456FF"]);

    // Tier-2 hot reload!
    err = nil;
    CHECK([view reloadNveDylibAtPath:@NVE_TEST_DIRECT_FFI_DYLIB error:&err]);
    if (err != nil) {
      std::fprintf(stderr, "reloadNveDylibAtPath error: %s\n", err.localizedDescription.UTF8String);
    }
    [view.nveHost renderFrame];
    NSString *post_reload = label_text(view, 2u);
    CHECK(post_reload != nil && [post_reload containsString:@"state=reloaded_ok"]);
    CHECK([post_reload containsString:@"scheme=2"]);
    CHECK([post_reload containsString:@"accent=123456FF"]);
    CHECK([post_reload containsString:@"theme_ev=1"]);

    // Clean teardown: destroy view first, then verify real `NveMacWindowManager` teardown under
    // active `HostOpsKeepAlive` leases (`closeAllWindows` inside `@autoreleasepool` BEFORE
    // `unregisterAll()` — proves zero `unregister_and_wait` deadlock!).
    view = nil;
    @autoreleasepool {
      NveMacWindowManager *wm = [[NveMacWindowManager alloc] init];
      RCTNveMacComponentView *winView =
          [wm openWindowWithSurfaceId:99u title:@"Teardown Lease Test" frame:NSMakeRect(0, 0, 320, 200) present:NO];
      CHECK(winView != nil);
      NSError *winErr = nil;
      CHECK([winView loadNveDylibAtPath:@NVE_TEST_DIRECT_FFI_DYLIB surfaceId:99u error:&winErr]);
      NSData *exName = [@"exercise_all" dataUsingEncoding:NSUTF8StringEncoding];
      const uint32_t exWords[1] = {static_cast<uint32_t>(exName.length)};
      [winView.nveHost dispatchTableEvent:0u
                                 forTable:NVE_TABLE_CUSTOM
                                   nodeId:1u
                                    flags:NVE_EVENT_FLAG_CUSTOM_NAMED
                                  payload:exWords
                             payloadCount:1u
                                    bytes:exName];
      [winView.nveHost renderFrame];
      // Close via window manager exactly as `NveMacAppDelegate.applicationWillTerminate:` does.
      [wm closeAllWindows];
      wm = nil;
    }
    modules.unregisterAll();
  }

  if (g_failures > 0) {
    std::fprintf(stderr, "macos_os_modules_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("macos_os_modules_test: PASS\n");
  return 0;
}
