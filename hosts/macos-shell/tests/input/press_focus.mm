// macOS press focus over the real `libnv_runtime`: a real click (dequeued from the event queue
// like the run loop does, so `NSApp.currentEvent` is the click) on an `Interaction.keep_focus_on_press` button (a toolbar button) leaves the text field's field
// editor (`NSTextView`) first responder, while Tab and programmatic focus still reach the button;
// a plain focusable button, and the same button once the flag is cleared, take focus on click.
// Then the form of every native host: a click outside of a field ends the edit ([INV:press-focus-conformance]).
#include <nv/text_input/nv_text_input_tables.generated.h>
#include <nv/toggle/nv_toggle_tables.generated.h>

#include <nv/host/testing/press_focus_scene.hpp>

#include <nv/macos_shell/testing/harness.hpp>

#import <nv/apple/table_plugin.h>
#import <nv/text_input/apple/plugin.h>
#import <nv/toggle/apple/plugin.h>

#include <vector>

namespace {

using nv::host::length_points;
using nv::host::Nv02Writer;

// ROOT(1) -> [field(2) 200x24 text input, keeper(3) 80x30 pressable + keep_focus_on_press,
// plain(4) 80x30 pressable].
constexpr uint32_t kRoot = 1u, kField = 2u, kKeeper = 3u, kPlain = 4u;

/// Records the presses the native click recognizers hand to the runtime.
std::vector<uint32_t> *g_presses = nullptr;

}  // namespace

@interface NvAppleComponentHost (PressFocusTesting)
- (BOOL)_forwardMouseEvent:(NSEvent *)event;
- (BOOL)hasOpenTopLayerOverlay;
@end

@interface NvPressFocusMacView : RCTNvMacComponentView
@end

@implementation NvPressFocusMacView
- (void)simulatePressOnNodeId:(uint32_t)nodeId atPoint:(CGPoint)point {
  if (g_presses != nullptr) g_presses->push_back(nodeId);
  [super simulatePressOnNodeId:nodeId atPoint:point];
}
@end

namespace {

bool submit(NvAppleComponentHost *host, Nv02Writer &w, uint64_t &frame) {
  const std::span<const uint8_t> bytes = w.finish(++frame);
  return [host submitNv02Frame:[NSData dataWithBytes:bytes.data() length:bytes.size()]];
}

void size(Nv02Writer &w, uint32_t node, float width, float height) {
  CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(width)));
  CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(height)));
}

/// The view focus is on (a text field edits through the window's field editor).
NSView *focused(NSWindow *window) {
  NSResponder *fr = window.firstResponder;
  if ([fr isKindOfClass:[NSText class]] && [((NSText *)fr).delegate isKindOfClass:[NSView class]]) {
    return (NSView *)((NSText *)fr).delegate;
  }
  return [fr isKindOfClass:[NSView class]] ? (NSView *)fr : nil;
}

/// `field` is being edited: the window's field editor (an `NSTextView`) is first responder for it.
bool editing(NSWindow *window, NSView *field) {
  return [window.firstResponder isKindOfClass:[NSTextView class]] && focused(window) == field;
}

/// Delivers `e` the way the run loop does: dequeued by `nextEventMatchingMask:` (which makes it
/// `NSApp.currentEvent`), then `-[NSApplication sendEvent:]` -> `-[NSWindow sendEvent:]`.
void deliver(NSEvent *e) {
  [NSApp postEvent:e atStart:YES];
  NSEvent *next = [NSApp nextEventMatchingMask:NSEventMaskFromType(e.type) untilDate:nil
                                         inMode:NSDefaultRunLoopMode dequeue:YES];
  CHECK(next != nil && next.type == e.type && NSApp.currentEvent == next);
  [NSApp sendEvent:next];
}

/// A left click at the center of `target`.
void click(NSWindow *window, NSView *target) {
  const NSPoint at = [target convertPoint:NSMakePoint(NSMidX(target.bounds), NSMidY(target.bounds)) toView:nil];
  for (const NSEventType type : {NSEventTypeLeftMouseDown, NSEventTypeLeftMouseUp}) {
    NSEvent *e = [NSEvent mouseEventWithType:type location:at modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
                                windowNumber:window.windowNumber context:nil eventNumber:0 clickCount:1
                                    pressure:type == NSEventTypeLeftMouseDown ? 1.0f : 0.0f];
    deliver(e);
  }
}

void send_tab(NSWindow *window) {
  NSEvent *tab = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0 timestamp:0
                              windowNumber:window.windowNumber context:nil characters:@"\t"
               charactersIgnoringModifiers:@"\t" isARepeat:NO keyCode:48];
  deliver(tab);
}

