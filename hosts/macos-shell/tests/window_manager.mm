#import <AppKit/AppKit.h>
#import <nv/apple/component_host.h>
#import "../NvMacWindowManager.h"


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
    RCTNvMacComponentView *v1 = [mgr openWindowWithSurfaceId:1u
                                                        title:@"Primary"
                                                        frame:NSMakeRect(20, 20, 480, 320)
                                                      present:NO];
    RCTNvMacComponentView *v2 = [mgr openWindowWithSurfaceId:2u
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
    RCTNvMacComponentView *v3 = [mgr openWindowWithSurfaceId:3u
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
    RCTNvMacComponentView *v4 = [mgr openWindowWithSurfaceId:4u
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

    std::cout << "nv_macos_window_manager_test passed\n";
  }
  return 0;
}
