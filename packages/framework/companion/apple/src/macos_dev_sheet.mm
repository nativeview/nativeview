#import "internal.h"

#if TARGET_OS_OSX

#import <AppKit/AppKit.h>
#import <nv/apple/appkit_surface_view.h>

#include <algorithm>

namespace {

constexpr NSInteger kCompanionMenuTag = 0x4E56434D;  // 'NVCM'
constexpr CGFloat kDevSheetWidth = 440.0;
constexpr CGFloat kDevSheetHeight = 620.0;

}  // namespace

/// Secondary host-owned AppKit surface view with dedicated reserved `surfaceId` for `DevSheetApp`.
@interface NvCompanionMacDevSheetView : NvAppKitSurfaceView
@end

@implementation NvCompanionMacDevSheetView
- (uint32_t)nvInitialSurfaceId {
  return nv::companion::apple::kDevSheetSurfaceId;
}
@end

@interface NvCompanionMacMenuTarget : NSObject <NSMenuItemValidation, NSWindowDelegate>
@property (nonatomic, strong, nullable) NSPanel *devSheetPanel;
@property (nonatomic, strong, nullable) NvCompanionMacDevSheetView *devSheetView;
@property (nonatomic, strong, nullable) id keyMonitor;
@property (nonatomic, weak, nullable) NSMenuItem *homeItem;
@property (nonatomic, weak, nullable) NSMenuItem *reloadItem;
- (void)toggleDevSheet:(nullable id)sender;
- (void)returnHome:(nullable id)sender;
- (void)reloadApp:(nullable id)sender;
- (void)closeDevSheet;
- (void)teardown;
@end

@implementation NvCompanionMacMenuTarget

- (BOOL)validateMenuItem:(NSMenuItem *)menuItem {
  if (menuItem.action == @selector(returnHome:) || menuItem.action == @selector(reloadApp:)) {
    return nv_companion_apple_is_guest_active() ? YES : NO;
  }
  return YES;
}

- (void)toggleDevSheet:(id)sender {
  (void)sender;
  if (self.devSheetPanel != nil && self.devSheetPanel.isVisible) {
    [self closeDevSheet];
    return;
  }
  [self _openDevSheet];
}

- (void)returnHome:(id)sender {
  (void)sender;
  (void)nv_companion_apple_go_home();
}

- (void)reloadApp:(id)sender {
  (void)sender;
  (void)nv_companion_apple_reload();
}

- (void)_openDevSheet {
  using namespace nv::companion::apple;
  BridgeState &st = state();
  if (st.handle == nullptr) return;

  if (self.devSheetPanel != nil) {
    [self.devSheetPanel makeKeyAndOrderFront:nil];
    return;
  }

  const NSRect contentRect = NSMakeRect(0.0, 0.0, kDevSheetWidth, kDevSheetHeight);
  const NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                                  NSWindowStyleMaskResizable | NSWindowStyleMaskUtilityWindow;
  NSPanel *panel = [[NSPanel alloc] initWithContentRect:contentRect
                                              styleMask:style
                                                backing:NSBackingStoreBuffered
                                                  defer:NO];
  panel.title = @"Native View Dev Sheet";
  panel.level = NSFloatingWindowLevel;
  panel.releasedWhenClosed = NO;
  panel.hidesOnDeactivate = NO;
  panel.minSize = NSMakeSize(340.0, 420.0);
  panel.delegate = self;

  NvCompanionMacDevSheetView *surfaceView = [[NvCompanionMacDevSheetView alloc] initWithFrame:contentRect];
  surfaceView.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
  if (st.register_plugins != nullptr) {
    st.register_plugins((__bridge void *)surfaceView, st.register_ctx);
  }
  NvAppleComponentHost *devHost = surfaceView.nvHost;
  if (devHost == nil || devHost.runtimeHandle == nullptr) {
    panel.delegate = nil;
    [panel close];
    return;
  }

  const int32_t rc = nv_companion_attach_dev_sheet(st.handle, devHost.runtimeHandle);
  if (rc != NV_RUNTIME_OK) {
    log_companion_error("nv_companion_attach_dev_sheet", rc);
    [devHost teardownSession];
    panel.delegate = nil;
    [panel close];
    return;
  }

  devHost.onBeforeFrame = ^{
    (void)poll_and_sync(true);
  };

  panel.contentView = surfaceView;
  self.devSheetView = surfaceView;
  self.devSheetPanel = panel;

  // Position cleanly near the primary window if one is open, otherwise center on screen.
  NSWindow *primaryWindow = st.primary_view.window;
  if (primaryWindow != nil) {
    const NSRect pf = primaryWindow.frame;
    const CGFloat x = NSMaxX(pf) + 12.0;
    const CGFloat y = NSMaxY(pf) - kDevSheetHeight;
    NSScreen *screen = primaryWindow.screen ?: NSScreen.mainScreen;
    if (screen != nil && x + kDevSheetWidth <= NSMaxX(screen.visibleFrame)) {
      [panel setFrameOrigin:NSMakePoint(x, std::max(NSMinY(screen.visibleFrame), y))];
    } else {
      [panel center];
    }
  } else {
    [panel center];
  }

  [devHost adoptExternalSurfaceId:nv::companion::apple::kDevSheetSurfaceId attached:YES];
  [panel makeKeyAndOrderFront:nil];
}

