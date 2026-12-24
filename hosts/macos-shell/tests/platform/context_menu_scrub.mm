// `nv.context_menu` press-drag-release on real AppKit views inside a live `NSMenu` tracking loop:
// the held secondary button drags from the Kitchen Sink trigger onto an emoji reaction in its
// accessory panel and releases there. The hardware state the scrubber samples (`+[NSEvent
// mouseLocation]`, `+[NSEvent pressedMouseButtons]`) is scripted, so the test never moves the
// user's cursor; everything else (panels, hit test, core state machine, app) is real. Runs against
// `NV_TEST_KITCHEN_SINK_DYLIB` (skips without it).

#import <AppKit/AppKit.h>
#import <objc/runtime.h>

#import <nv/apple/component_host.h>
#import <nv/context_menu/apple/plugin.h>
#import <nv/image/apple/plugin.h>
#import <nv/macos_shell/component_view.h>
#import <nv/svg/apple/plugin.h>
#import <nv/text_input/apple/plugin.h>

#include <nv/host/bound_table.hpp>

#include <cstdio>
#include <cstdlib>
#include <functional>
#include <string>
#include <string_view>
#include <vector>

namespace {

int g_failures = 0;
#define CHECK(...)                                                                         \
  do {                                                                                     \
    if (!(__VA_ARGS__)) {                                                                  \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #__VA_ARGS__); \
      ++g_failures;                                                                        \
    }                                                                                      \
  } while (0)

NSPoint g_cursor = NSZeroPoint;
NSUInteger g_buttons = 0u;

void script_mouse() {
  Class meta = object_getClass([NSEvent class]);
  method_setImplementation(class_getInstanceMethod(meta, @selector(mouseLocation)),
                           imp_implementationWithBlock(^NSPoint(id) { return g_cursor; }));
  method_setImplementation(class_getInstanceMethod(meta, @selector(pressedMouseButtons)),
                           imp_implementationWithBlock(^NSUInteger(id) { return g_buttons; }));
}

bool await(const std::function<bool()> &cond, double secs = 4.0) {
  for (int i = 0; i < static_cast<int>(secs * 100.0); ++i) {
    if (cond()) return true;
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
  }
  return cond();
}

/// Scene slot of the live node with `test_id` (0 when there is none).
uint32_t slot_of(const nv::host::SceneReader &scene, std::string_view test_id) {
  nv::host::BoundTable debug_id;
  debug_id.bind(scene, NV_TABLE_DEBUG_ID_DESC);
  for (uint32_t i = 1; i < scene.node_capacity(); ++i) {
    if (!scene.is_live(i)) continue;
    const nv::host::RowRef id = debug_id.at(i);
    if (id.present() && id.str(NV_TABLE_DEBUG_ID_TEST_ID, scene) == test_id) return i;
  }
  return 0u;
}

NSView *tagged(RCTNvMacComponentView *view, std::string_view test_id) {
  __block uint32_t node = 0u;
  NvAppleComponentHost *host = [NvAppleComponentHost hostForRootView:view];
  [host withSceneReader:^(const nv::host::SceneReader &scene) {
    const uint32_t slot = slot_of(scene, test_id);
    if (slot != 0u) node = nv::host::make_node_id(slot, scene.row(slot)->generation);
  }];
  return node != 0u ? [host nativeViewForNodeId:node] : nil;
}

/// The state line under the message: a reaction toggles its emoji there, so a second press would
/// undo the first.
std::string reactions_label(RCTNvMacComponentView *view) {
  __block std::string out;
  [[NvAppleComponentHost hostForRootView:view] withSceneReader:^(const nv::host::SceneReader &scene) {
    nv::host::BoundTable text;
    text.bind(scene, NV_TABLE_TEXT_DESC);
    const nv::host::RowRef row = text.at(slot_of(scene, "ks-cm-status"));
    if (row.present()) out = row.str(NV_TABLE_TEXT_TEXT, scene);
  }];
  return out;
}

NSPoint screen_center(NSView *view) {
  const NSRect r = [view.window convertRectToScreen:[view convertRect:view.bounds toView:nil]];
  return NSMakePoint(NSMidX(r), NSMidY(r));
}

/// The context-menu container around the trigger.
NSView *menu_container(NSView *view) {
  for (; view != nil; view = view.superview) {
    if ([NSStringFromClass(view.class) isEqualToString:@"NvMacContextMenuContainerView"]) return view;
  }
  return nil;
}

/// Opens the trigger's menu with the secondary button held on it and runs `steps`, one per 120 ms,
/// from inside AppKit's tracking loop, then ends tracking. Returns whether the button was
/// released or every step ran: the desktop may dismiss a menu at any time.
bool track_once(RCTNvMacComponentView *view, const std::vector<std::function<void()>> &steps) {
  NSView *container = menu_container(tagged(view, "ks-cm-trigger"));
  CHECK(container != nil);
  if (container == nil) return true;
  g_cursor = screen_center(container);
  g_buttons = 1u << 1u;
  NSEvent *press = [NSEvent mouseEventWithType:NSEventTypeRightMouseDown
                                      location:[container.window convertPointFromScreen:g_cursor]
                                 modifierFlags:0
                                     timestamp:NSProcessInfo.processInfo.systemUptime
                                  windowNumber:container.window.windowNumber
                                       context:nil
                                   eventNumber:0
                                    clickCount:1
                                      pressure:1.0f];
  NSMenu *menu = [container menuForEvent:press];
  CHECK(menu != nil);
  __block size_t next = 0u;
  NSTimer *timer = [NSTimer timerWithTimeInterval:0.12
                                          repeats:YES
                                            block:^(NSTimer *t) {
                                              if (next < steps.size()) {
                                                steps[next++]();
                                              } else {
                                                [t invalidate];
                                                [menu cancelTrackingWithoutAnimation];
                                              }
                                            }];
  [NSRunLoop.mainRunLoop addTimer:timer forMode:NSRunLoopCommonModes];
  [NSRunLoop.mainRunLoop addTimer:timer forMode:NSEventTrackingRunLoopMode];
  [menu popUpMenuPositioningItem:nil atLocation:[container convertPoint:press.locationInWindow fromView:nil] inView:container];
  [timer invalidate];
  const bool released = g_buttons == 0u;
  g_buttons = 0u;
  return released || next == steps.size();
}

void track(RCTNvMacComponentView *view, const std::vector<std::function<void()>> &steps) {
  bool ran = false;
  for (int attempt = 0; attempt < 4 && !ran; ++attempt) ran = track_once(view, steps);
  CHECK(ran);
}

}  // namespace

