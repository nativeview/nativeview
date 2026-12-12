#import <AppKit/AppKit.h>
#import <nv/apple/appkit_surface_view.h>
#import <nv/apple/component_host.h>
#import <nv/companion/apple/bridge.h>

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

}  // namespace

int main() {
  @autoreleasepool {
    setenv("NV_COMPANION_DATA_DIR", "in-memory", 1);
    setenv("NV_COMPANION_ALLOW_LOCAL_DEV", "1", 1);

    [NSApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];

    // 1. Non-Companion & disallowed URLs are rejected so OS linking / web-auth keeps handling them.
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
    require(nv_companion_apple_open_url(@"nv://home"),
            "nv://home before attach should be accepted and queued");

    // 3. Create primary surface view and attach CompanionLauncherApp.
    NvAppKitSurfaceView *rootView = [[NvAppKitSurfaceView alloc] initWithFrame:NSMakeRect(0, 0, 640, 480)];
    require(rootView.nvHost != nil, "primary NvAppKitSurfaceView must have a live NvAppleComponentHost");
    require(rootView.nvHost.runtimeHandle != nullptr, "primary host must expose live NvRuntimeHandle");

    require(nv_companion_apple_macos_attach((__bridge void *)rootView, 1u, &record_plugins, &gPluginCalls),
            "nv_companion_apple_macos_attach must succeed");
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

    // Verify the secondary Dev Sheet panel actually hosts a live NvAppKitSurfaceView with nodes.
    NSWindow *devPanel = nil;
    for (NSWindow *win in NSApp.windows) {
      if ([win.title isEqualToString:@"Native View Dev Sheet"]) {
        devPanel = win;
        break;
      }
    }
    require(devPanel != nil, "Dev Sheet NSPanel must exist in NSApp.windows");
    require([devPanel.contentView isKindOfClass:[NvAppKitSurfaceView class]],
            "Dev Sheet panel contentView must be NvAppKitSurfaceView");
    NvAppKitSurfaceView *devSurface = (NvAppKitSurfaceView *)devPanel.contentView;
    require(devSurface.nvSurfaceId == 2u, "Dev Sheet must use dedicated surfaceId 2");
    require(devSurface.nvNodeCount > 0u, "DevSheetApp must publish live scene nodes");

    // 6. Poll, go_home, and off-main-thread URL routing succeed cleanly.
    require(nv_companion_apple_poll() >= 0, "nv_companion_apple_poll must succeed");
    require(nv_companion_apple_go_home(), "nv_companion_apple_go_home must succeed");

    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    __block bool bgClaimed = false;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
      bgClaimed = nv_companion_apple_open_url(@"nv://home");
      dispatch_semaphore_signal(sem);
    });
    dispatch_semaphore_wait(sem, DISPATCH_TIME_FOREVER);
    require(bgClaimed, "off-main-thread nv://home must be accepted");
    pump_main_runloop(0.05);

    // 7. Closing Dev Sheet via window close triggers windowWillClose: clean detachment.
    [devPanel close];
    require(!nv_companion_apple_is_dev_sheet_open(), "Dev Sheet must report closed after window close");

    // 8. Re-opening Dev Sheet works cleanly after close, then toggle closes it.
    nv_companion_apple_macos_toggle_dev_sheet();
    require(nv_companion_apple_is_dev_sheet_open(), "Dev Sheet must re-open cleanly");
    require(gPluginCalls == 2, "register_plugins callback must run again on re-open");
    nv_companion_apple_macos_toggle_dev_sheet();
    require(!nv_companion_apple_is_dev_sheet_open(), "Dev Sheet must close on toggle");

    // 9. Full teardown cleans up Dev Sheet, event monitor, hooks, and NvCompanionHandle.
    nv_companion_apple_teardown();
    require(!nv_companion_apple_is_dev_sheet_open(), "teardown must close Dev Sheet");
    [rootView teardownNvSession];

    // Idempotent second teardown.
    nv_companion_apple_teardown();
  }
  std::printf("PASS: companion_apple_test\n");
  return 0;
}