- (void)_detachDevSheetSurface {
  using namespace nv::companion::apple;
  BridgeState &st = state();
  if (st.handle != nullptr) {
    (void)nv_companion_attach_dev_sheet(st.handle, nullptr);
  }
  if (self.devSheetView != nil) {
    NvAppleComponentHost *devHost = self.devSheetView.nvHost;
    devHost.onBeforeFrame = nil;
    devHost.onAfterFrame = nil;
    [devHost teardownSession];
    self.devSheetView = nil;
  }
  if (self.devSheetPanel != nil) {
    self.devSheetPanel.contentView = nil;
    self.devSheetPanel.delegate = nil;
    self.devSheetPanel = nil;
  }
}

- (void)closeDevSheet {
  NSPanel *panel = self.devSheetPanel;
  if (panel == nil) return;
  [self _detachDevSheetSurface];
  [panel close];
}

- (void)windowWillClose:(NSNotification *)notification {
  if (notification.object == self.devSheetPanel) {
    [self _detachDevSheetSurface];
  }
}

- (void)teardown {
  if (self.keyMonitor != nil) {
    [NSEvent removeMonitor:self.keyMonitor];
    self.keyMonitor = nil;
  }
  [self closeDevSheet];
  if (NSApp != nil && NSApp.mainMenu != nil) {
    NSMenuItem *companionItem = [NSApp.mainMenu itemWithTag:kCompanionMenuTag];
    if (companionItem != nil) {
      [NSApp.mainMenu removeItem:companionItem];
    }
  }
  self.homeItem = nil;
  self.reloadItem = nil;
}

@end

namespace nv::companion::apple {
namespace {

NvCompanionMacMenuTarget * __strong &menu_target() noexcept {
  static NvCompanionMacMenuTarget *target = nil;
  return target;
}

NSMenu *ensure_main_menu() {
  if (NSApp == nil) return nil;
  NSMenu *mainMenu = NSApp.mainMenu;
  if (mainMenu != nil) return mainMenu;

  mainMenu = [[NSMenu alloc] initWithTitle:@""];

  // Standard Application menu (Quit Cmd+Q).
  NSMenuItem *appItem = [[NSMenuItem alloc] initWithTitle:@"" action:nil keyEquivalent:@""];
  NSMenu *appMenu = [[NSMenu alloc] initWithTitle:@"Native View Companion"];
  [appMenu addItemWithTitle:@"Quit Native View Companion"
                     action:@selector(terminate:)
              keyEquivalent:@"q"];
  appItem.submenu = appMenu;
  [mainMenu addItem:appItem];

  // Standard Edit menu so Cmd+C/V/X/A work in the URL bar and WASM guest text inputs.
  NSMenuItem *editItem = [[NSMenuItem alloc] initWithTitle:@"Edit" action:nil keyEquivalent:@""];
  NSMenu *editMenu = [[NSMenu alloc] initWithTitle:@"Edit"];
  [editMenu addItemWithTitle:@"Cut" action:@selector(cut:) keyEquivalent:@"x"];
  [editMenu addItemWithTitle:@"Copy" action:@selector(copy:) keyEquivalent:@"c"];
  [editMenu addItemWithTitle:@"Paste" action:@selector(paste:) keyEquivalent:@"v"];
  [editMenu addItemWithTitle:@"Select All" action:@selector(selectAll:) keyEquivalent:@"a"];
  editItem.submenu = editMenu;
  [mainMenu addItem:editItem];

  NSApp.mainMenu = mainMenu;
  return mainMenu;
}

}  // namespace

void macos_install_shortcuts_and_menu() noexcept {
  if (menu_target() == nil) {
    menu_target() = [[NvCompanionMacMenuTarget alloc] init];
  }
  NvCompanionMacMenuTarget *target = menu_target();

  if (target.keyMonitor == nil) {
    __weak NvCompanionMacMenuTarget *weakTarget = target;
    target.keyMonitor = [NSEvent
        addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown
                                     handler:^NSEvent * _Nullable(NSEvent *event) {
                                       if (event.isARepeat) return event;
                                       const NSEventModifierFlags relevantMask =
                                           NSEventModifierFlagCommand | NSEventModifierFlagShift |
                                           NSEventModifierFlagOption | NSEventModifierFlagControl;
                                       const NSEventModifierFlags mods = event.modifierFlags & relevantMask;
                                       const NSEventModifierFlags expected =
                                           NSEventModifierFlagCommand | NSEventModifierFlagShift;
                                       if (mods == expected &&
                                           [event.charactersIgnoringModifiers.lowercaseString isEqualToString:@"k"]) {
                                         [weakTarget toggleDevSheet:nil];
                                         return nil;
                                       }
                                       return event;
                                     }];
  }

  NSMenu *mainMenu = ensure_main_menu();
  if (mainMenu != nil && [mainMenu itemWithTag:kCompanionMenuTag] == nil) {
    NSMenuItem *companionTop = [[NSMenuItem alloc] initWithTitle:@"Companion" action:nil keyEquivalent:@""];
    companionTop.tag = kCompanionMenuTag;
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"Companion"];

    NSMenuItem *devSheetItem = [[NSMenuItem alloc] initWithTitle:@"Dev Sheet"
                                                          action:@selector(toggleDevSheet:)
                                                   keyEquivalent:@"k"];
    devSheetItem.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagShift;
    devSheetItem.target = target;
    [menu addItem:devSheetItem];

    [menu addItem:[NSMenuItem separatorItem]];

    NSMenuItem *homeItem = [[NSMenuItem alloc] initWithTitle:@"Return Home"
                                                      action:@selector(returnHome:)
                                               keyEquivalent:@"h"];
    homeItem.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagShift;
    homeItem.target = target;
    [menu addItem:homeItem];

    NSMenuItem *reloadItem = [[NSMenuItem alloc] initWithTitle:@"Reload"
                                                        action:@selector(reloadApp:)
                                                 keyEquivalent:@"r"];
    reloadItem.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    reloadItem.target = target;
    [menu addItem:reloadItem];

    target.homeItem = homeItem;
    target.reloadItem = reloadItem;
    companionTop.submenu = menu;
    [mainMenu addItem:companionTop];
  }
  macos_sync_menu_state();
}

