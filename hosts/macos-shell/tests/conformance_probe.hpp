#pragma once

#import <AppKit/AppKit.h>

#import <nv/apple/component_host.h>
#import <nv/macos_shell/component_view.h>

#include <nv/host/owned_events.hpp>
#include <nv/host/testing/scripted_app.hpp>

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <functional>
#include <memory>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace nv::macos::test {

#define NV_MAC_CONF_REQUIRE(expr)                                                          \
  do {                                                                                     \
    if (!(expr)) {                                                                         \
      std::fprintf(stderr, "%s:%d: required: %s\n", __FILE__, __LINE__, #expr);           \
      std::abort();                                                                        \
    }                                                                                      \
  } while (0)

inline void conformance_spin() {
  for (int i = 0; i < 4; ++i) {
    [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.002]];
  }
}

struct MacKey {
  unsigned short code;
  NSString *chars;
};

/// The virtual key code and AppKit characters of a W3C `KeyboardEvent.key` value.
inline MacKey conformance_mac_key(std::string_view key) {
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
inline uint8_t conformance_aria_role(NSAccessibilityRole role, NSAccessibilitySubrole subrole) {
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

template <class Suite>
class MacConformanceProbe final : public Suite::Probe {
 public:
  using SetupFn = std::function<void(RCTNvMacComponentView *)>;

  explicit MacConformanceProbe(const typename Suite::Case &c, SetupFn setup = {}) {
    root_ = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, c.width, c.height)];
    if (setup) setup(root_);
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

  ~MacConformanceProbe() override {
    [window_ close];
    [root_ teardownNvSession];
    conformance_spin();
  }

  void deliver(std::span<const uint8_t> frame) override {
    app_.serve(frame);
    if (!attached_) {
      NV_MAC_CONF_REQUIRE([root_ attachNvInterface:&nv::host::testing::ScriptedApp::get_interface surfaceId:1u]);
      attached_ = true;
    } else {
      nv::host::OwnedEvents flush;
      NV_MAC_CONF_REQUIRE(flush.push_raw(nv::host::testing::ScriptedApp::flush_event(root_.nvSurfaceId)));
      [root_.nvHost dispatchOwnedEvents:std::move(flush)];
    }
    [root_ renderNvFrame];
    conformance_spin();
  }

  std::optional<typename Suite::Rect> frame(uint32_t node) override {
    NSView *v = [root_ nativeViewForNodeId:node];
    if (v == nil || v == root_ || ![v isDescendantOf:root_] || v.isHiddenOrHasHiddenAncestor) {
      return std::nullopt;
    }
    const NSRect r = [v convertRect:v.bounds toView:root_];
    return typename Suite::Rect{float(r.origin.x), float(r.origin.y), float(r.size.width), float(r.size.height)};
  }

  uint32_t hit(float x, float y) override {
    for (NSView *v = [root_ hitTest:[root_ convertPoint:NSMakePoint(x, y) toView:root_.superview]];
         v != nil && v != root_; v = v.superview) {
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
    conformance_spin();
  }

  void key(uint32_t node, std::string_view key) override {
    NSView *v = [root_ nativeViewForNodeId:node];
    NV_MAC_CONF_REQUIRE(v != nil && [window_ makeFirstResponder:v]);
    const MacKey k = conformance_mac_key(key);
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
    conformance_spin();
  }

  std::vector<typename Suite::Event> take_events() override {
    return app_.take_interaction_events<typename Suite::Event>();
  }

  // What VoiceOver reads: the node view's `NSAccessibility` element.
  std::optional<typename Suite::A11y> a11y(uint32_t node) override {
    NSView *v = [root_ nativeViewForNodeId:node];
    if (v == nil || v.isHiddenOrHasHiddenAncestor || !v.isAccessibilityElement) return std::nullopt;
    NSString *label = v.accessibilityLabel;
    const uint8_t role = conformance_aria_role(v.accessibilityRole, v.accessibilitySubrole);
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
    return typename Suite::A11y{role, label != nil ? std::string(label.UTF8String) : std::string(), checked, value_now};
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
    return byte(c.redComponent) << 24u | byte(c.greenComponent) << 16u | byte(c.blueComponent) << 8u |
           byte(c.alphaComponent);
  }

  void focus(uint32_t node) override {
    NSView *v = [root_ nativeViewForNodeId:node];
    NV_MAC_CONF_REQUIRE(v != nil && [window_ makeFirstResponder:v]);
    conformance_spin();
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
    conformance_spin();
  }

  std::optional<std::pair<float, float>> scroll_offset(uint32_t node) override {
    NSView *v = [root_ nativeViewForNodeId:node];
    if (![v isKindOfClass:[NSScrollView class]]) return std::nullopt;
    const NSPoint o = ((NSScrollView *)v).contentView.bounds.origin;
    return std::pair<float, float>{float(o.x), float(o.y)};
  }

 private:
  nv::host::testing::ScriptedApp app_;  // outlives the view's runtime surface
  RCTNvMacComponentView *root_ = nil;
  NSWindow *window_ = nil;
  bool attached_ = false;
};

}  // namespace nv::macos::test