void test_keep_focus_on_press_click() {
  std::vector<uint32_t> presses;
  g_presses = &presses;
  NvPressFocusMacView *root = [[NvPressFocusMacView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
  [root registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
  NvAppleComponentHost *host = root.nvHost;
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.releasedWhenClosed = NO;
  window.contentView = root;
  [window setFrameOrigin:NSMakePoint(-20000, -20000)];  // on screen for event delivery, out of sight
  [window orderFrontRegardless];
  [host updateSurfaceWidth:400.0f height:300.0f scaleFactor:2.0f];

  Nv02Writer w;
  uint64_t frame = 0u;
  for (uint32_t id = kRoot; id <= kPlain; ++id) w.create(id);
  w.set_children(kRoot, std::vector<uint32_t>{kField, kKeeper, kPlain});
  size(w, kField, 200.0f, 24.0f);
  (void)w.set_str(kField, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "draft");
  CHECK(w.set_bool(kField, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true));
  CHECK(w.set_bool(kField, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, true));
  for (const uint32_t button : {kKeeper, kPlain}) {
    size(w, button, 80.0f, 30.0f);
    CHECK(w.set_events(button, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
                       NV_INTERACTION_EVENT_SET_PRESS));
    CHECK(w.set_bool(button, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true));
  }
  CHECK(w.set_bool(kKeeper, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_KEEP_FOCUS_ON_PRESS, true));
  CHECK(submit(host, w, frame));

  NSTextField *field = (NSTextField *)[root nativeViewForNodeId:kField];
  NvAppleContainerView *keeper = (NvAppleContainerView *)[root nativeViewForNodeId:kKeeper];
  NvAppleContainerView *plain = (NvAppleContainerView *)[root nativeViewForNodeId:kPlain];
  CHECK([field isKindOfClass:[NSTextField class]]);
  CHECK([keeper isKindOfClass:[NvAppleContainerView class]] && [plain isKindOfClass:[NvAppleContainerView class]]);
  if (![field isKindOfClass:[NSTextField class]] || keeper == nil || plain == nil) return;
  CHECK(keeper.nvFocusable && keeper.nvKeepFocusOnPress && plain.nvFocusable && !plain.nvKeepFocusOnPress);

  // Clicking the keep-focus button presses it but leaves the field editing.
  CHECK([window makeFirstResponder:field] && editing(window, field));
  click(window, keeper);
  CHECK(presses == std::vector<uint32_t>{kKeeper});
  CHECK(editing(window, field));
  click(window, keeper);
  CHECK(presses.size() == 2u && editing(window, field));

  // Outside a mouse press the button still takes focus: programmatically and by Tab.
  CHECK([window makeFirstResponder:keeper] && window.firstResponder == keeper);
  CHECK([window makeFirstResponder:field] && editing(window, field));
  send_tab(window);
  CHECK(window.firstResponder == keeper);

  // A plain focusable button takes focus on click (the control case).
  CHECK([window makeFirstResponder:field] && editing(window, field));
  click(window, plain);
  CHECK(presses.back() == kPlain && window.firstResponder == plain);

  // Clearing the flag makes the same button take focus on click again.
  CHECK(w.set_bool(kKeeper, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_KEEP_FOCUS_ON_PRESS, false));
  CHECK(submit(host, w, frame));
  CHECK(!keeper.nvKeepFocusOnPress);
  CHECK([window makeFirstResponder:field] && editing(window, field));
  click(window, keeper);
  CHECK(presses.back() == kKeeper && window.firstResponder == keeper);

  [host clearNativeNodeViews];
  [window close];
  g_presses = nullptr;
}

// --- The form every native host runs ------------------------------------------------------------

using nv::host::testing::PressFocusScene;
using nv::host::testing::ScriptedApp;

/// A window with a scripted app in it, off screen and pressed with real clicks.
struct Form {
  static constexpr bool kFocusesReadOnly = true;
  ScriptedApp app;
  RCTNvMacComponentView *view;
  NSWindow *window;

  explicit Form(void (^extend)(Nv02Writer &) = nil) {
    const NSRect frame = NSMakeRect(0, 0, PressFocusScene::kWidth, PressFocusScene::kHeight);
    view = [[RCTNvMacComponentView alloc] initWithFrame:frame];
    [view registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
    [view registerTablePlugin:nv::toggle::apple::make_toggle_view_component()];
    window = [[NSWindow alloc] initWithContentRect:frame styleMask:NSWindowStyleMaskTitled
                                           backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed = NO;
    window.contentView = view;
    [window setFrameOrigin:NSMakePoint(-20000, -20000)];
    [window orderFrontRegardless];
    PressFocusScene::build(app.w);
    if (extend != nil) extend(app.w);
    CHECK([view attachNvInterface:&ScriptedApp::get_interface surfaceId:1u]);
    [view renderNvFrame];
  }
  ~Form() {
    [view teardownNvSession];
    [window close];
  }

  [[nodiscard]] NSView *native(uint32_t node) const { return [view nativeViewForNodeId:node]; }
  void focus(uint32_t node) { CHECK([window makeFirstResponder:native(node)]); }
  [[nodiscard]] uint32_t focused() const {
    NSView *fv = ::focused(window);
    for (uint32_t node = PressFocusScene::kField; fv != nil && node <= kLast; ++node) {
      if (native(node) == fv) return node;
    }
    return 0u;
  }
  [[nodiscard]] bool is_editing(uint32_t node) const { return editing(window, native(node)); }
  void press(float x, float y, NSEventType down = NSEventTypeLeftMouseDown, NSEventType up = NSEventTypeLeftMouseUp) {
    const NSPoint at = [view convertPoint:NSMakePoint(x, y) toView:nil];
    for (const NSEventType type : {down, up}) {
      deliver([NSEvent mouseEventWithType:type location:at modifierFlags:0
                                timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber
                                  context:nil eventNumber:0 clickCount:1 pressure:type == down ? 1.0f : 0.0f]);
    }
  }
  void press(uint32_t node) { press(PressFocusScene::box(node).mid_x(), PressFocusScene::box(node).mid_y()); }
  void flush() {
    [view.nvHost dispatchCustomEvent:@"render" onNodeId:PressFocusScene::kRoot];
    [view renderNvFrame];
  }
  [[nodiscard]] bool has_overlay() const { return view.nvHost.hasOpenTopLayerOverlay; }

  static constexpr uint32_t kSwitch = PressFocusScene::kPopover + 1u, kLast = kSwitch;
};

void test_every_press_on_a_form() {
  Form form;
  const auto expect = [](bool is_true, const std::string &what) {
    if (!is_true) std::fprintf(stderr, "press focus: %s\n", what.c_str());
    CHECK(is_true);
  };
  PressFocusScene::check(form.app, form, expect);
  PressFocusScene::check_popover(form.app, form, expect);
  PressFocusScene::check_removal(form.app, form, expect);
}

void test_only_the_primary_button_ends_the_edit() {
  Form form;
  form.focus(PressFocusScene::kField);
  const auto empty = PressFocusScene::box(PressFocusScene::kEmpty);
  form.press(empty.mid_x(), empty.mid_y(), NSEventTypeRightMouseDown, NSEventTypeRightMouseUp);
  CHECK(form.is_editing(PressFocusScene::kField));
  form.press(PressFocusScene::kEmpty);
  CHECK(form.focused() == 0u);
}

/// AppKit gives a switch the focus only with full keyboard access. The edit ends in any case.
void test_a_native_control_ends_the_edit() {
  const auto empty = PressFocusScene::box(PressFocusScene::kEmpty);
  Form form(^(Nv02Writer &w) {
    w.create(Form::kSwitch);
    w.set_children(PressFocusScene::kEmpty, std::vector<uint32_t>{Form::kSwitch});
    size(w, Form::kSwitch, 60.0f, 30.0f);
    CHECK(w.set_bool(Form::kSwitch, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, false));
  });
  form.focus(PressFocusScene::kField);
  NSView *toggle = form.native(Form::kSwitch);
  CHECK(toggle != nil && nv::apple::owns_native_pointer([toggle hitTest:NSMakePoint(NSMinX(toggle.frame) + 20, NSMinY(toggle.frame) + 12)]));
  // A switch follows the mouse in a loop of its own, so its events do not go through the window here.
  NSEvent *down = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDown
                                     location:[form.view convertPoint:NSMakePoint(empty.x + 20, empty.y + 12) toView:nil]
                                modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
                                 windowNumber:form.window.windowNumber context:nil eventNumber:0 clickCount:1 pressure:1.0f];
  CHECK(![form.view.nvHost _forwardMouseEvent:down]);
  CHECK(!form.is_editing(PressFocusScene::kField));
  CHECK(form.app.count(NV_INTERACTION_EVENT_BLUR, PressFocusScene::kField) == 1u);
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_keep_focus_on_press_click();
    test_every_press_on_a_form();
    test_only_the_primary_button_ends_the_edit();
    test_a_native_control_ends_the_edit();
  }
  std::printf("macos_press_focus_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  return g_failures == 0 ? 0 : 1;
}
