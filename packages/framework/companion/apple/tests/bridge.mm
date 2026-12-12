#import <AppKit/AppKit.h>
#import <nv/apple/appkit_surface_view.h>
#import <nv/apple/component_host.h>
#import <nv/companion/apple/bridge.h>

#include <atomic>
#include <cstdio>
#include <cstdlib>

namespace {

int gPluginCalls = 0;

void record_plugins(void *surface_view, void *ctx) {
  (void)surface_view;
  if (ctx != nullptr) {
    *static_cast<int *>(ctx) += 1;
  }
}

void require(bool cond, const char *msg) {
  if (!cond) {
    std::fprintf(stderr, "FAIL: %s\n", msg);
    std::exit(1);
  }
}

void pump_main_runloop(double seconds) {
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:seconds]];
}

NSWindow *find_dev_sheet_panel() {
  for (NSWindow *win in NSApp.windows) {
    if ([win.title isEqualToString:@"Native View Dev Sheet"]) {
      return win;
    }
  }
  return nil;
}

void test_allow_local_dev_parsing() {
  nv_companion_apple_teardown();

  // Default (unset) must be 0 unconditionally, even in Debug builds.
  unsetenv("NV_COMPANION_ALLOW_LOCAL_DEV");
  require(!nv_companion_apple_open_url(@"http://127.0.0.1:8080/"),
          "unset NV_COMPANION_ALLOW_LOCAL_DEV must default to 0 (reject loopback http://)");
  require(!nv_companion_apple_open_url(@"http://localhost:3000/"),
          "unset NV_COMPANION_ALLOW_LOCAL_DEV must reject http://localhost");
  require(!nv_companion_apple_open_url(@"http://[::1]:8080/"),
          "unset NV_COMPANION_ALLOW_LOCAL_DEV must reject http://[::1]");
  require(!nv_companion_apple_has_pending_urls(),
          "rejected loopback URLs must not be queued");

  // Prefix-matching / non-exact values must be rejected.
  const char *rejectedValues[] = {"0", "false", "FALSE", "trueish", "true1", "10", "yes", "on", ""};
  for (const char *val : rejectedValues) {
    setenv("NV_COMPANION_ALLOW_LOCAL_DEV", val, 1);
    require(!nv_companion_apple_open_url(@"http://127.0.0.1:8080/"),
            "non-exact NV_COMPANION_ALLOW_LOCAL_DEV value must not enable local dev");
  }
  require(!nv_companion_apple_has_pending_urls(),
          "rejected NV_COMPANION_ALLOW_LOCAL_DEV checks must not queue URLs");

  // Exact "1" and case-insensitive "true" must enable loopback http:// (including off-main-thread).
  const char *acceptedValues[] = {"1", "true", "TRUE", "True", " true "};
  for (const char *val : acceptedValues) {
    setenv("NV_COMPANION_ALLOW_LOCAL_DEV", val, 1);
    require(nv_companion_apple_open_url(@"http://127.0.0.1:8080/"),
            "exact NV_COMPANION_ALLOW_LOCAL_DEV='1'|'true' must accept loopback http://");
    require(!nv_companion_apple_open_url(@"http://example.com/"),
            "non-loopback http:// must still be rejected in local dev mode");
    require(!nv_companion_apple_open_url(@"http://user:pass@127.0.0.1:8080/"),
            "loopback http:// with userinfo@ must still be rejected");
    nv_companion_apple_teardown();
  }

  // Verify off-main-thread loopback filtering before attach queues cleanly on main thread.
  setenv("NV_COMPANION_ALLOW_LOCAL_DEV", "true", 1);
  dispatch_semaphore_t sem = dispatch_semaphore_create(0);
  __block bool bgLoopbackAccepted = false;
  __block bool bgRemoteRejected = false;
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
    bgLoopbackAccepted = nv_companion_apple_open_url(@"http://127.0.0.1:8080/");
    bgRemoteRejected = !nv_companion_apple_open_url(@"http://example.com/");
    dispatch_semaphore_signal(sem);
  });
  dispatch_semaphore_wait(sem, DISPATCH_TIME_FOREVER);
  pump_main_runloop(0.05);
  require(bgLoopbackAccepted, "off-main-thread loopback http:// must be accepted when local dev=true");
  require(bgRemoteRejected, "off-main-thread non-loopback http:// must be rejected");
  require(nv_companion_apple_has_pending_urls(), "off-main-thread pre-attach URL must queue on main thread");
  nv_companion_apple_teardown();
}

