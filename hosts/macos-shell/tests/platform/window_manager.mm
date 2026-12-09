#import <AppKit/AppKit.h>
#import <nv/apple/component_host.h>
#import <nv/apple/window_manager.h>


#include <cstdlib>
#include <cstring>
#include <iostream>
#include <string>
#include <vector>

#define NV_CHECK(expr)                                                                         \
  do {                                                                                          \
    if (!(expr)) {                                                                              \
      std::cerr << "NV_CHECK failed at " << __FILE__ << ":" << __LINE__ << ": " #expr << "\n"; \
      std::abort();                                                                             \
    }                                                                                           \
  } while (0)

#include <nv/apple/demo_app.hpp>

using nv::apple::DemoApp;

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];

    NvMacWindowManager *mgr = [[NvMacWindowManager alloc] init];
    NV_CHECK(mgr.windowCount == 0u);

    __block BOOL allowPrimaryClose = NO;
    __block std::vector<uint32_t> closedOrder;
    __block int allClosedCalls = 0;

    mgr.shouldCloseWindow = ^BOOL(uint32_t surfaceId) {
      return surfaceId == 1u ? allowPrimaryClose : YES;
    };
    mgr.onWindowClosed = ^(uint32_t surfaceId) {
      closedOrder.push_back(surfaceId);
    };
    mgr.onAllWindowsClosed = ^{
      ++allClosedCalls;
    };

    // Open primary (1) and independent secondary (2).
    NvAppKitSurfaceView *v1 = [mgr openWindowWithSurfaceId:1u
                                                     title:@"Primary"
                                                     frame:NSMakeRect(20, 20, 480, 320)
                                                   present:NO];
    NvAppKitSurfaceView *v2 = [mgr openWindowWithSurfaceId:2u
                                                     title:@"Inspector"
                                                     frame:NSMakeRect(520, 20, 360, 280)
                                                   present:NO];
    NV_CHECK(v1 != nil && v2 != nil);
    NV_CHECK(mgr.windowCount == 2u);
    NV_CHECK(mgr.focusedSurfaceId == 2u);
    NV_CHECK([mgr openWindowWithSurfaceId:1u
                                     title:@"Dup"
                                     frame:NSMakeRect(0, 0, 200, 200)
                                   present:NO] == nil);

    // Distinct NvAppleComponentHost instances per window.
    NvAppleComponentHost *h1 = [NvAppleComponentHost hostForRootView:v1];
    NvAppleComponentHost *h2 = [NvAppleComponentHost hostForRootView:v2];
    NV_CHECK(h1 != nil && h2 != nil && h1 != h2);
    NV_CHECK([v1 attachNvInterface:&DemoApp::get_interface surfaceId:1u]);
    NV_CHECK([v2 attachNvInterface:&DemoApp::get_interface surfaceId:2u]);
    [v2 simulatePressOnNodeId:DemoApp::kButton atPoint:NSMakePoint(4, 4)];
    NSTextField *lbl1 = (NSTextField *)[v1 nativeViewForNodeId:DemoApp::kLabel];
    NSTextField *lbl2 = (NSTextField *)[v2 nativeViewForNodeId:DemoApp::kLabel];
    NV_CHECK([lbl1.stringValue isEqualToString:@"Clicks: 0"]);  // independent runtime surfaces
    NV_CHECK([lbl2.stringValue isEqualToString:@"Clicks: 1"]);

    // Title, bounds, and always-on-top mutations.
    NV_CHECK([mgr setTitle:@"Primary Updated" forSurfaceId:1u]);
    NV_CHECK([[mgr windowForSurfaceId:1u].title isEqualToString:@"Primary Updated"]);
    NV_CHECK([mgr setFrame:NSMakeRect(40, 40, 500, 340) forSurfaceId:1u]);
    NV_CHECK([mgr setAlwaysOnTop:YES forSurfaceId:2u]);
    NV_CHECK([mgr windowForSurfaceId:2u].level == NSFloatingWindowLevel);

    // Open modal sheet (3) parented to 1 -> blocks focusing 1.
    const NSWindowStyleMask sheetMask = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable;
    NvAppKitSurfaceView *v3 = [mgr openWindowWithSurfaceId:3u
                                                     title:@"Modal Sheet"
                                                     frame:NSMakeRect(80, 80, 320, 200)
                                                 styleMask:sheetMask
                                           parentSurfaceId:1u
                                                     modal:YES
                                               alwaysOnTop:NO
                                              cascadeClose:YES
                                                   present:NO];
    NV_CHECK(v3 != nil);
    NV_CHECK([mgr activeModalBlockerForSurfaceId:1u] == 3u);
    NV_CHECK(![mgr focusWindowWithSurfaceId:1u]);

    // Open popover (4) cascading off sheet (3).
    NvAppKitSurfaceView *v4 = [mgr openWindowWithSurfaceId:4u
                                                        title:@"Popover"
                                                        frame:NSMakeRect(100, 100, 180, 120)
                                                    styleMask:sheetMask
                                              parentSurfaceId:3u
                                                        modal:NO
                                                  alwaysOnTop:YES
                                                 cascadeClose:YES
                                                      present:NO];
    NV_CHECK(v4 != nil);
    NV_CHECK(mgr.windowCount == 4u);

    // Vetoed close on primary leaves all 4 windows open.
    NV_CHECK(![mgr requestCloseSurfaceId:1u]);
    NV_CHECK(mgr.windowCount == 4u);
    NV_CHECK(allClosedCalls == 0);

    // Allow close on primary -> cascades 4 -> 3 -> 1, leaving independent 2 open.
    allowPrimaryClose = YES;
    NV_CHECK([mgr requestCloseSurfaceId:1u]);
    NV_CHECK(mgr.windowCount == 1u);
    NV_CHECK(allClosedCalls == 0);
    NV_CHECK((closedOrder == std::vector<uint32_t>{4u, 3u, 1u}));
    NV_CHECK([mgr windowForSurfaceId:2u] != nil);

    // Closing final window fires onAllWindowsClosed once.
    NV_CHECK([mgr requestCloseSurfaceId:2u]);
    NV_CHECK(mgr.windowCount == 0u);
    NV_CHECK(allClosedCalls == 1);

    // Regression: standalone red-button close (`windowShouldClose:`) with nil `shouldCloseWindow`
    // and nil `onAppCloseRequested` must close (with cascade) rather than leaving pending forever.
    {
      NvMacWindowManager *standalone = [[NvMacWindowManager alloc] init];
      __block std::vector<uint32_t> standaloneClosed;
      __block int standaloneAllClosed = 0;
      standalone.onWindowClosed = ^(uint32_t sid) {
        standaloneClosed.push_back(sid);
      };
      standalone.onAllWindowsClosed = ^{
        ++standaloneAllClosed;
      };
      NV_CHECK([standalone openWindowWithSurfaceId:10u
                                             title:@"Standalone Primary"
                                             frame:NSMakeRect(20, 20, 400, 300)
                                           present:NO] != nil);
      NV_CHECK([standalone openWindowWithSurfaceId:11u
                                             title:@"Standalone Child"
                                             frame:NSMakeRect(40, 40, 240, 180)
                                         styleMask:sheetMask
                                   parentSurfaceId:10u
                                             modal:NO
                                       alwaysOnTop:NO
                                      cascadeClose:YES
                                           present:NO] != nil);
      NSWindow *primaryWin = [standalone windowForSurfaceId:10u];
      NV_CHECK(primaryWin != nil);
      NV_CHECK(![standalone windowShouldClose:primaryWin]);
      NV_CHECK(standalone.windowCount == 0u);
      NV_CHECK([standalone windowForSurfaceId:10u] == nil);
      NV_CHECK([standalone windowForSurfaceId:11u] == nil);
      NV_CHECK((standaloneClosed == std::vector<uint32_t>{11u, 10u}));
      NV_CHECK(standaloneAllClosed == 1);
    }

    // Regression: `-dealloc` must tear down slots directly without invoking user blocks or `_bridge`.
    {
      __block int deallocShouldClose = 0;
      __block int deallocAppCloseReq = 0;
      __block int deallocClosed = 0;
      __block int deallocAllClosed = 0;
      NSWindow *retainedStandaloneWin = nil;
      @autoreleasepool {
        NvMacWindowManager *doomed = [[NvMacWindowManager alloc] init];
        doomed.shouldCloseWindow = ^BOOL(uint32_t) {
          ++deallocShouldClose;
          return YES;
        };
        doomed.onAppCloseRequested = ^(uint32_t) {
          ++deallocAppCloseReq;
        };
        doomed.onWindowClosed = ^(uint32_t) {
          ++deallocClosed;
        };
        doomed.onAllWindowsClosed = ^{
          ++deallocAllClosed;
        };
        NV_CHECK([doomed openWindowWithSurfaceId:20u
                                           title:@"Dealloc Standalone"
                                           frame:NSMakeRect(10, 10, 300, 200)
                                         present:NO] != nil);
        retainedStandaloneWin = [doomed windowForSurfaceId:20u];
        NV_CHECK(retainedStandaloneWin != nil);
        NV_CHECK(retainedStandaloneWin.delegate == doomed);
      }
      NV_CHECK(deallocShouldClose == 0);
      NV_CHECK(deallocAppCloseReq == 0);
      NV_CHECK(deallocClosed == 0);
      NV_CHECK(deallocAllClosed == 0);
      NV_CHECK(retainedStandaloneWin.delegate == nil);
      NV_CHECK(retainedStandaloneWin.contentView == nil);

      int bridgeOnClosedCalls = 0;
      int bridgeShouldExitCalls = 0;
      NSWindow *retainedBridgedWin = nil;
      @autoreleasepool {
        nv::apple::WindowPolicyBridge bridge;
        bridge.register_surface = [](uint32_t, const NvWmOpenDesc &, std::string_view) {
          return true;
        };
        bridge.on_closed = [&bridgeOnClosedCalls](uint32_t sid) {
          ++bridgeOnClosedCalls;
          return std::vector<uint32_t>{sid};
        };
        bridge.should_exit_on_last_window_closed = [&bridgeShouldExitCalls]() {
          ++bridgeShouldExitCalls;
          return true;
        };
        NvMacWindowManager *bridged = [[NvMacWindowManager alloc] initWithPolicyBridge:std::move(bridge)];
        bridged.onWindowClosed = ^(uint32_t) {
          ++deallocClosed;
        };
        bridged.onAllWindowsClosed = ^{
          ++deallocAllClosed;
        };
        NV_CHECK([bridged openWindowWithSurfaceId:21u
                                            title:@"Dealloc Bridged"
                                            frame:NSMakeRect(10, 10, 300, 200)
                                          present:NO] != nil);
        retainedBridgedWin = [bridged windowForSurfaceId:21u];
        NV_CHECK(retainedBridgedWin != nil);
      }
      NV_CHECK(bridgeOnClosedCalls == 0);
      NV_CHECK(bridgeShouldExitCalls == 0);
      NV_CHECK(deallocClosed == 0);
      NV_CHECK(deallocAllClosed == 0);
      NV_CHECK(retainedBridgedWin.delegate == nil);
      NV_CHECK(retainedBridgedWin.contentView == nil);
    }

    // Regression: partial policy bridge never falls through to `_ownedWm` on close.
    {
      int bridgeRequestCloseCalls = 0;
      __block int shouldCloseCalls = 0;
      __block int appCloseReqCalls = 0;
      nv::apple::WindowPolicyBridge partial;
      partial.register_surface = [](uint32_t, const NvWmOpenDesc &, std::string_view) {
        return true;
      };
      partial.request_close = [&bridgeRequestCloseCalls](uint32_t) {
        ++bridgeRequestCloseCalls;
        return true;
      };
      // respond_close_request intentionally unset.
      NvMacWindowManager *bridged = [[NvMacWindowManager alloc] initWithPolicyBridge:std::move(partial)];
      bridged.shouldCloseWindow = ^BOOL(uint32_t) {
        ++shouldCloseCalls;
        return YES;
      };
      bridged.onAppCloseRequested = ^(uint32_t) {
        ++appCloseReqCalls;
      };
      NV_CHECK([bridged openWindowWithSurfaceId:30u
                                          title:@"Partial Bridge"
                                          frame:NSMakeRect(10, 10, 300, 200)
                                        present:NO] != nil);
      NSWindow *win = [bridged windowForSurfaceId:30u];
      NV_CHECK(win != nil);
      NV_CHECK(![bridged requestCloseSurfaceId:30u]);
      NV_CHECK(![bridged windowShouldClose:win]);
      NV_CHECK(bridgeRequestCloseCalls == 0);
      NV_CHECK(shouldCloseCalls == 0);
      NV_CHECK(appCloseReqCalls == 0);
      NV_CHECK([bridged windowForSurfaceId:30u] != nil);

      // With shouldCloseWindow cleared, request_close runs and notifies onAppCloseRequested.
      bridged.shouldCloseWindow = nil;
      NV_CHECK(![bridged windowShouldClose:win]);
      NV_CHECK(bridgeRequestCloseCalls == 1);
      NV_CHECK(appCloseReqCalls == 1);
      NV_CHECK([bridged windowForSurfaceId:30u] != nil);
    }

    std::cout << "nv_macos_window_manager_test passed\n";
  }
  return 0;
}
