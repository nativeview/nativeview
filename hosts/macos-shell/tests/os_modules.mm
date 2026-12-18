// Real macOS Direct-FFI OS modules test under ASan/UBSan: exercises all 6 Apple ObjC++ leaves
// (`NSPasteboard`, `NSFileManager`, `Security.framework` Keychain, `NSWorkspace`, `NSAppearance`/
// `NSLocale`, `NSHapticFeedbackManager`) through real `libnv_runtime` v8 + a real loaded `cdylib`,
// including >16 KiB payloads, async cancel, incoming deep-link push, and retained `theme_changed`
// replay surviving a Tier-2 `cdylib` hot reload.
#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#import <nv/apple/component_host.h>
#import <nv/apple/mac_label_field.h>
#import "../Modules.h"
#import <nv/apple/window_manager.h>
#import <nv/macos_shell/component_view.h>

#include <nv/apple/demo_app.hpp>
#include <nv/host/owned_events.hpp>
#include <nv/host/testing/pack_direct_conformance.generated.hpp>
#include <nv/host/platform/macos_fast_launch.h>
#include <nv/host/testing/scratch_dir.hpp>
#include <nv/host/xxh64.h>

#include <atomic>
#include <cstdio>
#include <string>
#include <thread>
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

NSString *label_text(RCTNvMacComponentView *view, uint32_t node) {
  NSView *v = [view nativeViewForNodeId:node];
  if ([v isKindOfClass:[NvAppleStaticTextView class]]) return ((NvAppleStaticTextView *)v).stringValue;
  return [v isKindOfClass:[NSTextField class]] ? ((NSTextField *)v).stringValue : nil;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];

    const NvRuntimeApi *api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    CHECK(api != nullptr);
    if (api == nullptr) return 1;

    // Isolated named macOS NSPasteboard so the user's system clipboard is never clobbered.
    const std::string pb_name = "io.github.nativeview.test.clipboard." + std::to_string(static_cast<long>(::getpid()));
    nv::macos::DirectOsModules modules(pb_name, /*apply_menu_to_nsapp=*/false);
    CHECK(modules.registerAll(api));

    // Single-sourced Direct-FFI + desktop-menu pack conformance (`[INV:host-conformance-single-source]`).
    {
      const auto direct_report = nv::host::pack_direct::run(
          "macos",
          api,
          NvSurfaceToken{0u, 0u},
          [&](uint32_t item_id) -> nv::host::pack_direct::MenuItemDump {
            auto &dm = modules.desktopMenu();
            if (dm.item_handle(item_id) == nullptr) return {};
            return nv::host::pack_direct::MenuItemDump{
                true, dm.item_title(item_id), dm.item_enabled(item_id), dm.item_checked(item_id)};
          });
      CHECK(direct_report.print("macos (pack_direct)"));
    }

    // Direct C++ leaf assertions before loading the cdylib.
    {
      const NvSurfaceToken root_tok{0u, 0u};
      static_assert(NV_MOD_CAMERA == 1, "macos_os_modules_test expects camera enabled");
      CHECK(modules.cameraCore() != nullptr);
      const auto *cam_ops = static_cast<const NvModCameraHostOps *>(
          api->get_host_ops(NV_MOD_CAMERA_SERVICE_ID, NV_MOD_CAMERA_SCHEMA_HASH,
                            sizeof(NvModCameraHostOps)));
      CHECK(cam_ops != nullptr);
      if (cam_ops != nullptr) {
        NvHybridCameraCapabilities caps{};
        CHECK(cam_ops->capabilities(cam_ops->host_ctx, root_tok, &caps) == NV_MOD_OK);
        CHECK(caps.supports_photo == caps.has_camera);
        CHECK(caps.supports_video_recording == caps.has_camera);
        CHECK((caps.max_concurrent_sessions >= 1u) == caps.has_camera);
      }
      // Regression: camera `list_devices` must materialize hot-plug observers and apply pending
      // sinks installed prior to materialization; re-entrant sink clear inside callback must not deadlock.
      {
        struct CamHotplugCtx {
          NativeViewCameraAppleCore *core = nullptr;
          std::atomic<int> device_events{0};
        } hp;
        NativeViewCameraAppleCore *iso_cam = nv_camera_apple_core_create();
        CHECK(iso_cam != nullptr);
        hp.core = iso_cam;
        auto hp_emit = +[](void *ctx, NvSurfaceToken, NvHostServiceId sid, uint32_t eid, uint32_t,
                           const uint8_t *, size_t) -> int32_t {
          auto *st = static_cast<CamHotplugCtx *>(ctx);
          if (sid == NV_MOD_CAMERA_SERVICE_ID && eid == NV_MOD_CAMERA_EVENT_DEVICE_LIST_CHANGED) {
            st->device_events.fetch_add(1, std::memory_order_relaxed);
            (void)nv_camera_apple_core_clear_event_sink_if_ctx(st->core, st);
          }
          return NV_MOD_OK;
        };
        nv_camera_apple_core_set_event_sink(iso_cam, NvDirectEventSink{&hp, hp_emit});
        const NvModCameraHostOps *iso_ops = nv_camera_apple_core_host_ops(iso_cam);
        nv::host::BytesSinkCollector dev_sink;
        CHECK(iso_ops->list_devices(iso_ops->host_ctx, root_tok,
                                    &nv::host::BytesSinkCollector::callback, &dev_sink) == NV_MOD_OK);
        CHECK(dev_sink.called() && !dev_sink.violated());
        [[NSNotificationCenter defaultCenter] postNotificationName:AVCaptureDeviceWasConnectedNotification
                                                            object:nil];
        CHECK(hp.device_events.load(std::memory_order_relaxed) == 1);
        // After re-entrant clear, a second hot-plug notification must not reach the cleared sink.
        [[NSNotificationCenter defaultCenter] postNotificationName:AVCaptureDeviceWasConnectedNotification
                                                            object:nil];
        CHECK(hp.device_events.load(std::memory_order_relaxed) == 1);
        nv_camera_apple_core_destroy(iso_cam);
      }
      static_assert(NV_MOD_NOTIFICATIONS == 1,
                    "macos_os_modules_test expects notifications enabled");
      const auto *notif_ops = static_cast<const NvModNotificationsHostOps *>(
          api->get_host_ops(NV_MOD_NOTIFICATIONS_SERVICE_ID, NV_MOD_NOTIFICATIONS_SCHEMA_HASH,
                            sizeof(NvModNotificationsHostOps)));
      CHECK(notif_ops != nullptr);
      if (notif_ops != nullptr) {
        NvHybridNotificationPermission perm = 99u;
        CHECK(notif_ops->check_permission(notif_ops->host_ctx, root_tok, &perm) == NV_MOD_OK);
        CHECK(perm == NV_HYBRID_NOTIFICATION_PERMISSION_NOT_DETERMINED);
        nv::host::BytesSinkCollector ev_sink;
        CHECK(notif_ops->poll_events(notif_ops->host_ctx, root_tok,
                                     &nv::host::BytesSinkCollector::callback,
                                     &ev_sink) == NV_MOD_OK);
        CHECK(ev_sink.called() && !ev_sink.violated());
        nv::host::WireReader ev_reader(ev_sink.bytes());
        CHECK(ev_reader.read_u32() == 0u && ev_reader.require_end());
        CHECK(notif_ops->cancel_all(notif_ops->host_ctx, root_tok) == NV_MOD_UNSUPPORTED);
      }
      static_assert(NV_MOD_WEB_AUTH == 1,
                    "macos_os_modules_test expects web-auth enabled");
      const auto *web_auth_ops = static_cast<const NvModWebAuthHostOps *>(
          api->get_host_ops(NV_MOD_WEB_AUTH_SERVICE_ID, NV_MOD_WEB_AUTH_SCHEMA_HASH,
                            sizeof(NvModWebAuthHostOps)));
      CHECK(web_auth_ops != nullptr);
      if (web_auth_ops != nullptr) {
        uint8_t can_auth = 0u;
        CHECK(web_auth_ops->can_authenticate(web_auth_ops->host_ctx, root_tok, &can_auth) == NV_MOD_OK);
        CHECK(can_auth == 1u);
        CHECK(web_auth_ops->cancel_session(web_auth_ops->host_ctx, root_tok) == NV_MOD_OK);
      }
      modules.clipboard().clear(root_tok);
      CHECK(!modules.clipboard().hasText(root_tok));
      CHECK(!modules.clipboard().readText(root_tok).has_value());
      modules.clipboard().writeText(root_tok, "hello-mac-pasteboard-🚀");
      CHECK(modules.clipboard().hasText(root_tok));
      auto read_back = modules.clipboard().readText(root_tok);
      CHECK(read_back.has_value() && *read_back == "hello-mac-pasteboard-🚀");
      bool clip_nul_rejected = false;
      try {
        modules.clipboard().writeText(root_tok, std::string("a\0b", 3u));
      } catch (const nv::host::DirectError &e) {
        clip_nul_rejected = (e.code() == NV_MOD_INVALID_ARG);
      }
      CHECK(clip_nul_rejected);
      int32_t async_write_st = -999;
      modules.clipboard().writeTextAsync(
          root_tok, 1001u, "hello-mac-async-write-🚀", [&](int32_t st) { async_write_st = st; });
      CHECK(async_write_st == NV_MOD_OK);
      read_back = modules.clipboard().readText(root_tok);
      CHECK(read_back.has_value() && *read_back == "hello-mac-async-write-🚀");
      modules.clipboard().clear(root_tok);
      CHECK(!modules.clipboard().hasText(root_tok));

      // Real Keychain round-trip under ephemeral service `io.github.nativeview.test.<pid>`.
      const std::string test_svc = "io.github.nativeview.test." + std::to_string(static_cast<long>(::getpid()));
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
      } catch (const nv::host::DirectError &e) {
        nul_rejected = (e.code() == NV_MOD_INVALID_ARG);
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
      CHECK(!modules.linking().canOpenUrl(root_tok, "nv-unregistered-scheme-12345://open"));
      bool targetless_rejected = false;
      try {
        (void)modules.linking().canOpenUrl(root_tok, "https:");
      } catch (const nv::host::DirectError &e) {
        targetless_rejected = (e.code() == NV_MOD_INVALID_ARG);
      }
      CHECK(targetless_rejected);

      // Non-blocking async filesystem cancel must resolve the pending callback with NV_MOD_CANCELLED.
      int cancel_calls = 0;
      int32_t cancel_status = 0;
      nv::hybrid::FilePickerOptions opts{};
      opts.title = "Cancel Test";
      opts.filters.push_back(nv::hybrid::FileFilter{"Images", {"*.png", ".jpg", "webp"}});
      modules.filesystem().pickFiles(
          root_tok, 777u, opts, [&](int32_t st, std::vector<std::string>) {
            ++cancel_calls;
            cancel_status = st;
          });
      modules.filesystem().cancel(root_tok, 777u);
      [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.03]];
      CHECK(cancel_calls == 1);
      CHECK(cancel_status == NV_MOD_CANCELLED);

      // Back-to-back off-main `startObserving()` bumps `observer_gen` before the first main-queue
      // `start_block` runs; the second call must still schedule an idempotent replacement
      // `[observer start]` rather than stranding the observer unstarted.
      {
        struct EnvSinkState {
          std::atomic<int> locale_events{0};
        } sink_state;
        auto emit_cb = +[](void *ctx, NvSurfaceToken, NvHostServiceId service_id,
                           uint32_t event_id, uint32_t, const uint8_t *, size_t) -> int32_t {
          auto *st = static_cast<EnvSinkState *>(ctx);
          if (service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID &&
              event_id == NV_MOD_SYSTEM_ENV_EVENT_LOCALE_CHANGED) {
            st->locale_events.fetch_add(1, std::memory_order_relaxed);
          }
          return NV_MOD_OK;
        };
        const NvDirectEventSink empty_sink{nullptr, nullptr};
        const NvDirectEventSink test_sink{&sink_state, emit_cb};
        nv::system_env::apple::AppleSystemEnvHost isolated_env;
        std::atomic<bool> bg_done{false};
        std::thread bg([&] {
          // Call 1 creates the observer and queues `start_block(gen=1)` without `dispatch_sync`.
          isolated_env.startObserving(empty_sink);
          // Call 2 bumps `gen=2` and installs `test_sink` before the main queue has drained
          // `start_block(gen=1)`, then awaits `read_live_theme()` on the main queue.
          isolated_env.startObserving(test_sink);
          bg_done.store(true, std::memory_order_release);
        });
        // Hold the main queue paused until Call 2 has published `test_sink` (and `gen=2`),
        // guaranteeing `start_block(gen=1)` sees the stale generation and aborts.
        while (isolated_env.notifyLocaleChanged() != NV_MOD_OK) {
          std::this_thread::yield();
        }
        // Pump the main run loop so `start_block(gen=1)` (aborts), `start_block(gen=2)` (starts
        // the observer), and Call 2's `dispatch_sync` theme read all execute in FIFO order.
        while (!bg_done.load(std::memory_order_acquire)) {
          [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.005]];
        }
        bg.join();
        [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
        sink_state.locale_events.store(0, std::memory_order_relaxed);
        [[NSNotificationCenter defaultCenter] postNotificationName:NSCurrentLocaleDidChangeNotification
                                                            object:nil];
        [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.03]];
        CHECK(sink_state.locale_events.load(std::memory_order_relaxed) == 1);
        isolated_env.stopObserving();
        [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
        [[NSNotificationCenter defaultCenter] postNotificationName:NSCurrentLocaleDidChangeNotification
                                                            object:nil];
        [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
        CHECK(sink_state.locale_events.load(std::memory_order_relaxed) == 1);
      }
    }

    // Load real Direct-FFI cdylib through RCTNvMacComponentView / libnv_runtime.
    RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 200)];
    CHECK(view.nvHost != nil);

    __block BOOL exercise_called = NO;
    __block BOOL exercise_ok = NO;
    __block NSString *exercise_detail = @"";
    view.onNvEvent = ^(NSString *name, NSDictionary *payload) {
      if ([name isEqualToString:@"onExerciseAll"]) {
        exercise_called = YES;
        exercise_ok = [payload[@"value"][@"ok"] boolValue];
        exercise_detail = payload[@"value"][@"detail"] ?: @"";
      }
    };

    NSError *err = nil;
    CHECK([view loadNvDylibAtPath:@NV_TEST_DIRECT_FFI_DYLIB surfaceId:42u error:&err]);
    if (err != nil) {
      std::fprintf(stderr, "loadNvDylibAtPath error: %s\n", err.localizedDescription.UTF8String);
    }

    // Dispatch custom event `exercise_all` to invoke all 6 registered OS modules from inside the cdylib.
    {
      NSData *nameData = [@"exercise_all" dataUsingEncoding:NSUTF8StringEncoding];
      const uint32_t words[1] = {static_cast<uint32_t>(nameData.length)};
      [view.nvHost dispatchTableEvent:0u
                              forTable:NV_TABLE_CUSTOM
                                nodeId:1u
                                 flags:NV_EVENT_FLAG_CUSTOM_NAMED
                               payload:words
                          payloadCount:1u
                                 bytes:nameData];
      // Pump runloop + tick so inline async completion & emitted events flush cleanly.
      [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
      [view.nvHost renderFrame];
    }

    CHECK(exercise_called);
    if (!exercise_ok) {
      std::fprintf(stderr, "exercise_all failed: %s\n", exercise_detail.UTF8String ?: "");
    }
    CHECK(exercise_ok);
    NSString *summary1 = label_text(view, 2u);
    CHECK(summary1 != nil && [summary1 containsString:@"async=1"]);
    CHECK([summary1 containsString:@"theme_ev="]);

    // An incoming deep link is queued, the payload-free `url_received` wakes the cdylib, and the
    // cdylib drains it via `take_pending_url` exactly once (nothing remains queued).
    CHECK(modules.linking().handleIncomingUrl("  nv://demo/route?id=9\n") == NV_MOD_OK);
    CHECK(modules.linking().handleIncomingUrl("not a url") == NV_MOD_INVALID_ARG);
    [view.nvHost renderFrame];
    NSString *summary_url = label_text(view, 2u);
    CHECK(summary_url != nil && [summary_url containsString:@"url_ev=1"]);
    CHECK([summary_url containsString:@"url=nv://demo/route?id=9"]);
    CHECK(!modules.linking().takePendingUrl(NvSurfaceToken{0u, 0u}).has_value());

    // Push a distinct retained `theme_changed` snapshot and mark state, then execute a REAL Tier-2
    // `cdylib` hot reload and prove the newly reloaded app automatically receives the retained
    // `theme_changed` snapshot via `DirectEventHub` replay!
    {
      NSData *markName = [@"mark_state" dataUsingEncoding:NSUTF8StringEncoding];
      const uint32_t words[1] = {static_cast<uint32_t>(markName.length)};
      [view.nvHost dispatchTableEvent:0u
                              forTable:NV_TABLE_CUSTOM
                                nodeId:1u
                                 flags:NV_EVENT_FLAG_CUSTOM_NAMED
                               payload:words
                          payloadCount:1u
                                 bytes:markName];
      [view.nvHost renderFrame];
    }
    nv::hybrid::RawThemeSnapshot dark_snap{};
    dark_snap.colorScheme = nv::hybrid::RawColorScheme::Dark;
    dark_snap.contrast = nv::hybrid::RawContrastLevel::High;
    dark_snap.reducedMotion = true;
    dark_snap.reducedTransparency = false;
    dark_snap.accentRgba = 0x123456FFu;
    dark_snap.fontScaleX1000 = 1000u;
    dark_snap.scaleFactorX100 = 200u;
    CHECK(modules.systemEnv().notifyThemeChanged(dark_snap) >= 0);
    [view.nvHost renderFrame];
    NSString *pre_reload = label_text(view, 2u);
    CHECK(pre_reload != nil && [pre_reload containsString:@"state=reloaded_ok"]);
    CHECK([pre_reload containsString:@"scheme=2"]);
    CHECK([pre_reload containsString:@"accent=123456FF"]);

    // Tier-2 hot reload!
    err = nil;
    CHECK([view reloadNvDylibAtPath:@NV_TEST_DIRECT_FFI_DYLIB error:&err]);
    if (err != nil) {
      std::fprintf(stderr, "reloadNvDylibAtPath error: %s\n", err.localizedDescription.UTF8String);
    }
    [view.nvHost renderFrame];
    NSString *post_reload = label_text(view, 2u);
    CHECK(post_reload != nil && [post_reload containsString:@"state=reloaded_ok"]);
    CHECK([post_reload containsString:@"scheme=2"]);
    CHECK([post_reload containsString:@"accent=123456FF"]);
    CHECK([post_reload containsString:@"theme_ev=1"]);

    // Clean teardown: destroy view first, then verify real `NvMacWindowManager` teardown under
    // active `HostOpsKeepAlive` leases (`closeAllWindows` inside `@autoreleasepool` BEFORE
    // `unregisterAll()` — proves zero `unregister_and_wait` deadlock!).
    view = nil;
    @autoreleasepool {
      NvMacWindowManager *wm = [[NvMacWindowManager alloc] init];
      NvAppKitSurfaceView *winView =
          [wm openWindowWithSurfaceId:99u title:@"Teardown Lease Test" frame:NSMakeRect(0, 0, 320, 200) present:NO];
      CHECK(winView != nil);
      NSError *winErr = nil;
      CHECK([winView loadNvDylibAtPath:@NV_TEST_DIRECT_FFI_DYLIB surfaceId:99u error:&winErr]);
      NSData *exName = [@"exercise_all" dataUsingEncoding:NSUTF8StringEncoding];
      const uint32_t exWords[1] = {static_cast<uint32_t>(exName.length)};
      [winView.nvHost dispatchTableEvent:0u
                                 forTable:NV_TABLE_CUSTOM
                                   nodeId:1u
                                    flags:NV_EVENT_FLAG_CUSTOM_NAMED
                                  payload:exWords
                             payloadCount:1u
                                    bytes:exName];
      [winView.nvHost renderFrame];
      // Close via window manager exactly as `NvMacAppDelegate.applicationWillTerminate:` does.
      [wm closeAllWindows];
      wm = nil;
    }
    modules.unregisterAll();

    // Verify `.app` bundle auto-discovery & Info.plist defaults + CLI override precedence.
    {
      NSString *tmpDir = [NSTemporaryDirectory()
          stringByAppendingPathComponent:[NSString stringWithFormat:@"nv_bundle_test_%ld",
                                                                    static_cast<long>(::getpid())]];
      NSString *fwDir = [tmpDir stringByAppendingPathComponent:@"Demo.app/Contents/Frameworks"];
      [[NSFileManager defaultManager] createDirectoryAtPath:fwDir
                                withIntermediateDirectories:YES
                                                 attributes:nil
                                                      error:nil];
      NSString *fakeDylib = [fwDir stringByAppendingPathComponent:@"libnv_app.dylib"];
      [@"stub" writeToFile:fakeDylib atomically:YES encoding:NSUTF8StringEncoding error:nil];

      NSDictionary<NSString *, id> *plist = @{
        @"CFBundleDisplayName" : @"Camera Studio",
        @"CFBundleName" : @"FallbackName",
        @"NvPresence" : @"adaptive",
        @"NvWindowWidth" : @1024,
        @"NvWindowHeight" : @768,
      };
      nv::host::LaunchOptions bundleOpts;
      NSString *title = nil;
      nv::macos::apply_bundle_defaults(bundleOpts, plist, fwDir, true, &title);
      CHECK(bundleOpts.dylib_path == std::string(fakeDylib.UTF8String));
      CHECK(title != nil && [title isEqualToString:@"Camera Studio"]);
      CHECK(bundleOpts.presence == 3u);
      CHECK(bundleOpts.width == 1024 && bundleOpts.height == 768);

      // Non-bundled binary (`is_app_bundle = false`) without CLI overrides ignores plist & dylib.
      {
        nv::host::LaunchOptions bareOpts;
        NSString *bareTitle = nil;
        nv::macos::apply_bundle_defaults(bareOpts, plist, fwDir, false, &bareTitle);
        CHECK(bareOpts.dylib_path.empty());
        CHECK(bareTitle == nil);
        CHECK(bareOpts.presence == 1u);
        CHECK(bareOpts.width == 640 && bareOpts.height == 420);
      }

      // Directory named `libnv_app.dylib` must NOT be mistaken for a dylib file.
      {
        NSString *dirFw = [tmpDir stringByAppendingPathComponent:@"Dir.app/Contents/Frameworks"];
        NSString *fakeDirDylib = [dirFw stringByAppendingPathComponent:@"libnv_app.dylib"];
        [[NSFileManager defaultManager] createDirectoryAtPath:fakeDirDylib
                                  withIntermediateDirectories:YES
                                                   attributes:nil
                                                        error:nil];
        nv::host::LaunchOptions dirOpts;
        nv::macos::apply_bundle_defaults(dirOpts, @{}, dirFw, true, nullptr);
        CHECK(dirOpts.dylib_path.empty());
      }

      // Malformed Info.plist values (@YES, string width, INFINITY, 1e20, negative, invalid presence).
      for (NSDictionary<NSString *, id> *badPlist in @[
             @{@"NvWindowWidth" : @YES, @"NvWindowHeight" : @NO, @"NvPresence" : @"bogus"},
             @{@"NvWindowWidth" : @"1024", @"NvWindowHeight" : @(INFINITY)},
             @{@"NvWindowWidth" : @(1e20), @"NvWindowHeight" : @(-5)},
             @{@"NvWindowWidth" : @(NAN), @"NvWindowHeight" : @0},
           ]) {
        nv::host::LaunchOptions badOpts;
        nv::macos::apply_bundle_defaults(badOpts, badPlist, @"", true, nullptr);
        CHECK(badOpts.presence == 1u);
        CHECK(badOpts.width == 640 && badOpts.height == 420);
      }

      // Explicit CLI values override Info.plist defaults and `--dylib` / `--pair-connect` / `--frame0`.
      nv::host::LaunchOptions cliOpts;
      const char *cliArgv[] = {"shell", "-psn_0_12345", "--dylib", "/custom/app.dylib",
                               "--presence=standard", "--width", "900", "--height", "500",
                               "--frame0", "/tmp/explicit.nv02"};
      std::string cliErr;
      CHECK(nv::host::parse_launch_args(11, cliArgv, cliOpts, &cliErr) == nv::host::LaunchParse::Run);
      CHECK(cliOpts.frame0_path == "/tmp/explicit.nv02");
      NSString *cliTitle = nil;
      nv::macos::apply_bundle_defaults(cliOpts, plist, fwDir, true, &cliTitle);
      CHECK(cliOpts.dylib_path == "/custom/app.dylib");
      CHECK(cliOpts.frame0_path == "/tmp/explicit.nv02");
      CHECK(cliTitle != nil && [cliTitle isEqualToString:@"Camera Studio"]);
      CHECK(cliOpts.presence == 1u);
      CHECK(cliOpts.width == 900 && cliOpts.height == 500);

      // `--frame0=` form and empty value validation + `.app` bundle default cache path.
      {
        nv::host::LaunchOptions f0Eq;
        const char *eqArgv[] = {"shell", "--frame0=/tmp/eq.nv02"};
        CHECK(nv::host::parse_launch_args(2, eqArgv, f0Eq, &cliErr) == nv::host::LaunchParse::Run);
        CHECK(f0Eq.frame0_path == "/tmp/eq.nv02");

        nv::host::LaunchOptions f0Bad;
        const char *badArgv[] = {"shell", "--frame0="};
        CHECK(nv::host::parse_launch_args(2, badArgv, f0Bad, &cliErr) == nv::host::LaunchParse::Error);

        NSMutableDictionary<NSString *, id> *idPlist = [plist mutableCopy];
        idPlist[@"CFBundleIdentifier"] = @"io.github.nativeview.camera-studio";
        nv::host::LaunchOptions bundleF0Opts;
        nv::macos::apply_bundle_defaults(bundleF0Opts, idPlist, fwDir, true, nullptr);
        CHECK(!bundleF0Opts.frame0_path.empty());
        CHECK(bundleF0Opts.frame0_path.ends_with("/io.github.nativeview.camera-studio/frame0.nv02"));

        // Non-bundle CLI launch never enables default Frame-0 path unless `--frame0` is passed.
        nv::host::LaunchOptions nonBundleOpts;
        nv::macos::apply_bundle_defaults(nonBundleOpts, idPlist, fwDir, false, nullptr);
        CHECK(nonBundleOpts.frame0_path.empty());
      }

      // Frame-0 build-id / env-hash determinism, save -> cold boot -> live attach, and mismatch invalidation.
      {
        nv::host::testing::ScratchDir f0Dir("nv-macos-frame0-test");
        NSString *f0Path = [NSString stringWithUTF8String:f0Dir.file("nested/frame0.nv02").c_str()];
        NSDictionary<NSString *, id> *plistA = @{
          @"CFBundleIdentifier" : @"io.github.nativeview.test",
          @"CFBundleShortVersionString" : @"1.0.0",
          @"CFBundleVersion" : @"10",
        };
        NSDictionary<NSString *, id> *plistB = @{
          @"CFBundleIdentifier" : @"io.github.nativeview.test",
          @"CFBundleShortVersionString" : @"1.0.1",
          @"CFBundleVersion" : @"11",
        };
        const uint64_t buildA = nv::macos::compute_frame0_build_id(@NV_TEST_DIRECT_FFI_DYLIB, plistA, nil);
        const uint64_t buildA2 = nv::macos::compute_frame0_build_id(@NV_TEST_DIRECT_FFI_DYLIB, plistA, nil);
        const uint64_t buildB = nv::macos::compute_frame0_build_id(@NV_TEST_DIRECT_FFI_DYLIB, plistB, nil);
        CHECK(buildA != 0u && buildA == buildA2 && buildA != buildB);

        const uint64_t envLight = nv::macos::compute_frame0_env_hash(NO, 2.0, @{@"title" : @"CachedTitle"});
        const uint64_t envDark = nv::macos::compute_frame0_env_hash(YES, 2.0, @{@"title" : @"CachedTitle"});
        const uint64_t envScale = nv::macos::compute_frame0_env_hash(NO, 1.0, @{@"title" : @"CachedTitle"});
        const uint64_t envOther = nv::macos::compute_frame0_env_hash(NO, 2.0, @{@"title" : @"OtherTitle"});
        CHECK(envLight != envDark && envLight != envScale && envLight != envOther);

        {
          RCTNvMacComponentView *src = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
          CHECK(nv::macos::attach_surface_with_props(
              src, api, nullptr, 1u, @"main", nil, @{@"title" : @"CachedTitle"}, nil,
              &nv::apple::DemoApp::get_interface, nullptr, nullptr));
          CHECK(nv::macos::ensure_parent_directory(f0Path));
          NSError *err = nil;
          CHECK([src saveFrame0ToPath:f0Path appBuildId:buildA envHash:envLight error:&err] && err == nil);
          [src teardownNvSession];
        }
        {
          RCTNvMacComponentView *cold = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
          NSError *err = nil;
          CHECK([cold bootFrame0FromPath:f0Path appBuildId:buildA envHash:envLight error:&err]);
          CHECK(cold.hasReplayedFrame0 && cold.nvNodeCount == 5u);
          CHECK([label_text(cold, nv::apple::DemoApp::kTitle) isEqualToString:@"CachedTitle"]);
          CHECK(nv::macos::attach_surface_with_props(
              cold, api, nullptr, 1u, @"main", nil, @{@"title" : @"LiveTitle"}, nil,
              &nv::apple::DemoApp::get_interface, nullptr, &err));
          CHECK([label_text(cold, nv::apple::DemoApp::kTitle) isEqualToString:@"LiveTitle"]);
          [cold simulatePressOnNodeId:nv::apple::DemoApp::kButton atPoint:CGPointMake(4, 4)];
          CHECK([label_text(cold, nv::apple::DemoApp::kLabel) isEqualToString:@"Clicks: 1"]);
          [cold teardownNvSession];
        }
        {
          RCTNvMacComponentView *mismatch = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
          CHECK(![mismatch bootFrame0FromPath:f0Path appBuildId:buildA envHash:envDark error:nil]);
          CHECK(!mismatch.hasReplayedFrame0);
          CHECK([mismatch attachNvInterface:&nv::apple::DemoApp::get_interface surfaceId:1u]);
          CHECK([label_text(mismatch, nv::apple::DemoApp::kLabel) isEqualToString:@"Clicks: 0"]);
          [mismatch teardownNvSession];
        }

        // Shared macOS Fast-Launch C11 ABI: opt-out switches, coordinate alignment, and snapshot save/reload.
        {
          NvMacosFastLaunchConfig disCfg{};
          disCfg.content_width = 640;
          disCfg.content_height = 420;
          disCfg.disable_fast_launch = 1u;
          NvMacosFastLaunchHandle hDis = nv_macos_fast_launch_begin(&disCfg);
          CHECK(hDis != nullptr && !nv_macos_fast_launch_is_enabled(hDis));
          CHECK(nv_macos_fast_launch_planned_rect(hDis).valid == 0u);
          nv_macos_fast_launch_destroy(hDis);

          ::setenv("NV_DISABLE_SKYLIGHT_LAUNCH", "1", 1);
          ::setenv("NV_DISABLE_APPKIT_SWIZZLE", "1", 1);
          const double scale = nv_macos_fast_launch_primary_scale();
          const uint32_t pxW = static_cast<uint32_t>(std::lround(400.0 * scale));
          const uint32_t pxH = static_cast<uint32_t>(std::lround(300.0 * scale));
          std::vector<uint8_t> pixels(static_cast<size_t>(pxW) * pxH * 4u, 0xCCu);
          CHECK(nv_macos_fast_launch_save_snapshot(
              f0Path.UTF8String, pixels.data(), pxW, pxH, pxW * 4u,
              NV_MACOS_FAST_LAUNCH_PIXELS_BGRA8_PREMUL, 400, 300, static_cast<float>(scale),
              32.0f, buildA, envLight, false, nullptr));

          NvMacosFastLaunchConfig warmCfg{};
          warmCfg.content_width = 400;
          warmCfg.content_height = 300;
          warmCfg.theme = NV_MACOS_FAST_LAUNCH_THEME_LIGHT;
          warmCfg.frame0_path = reinterpret_cast<const uint8_t*>(f0Path.UTF8String);
          warmCfg.app_build_id = buildA;
          warmCfg.env_hash = envLight;
          NvMacosFastLaunchHandle hWarm = nv_macos_fast_launch_begin(&warmCfg);
          CHECK(hWarm != nullptr && nv_macos_fast_launch_is_enabled(hWarm));
          const NvMacosFastLaunchRect pr = nv_macos_fast_launch_planned_rect(hWarm);
          CHECK(pr.valid == 1u && pr.skylight_active == 0u && pr.snapshot_hit == 1u);
          CHECK(pr.frame_h == pr.content_h + pr.titlebar_h && pr.content_y == pr.frame_y);
          nv_macos_fast_launch_destroy(hWarm);

          warmCfg.app_build_id = buildB;
          NvMacosFastLaunchHandle hMiss = nv_macos_fast_launch_begin(&warmCfg);
          CHECK(hMiss != nullptr && nv_macos_fast_launch_planned_rect(hMiss).snapshot_hit == 0u);
          nv_macos_fast_launch_destroy(hMiss);

          // Snapshot overflow/cap/corrupt/non-regular rejection + post-handoff animation restore.
          CHECK(!nv_macos_fast_launch_save_snapshot(f0Path.UTF8String, pixels.data(), 0x40000001u, 1u, 4u,
              NV_MACOS_FAST_LAUNCH_PIXELS_BGRA8_PREMUL, 400, 300, static_cast<float>(scale), 32.0f, buildA, envLight, false, nullptr));
          CHECK(!nv_macos_fast_launch_save_snapshot(f0Path.UTF8String, pixels.data(), 16385u, 1u, 16385u * 4u,
              NV_MACOS_FAST_LAUNCH_PIXELS_BGRA8_PREMUL, 400, 300, static_cast<float>(scale), 32.0f, buildA, envLight, false, nullptr));
          NSData *validSnap = [NSData dataWithContentsOfFile:[f0Path stringByAppendingString:@".snap"]];
          CHECK(validSnap != nil && validSnap.length > 64u);
          auto checkReject = [&](NSData *payload, const char *suffix) {
            const std::string p = f0Dir.file(suffix);
            [payload writeToFile:[NSString stringWithUTF8String:(p + ".snap").c_str()] atomically:YES];
            NvMacosFastLaunchConfig c = warmCfg;
            c.app_build_id = buildA; c.frame0_path = reinterpret_cast<const uint8_t*>(p.c_str());
            NvMacosFastLaunchHandle h = nv_macos_fast_launch_begin(&c);
            CHECK(h != nullptr && nv_macos_fast_launch_planned_rect(h).snapshot_hit == 0u);
            nv_macos_fast_launch_destroy(h);
          };
          checkReject([NSData dataWithBytes:"NVSP" length:4u], "trunc.nv02");
          if (validSnap.length >= 64u) {
            auto forge = [&](uint32_t w, uint32_t h, uint32_t bpr, bool badHash) {
              NSMutableData *d = [NSMutableData dataWithLength:64u + static_cast<size_t>(bpr) * h];
              auto *hdr = static_cast<uint8_t *>(d.mutableBytes);
              std::memcpy(hdr, validSnap.bytes, 64u);
              std::memcpy(hdr + 32, &w, 4); std::memcpy(hdr + 36, &h, 4); std::memcpy(hdr + 40, &bpr, 4);
              uint64_t hash = nv_xxh64(hdr, 56u, UINT64_C(0x4E56534E41503031)) ^ (badHash ? 1u : 0u);
              std::memcpy(hdr + 56, &hash, 8);
              return d;
            };
            checkReject(forge(0x40000001u, 1u, 4u, false), "overflow.nv02");
            checkReject(forge(16385u, 1u, 16385u * 4u, false), "toowide.nv02");
            checkReject(forge(pxW, pxH, pxW * 4u, true), "badhash.nv02");
          }
          const std::string dirBase = f0Dir.file("dirsnap.nv02");
          [[NSFileManager defaultManager] createDirectoryAtPath:[NSString stringWithUTF8String:(dirBase + ".snap").c_str()]
                                    withIntermediateDirectories:YES attributes:nil error:nil];
          warmCfg.app_build_id = buildA; warmCfg.frame0_path = reinterpret_cast<const uint8_t*>(dirBase.c_str());
          NvMacosFastLaunchHandle hDir = nv_macos_fast_launch_begin(&warmCfg);
          CHECK(hDir != nullptr && nv_macos_fast_launch_planned_rect(hDir).snapshot_hit == 0u);
          auto makeWin = [] {
            return [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 200, 120)
                styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:YES];
          };
          NSWindow *w1 = makeWin(), *w2 = makeWin();
          nv_macos_fast_launch_prepare_window(hDir, (__bridge void *)w1);
          CHECK(w1.animationBehavior == NSWindowAnimationBehaviorNone);
          nv_macos_fast_launch_handoff(hDir, nullptr, false);
          nv_macos_fast_launch_prepare_window(hDir, (__bridge void *)w2);
          CHECK(w2.animationBehavior == NSWindowAnimationBehaviorDefault);
          nv_macos_fast_launch_destroy(hDir);
          ::unsetenv("NV_DISABLE_SKYLIGHT_LAUNCH");
          ::unsetenv("NV_DISABLE_APPKIT_SWIZZLE");
        }
      }

      [[NSFileManager defaultManager] removeItemAtPath:tmpDir error:nil];
    }
  }

  if (g_failures > 0) {
    std::fprintf(stderr, "macos_os_modules_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("macos_os_modules_test: PASS\n");
  return 0;
}