void test_pair_url_classification() {
  nv_companion_apple_teardown();
  require(nv_companion_apple_is_pair_url(@"nv://pair?host=127.0.0.1&quic=8091"),
          "nv://pair?host=... must classify as pair URL");
  require(nv_companion_apple_is_pair_url(@"NV://PAIR?host=127.0.0.1&wss=8092"),
          "case-insensitive NV://PAIR must classify as pair URL");
  require(!nv_companion_apple_is_pair_url(@"wss://127.0.0.1:8091"),
          "direct wss:// endpoint must not classify as nv://pair URL");
  require(!nv_companion_apple_is_pair_url(@"quic://127.0.0.1:8091"),
          "direct quic:// endpoint must not classify as nv://pair URL");
  require(!nv_companion_apple_is_pair_url(@"https://example.com/app"),
          "https:// must not classify as nv://pair URL");
  require(!nv_companion_apple_is_pair_url(@"nv://open?url=https%3A%2F%2Fexample.com"),
          "nv://open must not classify as nv://pair URL");
  require(!nv_companion_apple_is_pair_url(nil), "nil must not classify as pair URL");

  // Non-Companion mode (--dylib / bundled NvApp.framework) must never intercept incoming URLs.
  require(!nv_companion_apple_route_url(@"https://example.com/deep", false),
          "route_url with allow_pre_attach=false must not intercept when not attached");
  require(!nv_companion_apple_has_pending_urls(),
          "unintercepted URLs must not be queued into Companion");

  // Direct wss:// / quic:// pair endpoints bypass Companion unless a cold-launch URL was queued.
  require(nv_companion_apple_should_attach_for_pair(nil), "nil pair should attach Companion");
  require(nv_companion_apple_should_attach_for_pair(@"nv://pair?host=127.0.0.1&quic=8091"),
          "nv://pair should attach Companion");
  require(!nv_companion_apple_should_attach_for_pair(@"wss://127.0.0.1:8091"),
          "direct wss:// pair endpoint should bypass Companion");
  require(!nv_companion_apple_should_attach_for_pair(@"quic://127.0.0.1:8091"),
          "direct quic:// pair endpoint should bypass Companion");
  NvAppKitSurfaceView *probeView = [[NvAppKitSurfaceView alloc] initWithFrame:NSMakeRect(0, 0, 320, 240)];
  require(!nv_companion_apple_macos_try_attach((__bridge void *)probeView, 1u,
                                               @"wss://127.0.0.1:8091", nullptr, nullptr),
          "macos_try_attach must bypass Companion for direct wss:// pair endpoint");
  require(!nv_companion_apple_is_attached(),
          "Companion must stay unattached after direct wss:// bypass");
  [probeView teardownNvSession];
}

void test_render_frame_hook_reentrancy() {
  NvAppKitSurfaceView *view = [[NvAppKitSurfaceView alloc] initWithFrame:NSMakeRect(0, 0, 320, 240)];
  NvAppleComponentHost *host = view.nvHost;
  require(host != nil, "test view must have NvAppleComponentHost");

  __block int beforeCalls = 0;
  __block int afterCalls = 0;
  __weak NvAppleComponentHost *weakHost = host;
  host.onBeforeFrame = ^{
    beforeCalls += 1;
    // Clear our own block while executing to verify strong local retain in renderFrame.
    weakHost.onBeforeFrame = nil;
  };
  host.onAfterFrame = ^{
    afterCalls += 1;
    weakHost.onAfterFrame = nil;
    [weakHost teardownSession];
  };
  [host renderFrame];
  require(beforeCalls == 1, "onBeforeFrame must fire once even when self-clearing");
  require(afterCalls == 1, "onAfterFrame must fire once and safely survive teardownSession");
  [view teardownNvSession];
}

}  // namespace

