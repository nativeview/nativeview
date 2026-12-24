// The pure half of the UIKit keyboard observer, on macOS: which keyboards are docked, how much of a
// view one covers, and that a window record is delivered once.
#import <nv/apple/keyboard_observer.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <limits>

namespace {

using nv::apple::keyboard_insets;
using nv::apple::keyboard_is_docked;

constexpr uint16_t kShown = NV_KEYBOARD_INSET_FLAG_VISIBLE | NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS;
constexpr uint16_t kHidden = NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS;
const CGRect kPhone = CGRectMake(0, 0, 390, 844);
const CGRect kPad = CGRectMake(0, 0, 1024, 768);

void test_docked_keyboards() {
  CHECK(keyboard_is_docked(CGRectMake(0, 508, 390, 336), kPhone));
  // Rotated phone, and iPad next to another app: the frame is the screen's, not the app's.
  CHECK(keyboard_is_docked(CGRectMake(0, 200, 844, 190), CGRectMake(0, 0, 844, 390)));
  CHECK(keyboard_is_docked(CGRectMake(0, 424, 1024, 344), kPad));
  // The shortcut bar an external keyboard leaves on screen.
  CHECK(keyboard_is_docked(CGRectMake(0, 713, 1024, 55), kPad));
  // Floating, also when dragged to the bottom edge; split; undocked at full width.
  CHECK(!keyboard_is_docked(CGRectMake(600, 320, 320, 260), kPad));
  CHECK(!keyboard_is_docked(CGRectMake(680, 508, 320, 260), kPad));
  CHECK(!keyboard_is_docked(CGRectMake(0, 300, 1024, 260), kPad));
  // Sliding out: the end frame lies below the screen, so it is docked and covers nothing.
  CHECK(keyboard_is_docked(CGRectMake(0, 844, 390, 336), kPhone));
}

void check_insets(const NvKeyboardInsets &got, float height, uint16_t ms, uint16_t flags, int line) {
  if (std::fabs(got.height - height) < 0.001f && got.animation_duration_ms == ms && got.flags == flags) return;
  std::fprintf(stderr, "line %d: got %.3f pt, %u ms, flags %u\n", line, static_cast<double>(got.height),
               got.animation_duration_ms, got.flags);
  ++g_failures;
}
#define CHECK_INSETS(got, height, ms, flags) check_insets((got), (height), (ms), (flags), __LINE__)

void test_covered_height() {
  CHECK_INSETS(keyboard_insets(kPhone, CGRectMake(0, 508, 390, 336), 0.25), 336.0f, 250, kShown);
  CHECK_INSETS(keyboard_insets(CGRectMake(0, 0, 844, 390), CGRectMake(0, 200, 844, 190), 0.25), 190.0f, 250, kShown);
  // Hidden, and slid out below the view.
  CHECK_INSETS(keyboard_insets(kPhone, CGRectNull, 0.25), 0.0f, 250, kHidden);
  CHECK_INSETS(keyboard_insets(kPhone, CGRectMake(0, 844, 390, 336), 0.25), 0.0f, 250, kHidden);
  // A narrow Split View column under a keyboard as wide as the screen.
  CHECK_INSETS(keyboard_insets(CGRectMake(0, 0, 375, 1024), CGRectMake(-649, 680, 1024, 344), 0.0), 344.0f, 0, kShown);
  // A view that ends 100 pt above the window's bottom, and one entirely above the keyboard.
  CHECK_INSETS(keyboard_insets(CGRectMake(0, 0, 390, 744), CGRectMake(0, 508, 390, 336), 0.0), 236.0f, 0, kShown);
  CHECK_INSETS(keyboard_insets(CGRectMake(0, 0, 390, 400), CGRectMake(0, 408, 390, 336), 0.0), 0.0f, 0, kHidden);
  // A finger drag, interrupted and reversed, is followed point by point.
  for (const CGFloat top : {508.0, 508.4, 640.25, 809.0, 640.25, 508.0}) {
    CHECK_INSETS(keyboard_insets(kPhone, CGRectMake(0, top, 390, 336), 0.0), static_cast<float>(844.0 - top), 0, kShown);
  }
  // Durations no u16 holds.
  CHECK(keyboard_insets(kPhone, CGRectNull, 1e9).animation_duration_ms == 65535u);
  for (const double bad : {-1.0, 0.0, std::numeric_limits<double>::quiet_NaN()}) {
    CHECK(keyboard_insets(kPhone, CGRectNull, bad).animation_duration_ms == 0u);
  }
}

void test_a_record_is_delivered_once() {
  RCTNvMacComponentView *view = macos_test::make_view();
  CHECK([view attachNvInterface:&DemoApp::get_interface surfaceId:1u]);
  nv::apple::WindowRecordSlot<NvSafeAreaInsets> slot;
  const NvSafeAreaInsets notch{59.0f, 0.0f, 34.0f, 0.0f};
  CHECK(!slot.push(nil, NV_EVENT_WINDOW_SAFE_AREA_INSETS, notch));  // not delivered, so still news
  CHECK(slot.push(view.nvHost, NV_EVENT_WINDOW_SAFE_AREA_INSETS, notch));
  CHECK(!slot.push(view.nvHost, NV_EVENT_WINDOW_SAFE_AREA_INSETS, notch));
  CHECK(slot.push(view.nvHost, NV_EVENT_WINDOW_SAFE_AREA_INSETS, NvSafeAreaInsets{}));
  CHECK(slot.push(view.nvHost, NV_EVENT_WINDOW_SAFE_AREA_INSETS, notch));
  [view teardownNvSession];
}

}  // namespace

int main() {
  @autoreleasepool {
    test_docked_keyboards();
    test_covered_height();
    test_a_record_is_delivered_once();
  }
  if (g_failures != 0) {
    std::fprintf(stderr, "apple_mobile_hints_insets_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("apple_mobile_hints_insets_test: all checks passed\n");
  return 0;
}
