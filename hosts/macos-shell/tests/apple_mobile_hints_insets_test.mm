#import "NveAppleKeyboardObserver.h"
#import "RCTNveMacComponentView.h"

#include <nve/generated/nve_abi.generated.h>
#include <nve/generated/nve_tables.generated.h>

#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>

namespace {

int g_failures = 0;

void expect_true(bool cond, const char *expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL line %d: %s\n", line, expr);
    ++g_failures;
  }
}

#define EXPECT(cond) expect_true((cond), #cond, __LINE__)

float read_f32_le(const uint8_t *p) {
  const uint32_t bits = static_cast<uint32_t>(p[0]) | (static_cast<uint32_t>(p[1]) << 8u) |
                        (static_cast<uint32_t>(p[2]) << 16u) | (static_cast<uint32_t>(p[3]) << 24u);
  float out = 0.0f;
  std::memcpy(&out, &bits, sizeof(out));
  return out;
}

uint16_t read_u16_le(const uint8_t *p) {
  return static_cast<uint16_t>(p[0]) | static_cast<uint16_t>(static_cast<uint16_t>(p[1]) << 8u);
}

void test_keyboard_geometry_and_le_encoding() {
  using namespace nve::apple;
  // 1. Full-screen iPhone docked keyboard.
  {
    KeyboardGeometryInput in{};
    in.view_bounds = CGRectMake(0, 0, 390, 844);
    in.kb_frame_in_view = CGRectMake(0, 508, 390, 336);
    in.animation_duration_s = 0.25;
    const auto res = compute_keyboard_geometry(in);
    EXPECT(std::fabs(res.height - 336.0f) < 0.01f);
    EXPECT(res.animation_duration_ms == 250u);
    EXPECT((res.flags & NVE_KEYBOARD_INSET_FLAG_VISIBLE) != 0u);
    EXPECT((res.flags & NVE_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS) != 0u);
    EXPECT((res.flags & NVE_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE) == 0u);

    uint8_t buf[NVE_WINDOW_KEYBOARD_INSETS_BYTES];
    encode_keyboard_insets_le(res.height, res.animation_duration_ms, res.flags, buf);
    EXPECT(std::fabs(read_f32_le(buf) - 336.0f) < 0.01f);
    EXPECT(read_u16_le(buf + 4) == 250u);
    EXPECT(read_u16_le(buf + 6) == res.flags);
  }

  // 2. iPad Split View docked keyboard (narrow app column, full-width docked overlap).
  {
    KeyboardGeometryInput in{};
    in.view_bounds = CGRectMake(0, 0, 375, 1024);
    in.kb_frame_in_view = CGRectMake(-649, 680, 1024, 344);
    in.animation_duration_s = 0.25;
    const auto res = compute_keyboard_geometry(in);
    EXPECT(std::fabs(res.height - 344.0f) < 0.01f);
    EXPECT((res.flags & NVE_KEYBOARD_INSET_FLAG_VISIBLE) != 0u);
  }

  // 3. Floating / undocked iPad keyboard (lifted off bottom) -> 0.
  {
    KeyboardGeometryInput in{};
    in.view_bounds = CGRectMake(0, 0, 1024, 768);
    in.kb_frame_in_view = CGRectMake(600, 320, 320, 260);
    in.animation_duration_s = 0.25;
    const auto res = compute_keyboard_geometry(in);
    EXPECT(res.height == 0.0f);
    EXPECT((res.flags & NVE_KEYBOARD_INSET_FLAG_VISIBLE) == 0u);
  }

  // 4. Floating iPad keyboard dragged down to bottom edge (narrow width on wide iPad) -> 0.
  {
    KeyboardGeometryInput in{};
    in.view_bounds = CGRectMake(0, 0, 1024, 768);
    in.kb_frame_in_view = CGRectMake(680, 508, 320, 260);
    in.animation_duration_s = 0.25;
    const auto res = compute_keyboard_geometry(in);
    EXPECT(res.height == 0.0f);
    EXPECT((res.flags & NVE_KEYBOARD_INSET_FLAG_VISIBLE) == 0u);
  }

  // 5. Hide notification -> 0 even if rect overlaps.
  {
    KeyboardGeometryInput in{};
    in.view_bounds = CGRectMake(0, 0, 390, 844);
    in.kb_frame_in_view = CGRectMake(0, 508, 390, 336);
    in.is_hide = true;
    in.animation_duration_s = 0.25;
    const auto res = compute_keyboard_geometry(in);
    EXPECT(res.height == 0.0f);
    EXPECT(res.animation_duration_ms == 250u);
    EXPECT((res.flags & NVE_KEYBOARD_INSET_FLAG_VISIBLE) == 0u);
  }

  // 6. Safe-area 16-byte LE wire encoding + negative/NaN sanitization.
  {
    uint8_t buf[NVE_WINDOW_SAFE_AREA_INSETS_BYTES];
    encode_safe_area_insets_le(59.0f, -4.0f, 34.0f, NAN, buf);
    EXPECT(std::fabs(read_f32_le(buf + 0) - 59.0f) < 0.01f);
    EXPECT(read_f32_le(buf + 4) == 0.0f);
    EXPECT(std::fabs(read_f32_le(buf + 8) - 34.0f) < 0.01f);
    EXPECT(read_f32_le(buf + 12) == 0.0f);
  }
}

}  // namespace

int main() {
  @autoreleasepool {
    test_keyboard_geometry_and_le_encoding();
  }
  if (g_failures != 0) {
    std::fprintf(stderr, "apple_mobile_hints_insets_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("apple_mobile_hints_insets_test: all checks passed\n");
  return 0;
}