int main() {
  @autoreleasepool {
    setenv("NV_COMPANION_DATA_DIR", "in-memory", 1);

    [NSApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];

    // 0. Verify NV_COMPANION_ALLOW_LOCAL_DEV default=0 and exact "1"/"true" parsing, plus pair URL helper.
    test_allow_local_dev_parsing();
    test_pair_url_classification();
    test_render_frame_hook_reentrancy();

    setenv("NV_COMPANION_ALLOW_LOCAL_DEV", "1", 1);

    // 1. Non-Companion & disallowed URLs are rejected so OS linking / web-auth keeps handling them.
    require(!nv_companion_apple_is_attached(), "Companion must report not attached initially");
    require(!nv_companion_apple_open_url(@"nv-auth://callback?code=123"),
            "nv-auth:// must not be claimed by Companion");
    require(!nv_companion_apple_open_url(@"file:///etc/passwd"),
            "file:// must not be claimed by Companion");
    require(!nv_companion_apple_open_url(@"mailto:test@example.com"),
            "mailto: must not be claimed by Companion");
    require(!nv_companion_apple_open_url(@"http://example.com/app"),
            "non-loopback http:// must not be claimed by Companion");
    require(!nv_companion_apple_open_url(@"http://user:pass@127.0.0.1:8080/"),
            "http:// with userinfo@ must be rejected");
    require(!nv_companion_apple_open_url(@"nv://unknown-cmd"),
            "unknown nv:// command must not be claimed");

    // 2. Cold-launch Companion URL before attach is accepted & queued.
    require(!nv_companion_apple_has_pending_urls(), "no pending URLs before queueing");
    require(nv_companion_apple_open_url(@"nv://home"),
            "nv://home before attach should be accepted and queued");
    require(nv_companion_apple_has_pending_urls(), "queued cold-launch URL must be reported pending");

    // 3. Create primary surface view and attach CompanionLauncherApp.
    NvAppKitSurfaceView *rootView = [[NvAppKitSurfaceView alloc] initWithFrame:NSMakeRect(0, 0, 640, 480)];
    require(rootView.nvHost != nil, "primary NvAppKitSurfaceView must have a live NvAppleComponentHost");
    require(rootView.nvHost.runtimeHandle != nullptr, "primary host must expose live NvRuntimeHandle");

    require(nv_companion_apple_macos_attach((__bridge void *)rootView, 1u, &record_plugins, &gPluginCalls),
            "nv_companion_apple_macos_attach must succeed");
    require(nv_companion_apple_is_attached(), "Companion must report attached after attach");
    require(!nv_companion_apple_has_pending_urls(), "pending URLs must drain on attach");
    require(!nv_companion_apple_is_guest_active(), "launcher starts with guest inactive");
    require(rootView.nvNodeCount > 0u, "CompanionLauncherApp must publish live scene nodes");

    // 4. Companion menu bar is installed with Dev Sheet / Return Home / Reload + proper validation.
    NSMenu *mainMenu = NSApp.mainMenu;
    require(mainMenu != nil, "Companion attach must install NSApp.mainMenu");
    NSMenuItem *companionItem = [mainMenu itemWithTitle:@"Companion"];
    require(companionItem != nil && companionItem.submenu != nil, "Companion submenu must exist");
    NSMenuItem *devSheetItem = [companionItem.submenu itemWithTitle:@"Dev Sheet"];
    NSMenuItem *homeItem = [companionItem.submenu itemWithTitle:@"Return Home"];
    NSMenuItem *reloadItem = [companionItem.submenu itemWithTitle:@"Reload"];
    require(devSheetItem != nil && homeItem != nil && reloadItem != nil,
            "Companion submenu must contain Dev Sheet, Return Home, and Reload");
    require([devSheetItem.target respondsToSelector:@selector(validateMenuItem:)],
            "menu target must implement NSMenuItemValidation");
    id<NSMenuItemValidation> validator = devSheetItem.target;
    require([validator validateMenuItem:devSheetItem], "Dev Sheet menu item must always be enabled");
    require(![validator validateMenuItem:homeItem], "Return Home must be disabled while on Launcher");
    require(![validator validateMenuItem:reloadItem], "Reload must be disabled while on Launcher");

    // 5. Open Dev Sheet via menu item action -> mounts secondary NSPanel + SurfaceRuntime.
    require(!nv_companion_apple_is_dev_sheet_open(), "Dev Sheet starts closed");
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Warc-performSelector-leaks"
    [devSheetItem.target performSelector:devSheetItem.action withObject:devSheetItem];
#pragma clang diagnostic pop
    require(nv_companion_apple_is_dev_sheet_open(), "Dev Sheet must open via Companion menu item");
    require(gPluginCalls == 1, "register_plugins callback must run for Dev Sheet surface view");

    // Verify the secondary Dev Sheet panel actually hosts a live NvAppKitSurfaceView with reserved surfaceId.
    NSWindow *devPanel = find_dev_sheet_panel();
    require(devPanel != nil, "Dev Sheet NSPanel must exist in NSApp.windows");
    require([devPanel.contentView isKindOfClass:[NvAppKitSurfaceView class]],
            "Dev Sheet panel contentView must be NvAppKitSurfaceView");
    NvAppKitSurfaceView *devSurface = (NvAppKitSurfaceView *)devPanel.contentView;
    require(devSurface.nvSurfaceId == NV_COMPANION_APPLE_DEV_SHEET_SURFACE_ID,
            "Dev Sheet must use reserved non-colliding surfaceId");
    require(devSurface.nvNodeCount > 0u, "DevSheetApp must publish live scene nodes");

    // 6. Poll, go_home, and concurrent off-main-thread URL delivery succeed cleanly without races.
    require(nv_companion_apple_poll() >= 0, "nv_companion_apple_poll must succeed");
    require(nv_companion_apple_go_home(), "nv_companion_apple_go_home must succeed");

    dispatch_group_t grp = dispatch_group_create();
    std::atomic<int> acceptedBg{0};
    std::atomic<int> rejectedBg{0};
    std::atomic<int> *acceptedPtr = &acceptedBg;
    std::atomic<int> *rejectedPtr = &rejectedBg;
    dispatch_queue_t bgQueue = dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0);
    for (int i = 0; i < 8; ++i) {
      dispatch_group_async(grp, bgQueue, ^{
        if (nv_companion_apple_open_url(@"nv://home")) {
          acceptedPtr->fetch_add(1, std::memory_order_relaxed);
        }
        if (!nv_companion_apple_open_url(@"nv-auth://callback?code=bg")) {
          rejectedPtr->fetch_add(1, std::memory_order_relaxed);
        }
        if (!nv_companion_apple_open_url(@"http://example.com/blocked")) {
          rejectedPtr->fetch_add(1, std::memory_order_relaxed);
        }
      });
    }
    dispatch_group_wait(grp, DISPATCH_TIME_FOREVER);
    require(acceptedBg.load() == 8, "off-main-thread nv://home must be accepted");
    require(rejectedBg.load() == 16, "off-main-thread disallowed URLs must be rejected");
    pump_main_runloop(0.05);

    // 7. Rebinding primary to a second view clears frame hooks on the old host, and teardown_if_primary
    // ignores non-primary views.
    NvAppKitSurfaceView *secondView = [[NvAppKitSurfaceView alloc] initWithFrame:NSMakeRect(0, 0, 640, 480)];
    require(nv_companion_apple_macos_attach((__bridge void *)secondView, 3u, &record_plugins, &gPluginCalls),
            "rebind to second primary view must succeed");
    require(rootView.nvHost.onBeforeFrame == nil && rootView.nvHost.onAfterFrame == nil,
            "rebind must clear frame hooks on previous primary host");
    nv_companion_apple_teardown_if_primary((__bridge const void *)rootView);
    require(nv_companion_apple_is_attached(),
            "teardown_if_primary on non-primary view must not tear down active Companion");

    // 8. Closing Dev Sheet via window close triggers windowWillClose: clean detachment.
    [devPanel close];
    require(!nv_companion_apple_is_dev_sheet_open(), "Dev Sheet must report closed after window close");

    // 9. Re-opening Dev Sheet works cleanly after close, then toggle closes it.
    nv_companion_apple_macos_toggle_dev_sheet();
    require(nv_companion_apple_is_dev_sheet_open(), "Dev Sheet must re-open cleanly");
    require(gPluginCalls == 2, "register_plugins callback must run again on re-open");
    nv_companion_apple_macos_toggle_dev_sheet();
    require(!nv_companion_apple_is_dev_sheet_open(), "Dev Sheet must close on toggle");

    // 10. Full teardown via teardown_if_primary removes Companion submenu cleanly.
    nv_companion_apple_teardown_if_primary((__bridge const void *)secondView);
    require(!nv_companion_apple_is_attached(), "teardown_if_primary on primary must detach Companion");
    require(!nv_companion_apple_is_dev_sheet_open(), "teardown must close Dev Sheet");
    require([NSApp.mainMenu itemWithTitle:@"Companion"] == nil,
            "teardown must remove Companion menu item from NSApp.mainMenu");

    // 11. Re-attaching after teardown installs a fresh live Companion menu & opens Dev Sheet cleanly.
    require(nv_companion_apple_macos_attach((__bridge void *)rootView, 1u, &record_plugins, &gPluginCalls),
            "re-attach after teardown must succeed");
    NSMenuItem *reattachedMenu = [NSApp.mainMenu itemWithTitle:@"Companion"];
    require(reattachedMenu != nil && reattachedMenu.submenu != nil,
            "re-attach after teardown must re-install Companion submenu");
    NSMenuItem *reattachedDevItem = [reattachedMenu.submenu itemWithTitle:@"Dev Sheet"];
    require(reattachedDevItem != nil && reattachedDevItem.target != nil,
            "re-attached Dev Sheet menu item must have a live target");
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Warc-performSelector-leaks"
    [reattachedDevItem.target performSelector:reattachedDevItem.action withObject:reattachedDevItem];
#pragma clang diagnostic pop
    require(nv_companion_apple_is_dev_sheet_open(),
            "re-attached Companion menu action must open Dev Sheet");

    // Final teardown + idempotent second teardown.
    nv_companion_apple_teardown();
    require([NSApp.mainMenu itemWithTitle:@"Companion"] == nil,
            "final teardown must remove Companion menu item");
    [secondView teardownNvSession];
    [rootView teardownNvSession];
    nv_companion_apple_teardown();
  }
  std::printf("PASS: companion_apple_test\n");
  return 0;
}
