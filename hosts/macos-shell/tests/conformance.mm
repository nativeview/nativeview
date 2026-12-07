// The AppKit runner of the host conformance spec ([INV:host-conformance-single-source]): a
// `ScriptedApp` replays each case's `NV02` frames into an `RCTNvMacComponentView` in a real
// window; the probe reads `NSView` geometry, `-hitTest:`, real mouse / key `NSEvent`s through
// `-[NSWindow sendEvent:]`, the views' `NSAccessibility` properties and a bitmap of the view.
#import <AppKit/AppKit.h>

#import <nv/apple/component_host.h>
#import <nv/macos_shell/component_view.h>

#include <nv/host/owned_events.hpp>
#include <nv/host/testing/host_conformance.generated.hpp>
#include <nv/host/testing/scripted_app.hpp>

#include <cstdio>
#include <cstdlib>
#include <memory>

namespace {

namespace conf = nv::host::conformance;
using nv::host::testing::ScriptedApp;

#define NV_REQUIRE(expr)                                                                  \
  do {                                                                                     \
    if (!(expr)) {                                                                         \
      std::fprintf(stderr, "%s:%d: required: %s\n", __FILE__, __LINE__, #expr);           \
      std::abort();                                                                        \
    }                                                                                      \
  } while (0)

void spin() {
  for (int i = 0; i < 4; ++i) [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.002]];
}

struct MacKey {
  unsigned short code;
  NSString *chars;
};

/// The virtual key code and AppKit characters of a W3C `KeyboardEvent.key` value.
MacKey mac_key(std::string_view key) {
  // kVK_ANSI_* of `a`..`z`.
  static constexpr unsigned short kLetters[26] = {0,  11, 8,  2,  14, 3,  5,  4,  34, 38, 40, 37, 46,
                                                  45, 31, 35, 12, 15, 1,  17, 32, 9,  13, 7,  16, 6};
  if (key.size() == 1u && key[0] >= 'a' && key[0] <= 'z') {
    return {kLetters[key[0] - 'a'], [NSString stringWithFormat:@"%c", key[0]]};
  }
  const auto fn = [](unichar c) { return [NSString stringWithCharacters:&c length:1]; };
  if (key == "Enter") return {36u, @"\r"};
  if (key == "Escape") return {53u, @"\x1b"};
  if (key == "Tab") return {48u, @"\t"};
  if (key == "ArrowLeft") return {123u, fn(NSLeftArrowFunctionKey)};
  if (key == "ArrowRight") return {124u, fn(NSRightArrowFunctionKey)};
  if (key == "ArrowDown") return {125u, fn(NSDownArrowFunctionKey)};
  if (key == "ArrowUp") return {126u, fn(NSUpArrowFunctionKey)};
  std::fprintf(stderr, "key outside the conformance key set: %.*s\n", int(key.size()), key.data());
  std::abort();
}

/// The ARIA role of an AppKit accessibility role/subrole (0xFF: none of the spec's roles).
uint8_t aria_role(NSAccessibilityRole role, NSAccessibilitySubrole subrole) {
  if ([role isEqualToString:NSAccessibilityButtonRole]) return NV_ARIA_ROLE_BUTTON;
  if ([role isEqualToString:@"AXHeading"]) return NV_ARIA_ROLE_HEADING;
  if ([role isEqualToString:NSAccessibilityCheckBoxRole]) {
    return [subrole isEqualToString:NSAccessibilitySwitchSubrole] ? NV_ARIA_ROLE_SWITCH : NV_ARIA_ROLE_CHECKBOX;
  }
  if ([role isEqualToString:NSAccessibilityRadioButtonRole]) return NV_ARIA_ROLE_RADIO;
  if ([role isEqualToString:NSAccessibilityProgressIndicatorRole]) return NV_ARIA_ROLE_PROGRESS_BAR;
  if ([role isEqualToString:NSAccessibilitySliderRole]) return NV_ARIA_ROLE_SLIDER;
  if ([role isEqualToString:NSAccessibilityImageRole]) return NV_ARIA_ROLE_IMAGE;
  if ([role isEqualToString:NSAccessibilityStaticTextRole]) return NV_ARIA_ROLE_TEXT;
  if ([role isEqualToString:NSAccessibilityLinkRole]) return NV_ARIA_ROLE_LINK;
  if ([role isEqualToString:NSAccessibilityTextFieldRole]) return NV_ARIA_ROLE_TEXT_BOX;
  if ([role isEqualToString:NSAccessibilityListRole]) return NV_ARIA_ROLE_LIST;
  if ([role isEqualToString:NSAccessibilityScrollAreaRole]) return NV_ARIA_ROLE_SCROLL_AREA;
  return 0xFFu;
}

class MacProbe final : public conf::Probe {
 public:
  explicit MacProbe(const conf::Case &c) {
    root_ = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, c.width, c.height)];
    window_ = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, c.width, c.height)
                                          styleMask:NSWindowStyleMaskBorderless
                                            backing:NSBackingStoreBuffered
                                              defer:NO];
    window_.releasedWhenClosed = NO;
    window_.colorSpace = NSColorSpace.sRGBColorSpace;
    window_.contentView = root_;
    [window_ setFrameOrigin:NSMakePoint(-20000, -20000)];  // on screen for event delivery, out of sight
    [window_ orderFrontRegardless];
    [root_.nvHost updateSurfaceWidth:c.width height:c.height scaleFactor:1.0f];
  }
  ~MacProbe() override {
    [window_ close];
    [root_ teardownNvSession];
    spin();
  }

  void deliver(std::span<const uint8_t> frame) override {
    app_.serve(frame);
    if (!attached_) {
      NV_REQUIRE([root_ attachNvInterface:&ScriptedApp::get_interface surfaceId:1u]);
      attached_ = true;
    } else {
      nv::host::OwnedEvents flush;
      NV_REQUIRE(flush.push_raw(ScriptedApp::flush_event(root_.nvSurfaceId)));
      [root_.nvHost dispatchOwnedEvents:std::move(flush)];
    }
    [root_ renderNvFrame];
    spin();
  }

  std::optional<conf::Rect> frame(uint32_t node) override {
    NSView *v = [root_ nativeViewForNodeId:node];
    if (v == nil || v == root_ || ![v isDescendantOf:root_] || v.isHiddenOrHasHiddenAncestor) {
      return std::nullopt;
    }
    const NSRect r = [v convertRect:v.bounds toView:root_];
    return conf::Rect{float(r.origin.x), float(r.origin.y), float(r.size.width), float(r.size.height)};
  }

  uint32_t hit(float x, float y) override {
    for (NSView *v = [root_ hitTest:[root_ convertPoint:NSMakePoint(x, y) toView:root_.superview]]; v != nil && v != root_;
         v = v.superview) {
      if (const uint32_t id = [root_.nvHost nodeIdForNativeView:v]; id != 0u) return id;
    }
    return 0u;
  }

  void click(float x, float y) override {
    const NSPoint at = [root_ convertPoint:NSMakePoint(x, y) toView:nil];
    for (const NSEventType type : {NSEventTypeLeftMouseDown, NSEventTypeLeftMouseUp}) {
      [NSApp sendEvent:[NSEvent mouseEventWithType:type
                                          location:at
                                     modifierFlags:0
                                         timestamp:NSProcessInfo.processInfo.systemUptime
                                      windowNumber:window_.windowNumber
                                           context:nil
                                       eventNumber:0
                                        clickCount:1
                                          pressure:type == NSEventTypeLeftMouseDown ? 1.0f : 0.0f]];
    }
    spin();
  }

  void key(uint32_t node, std::string_view key) override {
    NSView *v = [root_ nativeViewForNodeId:node];
    NV_REQUIRE(v != nil && [window_ makeFirstResponder:v]);
    const MacKey k = mac_key(key);
    for (const NSEventType type : {NSEventTypeKeyDown, NSEventTypeKeyUp}) {
      NSEvent *ev = [NSEvent keyEventWithType:type
                                     location:NSZeroPoint
                                modifierFlags:0
                                    timestamp:NSProcessInfo.processInfo.systemUptime
                                 windowNumber:window_.windowNumber
                                      context:nil
                                   characters:k.chars
                  charactersIgnoringModifiers:k.chars
                                    isARepeat:NO
                                      keyCode:k.code];
      if (key == "Tab") [NSApp sendEvent:ev];
      else [window_ sendEvent:ev];
    }
    spin();
  }

  std::vector<conf::Event> take_events() override { return app_.take_interaction_events<conf::Event>(); }

  // What VoiceOver reads: the node view's `NSAccessibility` element.
  std::optional<conf::A11y> a11y(uint32_t node) override {
    NSView *v = [root_ nativeViewForNodeId:node];
    if (v == nil || v.isHiddenOrHasHiddenAncestor || !v.isAccessibilityElement) return std::nullopt;
    NSString *label = v.accessibilityLabel;
    const uint8_t role = aria_role(v.accessibilityRole, v.accessibilitySubrole);
    std::optional<uint8_t> checked;
    std::optional<float> value_now;
    if ([v.accessibilityValue isKindOfClass:[NSNumber class]]) {
      NSNumber *num = (NSNumber *)v.accessibilityValue;
      if (role == NV_ARIA_ROLE_CHECKBOX || role == NV_ARIA_ROLE_SWITCH || role == NV_ARIA_ROLE_RADIO) {
        const int chk = num.intValue;
        checked = chk == 1 ? NV_ARIA_TRI_STATE_TRUE : chk == 2 ? NV_ARIA_TRI_STATE_MIXED : NV_ARIA_TRI_STATE_FALSE;
      } else if (role == NV_ARIA_ROLE_PROGRESS_BAR || role == NV_ARIA_ROLE_SLIDER) {
        value_now = num.floatValue;
      }
    }
    return conf::A11y{role, label != nil ? std::string(label.UTF8String) : std::string(), checked, value_now};
  }

  std::optional<uint32_t> pixel(float x, float y) override {
    const NSSize size = root_.bounds.size;
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr
                                                                    pixelsWide:static_cast<NSInteger>(size.width)
                                                                    pixelsHigh:static_cast<NSInteger>(size.height)
                                                                 bitsPerSample:8
                                                               samplesPerPixel:4
                                                                      hasAlpha:YES
                                                                      isPlanar:NO
                                                                colorSpaceName:NSDeviceRGBColorSpace
                                                                   bytesPerRow:0
                                                                  bitsPerPixel:0];
    rep.size = size;
    [root_ cacheDisplayInRect:root_.bounds toBitmapImageRep:rep];
    NSColor *c = [[rep colorAtX:NSInteger(x) y:NSInteger(y)] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if (c == nil) return std::nullopt;
    const auto byte = [](CGFloat f) { return uint32_t(std::lround(std::clamp(f, 0.0, 1.0) * 255.0)); };
    return byte(c.redComponent) << 24u | byte(c.greenComponent) << 16u | byte(c.blueComponent) << 8u | byte(c.alphaComponent);
  }

  void focus(uint32_t node) override {
    NSView *v = [root_ nativeViewForNodeId:node];
    NV_REQUIRE(v != nil && [window_ makeFirstResponder:v]);
    spin();
  }

  uint32_t focused() override {
    NSResponder *fr = window_.firstResponder;
    NSView *v = nil;
    if ([fr isKindOfClass:[NSText class]] && [((NSText *)fr).delegate isKindOfClass:[NSView class]]) {
      v = (NSView *)((NSText *)fr).delegate;
    } else if ([fr isKindOfClass:[NSView class]]) {
      v = (NSView *)fr;
    }
    for (; v != nil && v != root_; v = v.superview) {
      if (const uint32_t id = [root_.nvHost nodeIdForNativeView:v]; id != 0u) return id;
    }
    return 0u;
  }

  std::vector<uint32_t> take_close_events() override { return app_.take_close_events(); }

  void scroll(uint32_t node, float dx, float dy) override {
    NSView *v = [root_ nativeViewForNodeId:node];
    if (![v isKindOfClass:[NSScrollView class]]) return;
    NSScrollView *sv = (NSScrollView *)v;
    NSClipView *clip = sv.contentView;
    const NSRect b = clip.bounds;
    const NSRect target = NSMakeRect(b.origin.x + dx, b.origin.y + dy, b.size.width, b.size.height);
    [clip scrollToPoint:[clip constrainBoundsRect:target].origin];
    [sv reflectScrolledClipView:clip];
    spin();
  }

  std::optional<std::pair<float, float>> scroll_offset(uint32_t node) override {
    NSView *v = [root_ nativeViewForNodeId:node];
    if (![v isKindOfClass:[NSScrollView class]]) return std::nullopt;
    const NSPoint o = ((NSScrollView *)v).contentView.bounds.origin;
    return std::pair<float, float>{float(o.x), float(o.y)};
  }

 private:
  ScriptedApp app_;  // outlives the view's runtime surface
  RCTNvMacComponentView *root_ = nil;
  NSWindow *window_ = nil;
  bool attached_ = false;
};

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    const conf::Report report =
        nv::host::conformance::run("macos", [](const conf::Case &c) { return std::make_unique<MacProbe>(c); });
    return report.print("macos") ? 0 : 1;
  }
}