void macos_sync_menu_state() noexcept {
  NvCompanionMacMenuTarget *target = menu_target();
  if (target == nil) return;
  const BOOL active = nv_companion_apple_is_guest_active() ? YES : NO;
  target.homeItem.enabled = active;
  target.reloadItem.enabled = active;
}

bool macos_is_dev_sheet_open() noexcept {
  NvCompanionMacMenuTarget *target = menu_target();
  return target != nil && target.devSheetPanel != nil && target.devSheetPanel.isVisible;
}

void macos_teardown_dev_sheet_and_hooks() noexcept {
  if (menu_target() != nil) {
    [menu_target() teardown];
    menu_target() = nil;
  }
}

}  // namespace nv::companion::apple

extern "C" {

bool nv_companion_apple_macos_attach(void *root_view,
                                     uint32_t surface_id,
                                     NvCompanionAppleRegisterPluginsFn register_plugins,
                                     void *register_ctx) {
  if (root_view == nullptr) return false;
  NvAppleComponentViewBase *view = (__bridge NvAppleComponentViewBase *)root_view;
  const bool ok = nv::companion::apple::bind_primary_surface(view, surface_id, register_plugins, register_ctx);
  if (ok) {
    nv::companion::apple::macos_install_shortcuts_and_menu();
    nv::companion::apple::macos_sync_menu_state();
  }
  return ok;
}

bool nv_companion_apple_macos_try_attach(void *root_view,
                                         uint32_t surface_id,
                                         NSString *pair_connect,
                                         NvCompanionAppleRegisterPluginsFn register_plugins,
                                         void *register_ctx) {
  const bool had_cold_launch = nv_companion_apple_has_pending_urls();
  if (!nv_companion_apple_should_attach_for_pair(pair_connect)) return false;
  if (!nv_companion_apple_macos_attach(root_view, surface_id, register_plugins, register_ctx)) {
    return false;
  }
  if (!had_cold_launch && pair_connect.length > 0 && nv_companion_apple_is_pair_url(pair_connect)) {
    (void)nv_companion_apple_open_url(pair_connect);
  }
  return true;
}

void nv_companion_apple_macos_toggle_dev_sheet(void) {
  using namespace nv::companion::apple;
  if (menu_target() == nil) {
    macos_install_shortcuts_and_menu();
  }
  [menu_target() toggleDevSheet:nil];
}

}  // extern "C"

#endif