int main() {
  @autoreleasepool {
    const char *dylib = std::getenv("NV_TEST_KITCHEN_SINK_DYLIB");
    if (dylib == nullptr || *dylib == '\0') {
      std::printf("SKIP: NV_TEST_KITCHEN_SINK_DYLIB unset\n");
      return 0;
    }
    [NSApplication sharedApplication];
    script_mouse();
    RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 1280, 6000)];
    [view registerTablePlugin:nv::svg::apple::make_svg_paint_component()];
    [view registerTablePlugin:nv::image::apple::make_image_view_component()];
    [view registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
    [view registerTablePlugin:nv::context_menu::apple::make_context_menu_view_component()];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 0, 1000, 700)];
    scroll.documentView = view;
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(100, 100, 1000, 700)
                                                   styleMask:NSWindowStyleMaskTitled
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.contentView = scroll;
    [window orderFrontRegardless];
    NSError *err = nil;
    CHECK([view loadNvDylibAtPath:@(dylib) surfaceId:1u error:&err]);
    CHECK([view applyPropsDictionary:@{@"section" : @"overlays"}]);
    CHECK(await([&] { return menu_container(tagged(view, "ks-cm-trigger")) != nil; }));
    NSView *trigger = tagged(view, "ks-cm-trigger");
    if (trigger == nil) return 1;
    [trigger scrollRectToVisible:NSInsetRect(trigger.bounds, 0.0, -250.0)];

    const auto reactions = [&] { return reactions_label(view); };
    const auto like = [&] { return tagged(view, "ks-cm-react-like"); };
    const auto in_panel = [&] { return like() != nil && [like().window isKindOfClass:[NSPanel class]]; };
    const std::string before = reactions();
    const auto release = [] { g_buttons = 0u; };

    // Released where it was pressed: the menu stays, nothing is pressed.
    track(view, {release, [&] { CHECK(reactions() == before); }});

    // Dragged onto the reaction: it presses on release, not before, and exactly once.
    track(view, {
                    [&] { CHECK(in_panel()); g_cursor = screen_center(like()); },
                    [&] { CHECK(reactions() == before); },
                    release,
                    [] {},
                });
    CHECK(await([&] { return reactions() != before; }, 1.0));
    const std::string once = reactions();
    std::printf("context menu scrub: '%s' -> '%s'\n", before.c_str(), once.c_str());
    CHECK(!await([&] { return reactions() != once; }, 0.3));

    // Dragged onto it and off again, and a menu that closes under the held button.
    track(view, {
                    [&] { g_cursor = screen_center(like()); },
                    [&] { g_cursor = NSMakePoint(g_cursor.x + 600.0, g_cursor.y + 300.0); },
                    release,
                    [] {},
                });
    track(view, {[&] { g_cursor = screen_center(like()); }, [] {}});
    CHECK(!await([&] { return reactions() != once; }, 0.3));
    CHECK(like() == nil || ![like().window isKindOfClass:[NSPanel class]]);

    if (g_failures == 0) std::printf("context menu scrub: OK\n");
  }
  return g_failures == 0 ? 0 : 1;
}
