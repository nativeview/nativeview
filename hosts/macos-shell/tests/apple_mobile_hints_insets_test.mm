#import "NveAppleKeyboardObserver.h"
#import "NveAppleTextInputHints.h"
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

void test_all_16_autofill_hints_and_quicktype_autocorrect() {
  using namespace nve::apple;
  // Absent autofill hint on plain text keeps default prose autocorrection and does NOT suppress
  // inline prediction, whereas explicit `NVE_AUTOFILL_HINT_OFF` disables both.
  {
    NodeSemantics absent{};
    const ResolvedTextInputHints h = resolve_text_input_hints(absent);
    EXPECT(!h.autofill_hint.has_value());
    EXPECT(h.autocorrect == ResolvedAutocorrect::Default);
    EXPECT(!h.suppress_inline_prediction);
    EXPECT(mac_content_type_for_autofill(h.autofill_hint) == nil);
  }
  for (uint8_t hint = NVE_AUTOFILL_HINT_OFF; hint <= NVE_AUTOFILL_HINT_CC_CSC; ++hint) {
    NodeSemantics sem{};
    sem.autofill = hint;
    const ResolvedTextInputHints h = resolve_text_input_hints(sem);
    EXPECT(h.autofill_hint.has_value() && *h.autofill_hint == hint);
    if (hint == NVE_AUTOFILL_HINT_OFF) {
      EXPECT(mac_content_type_for_autofill(hint) == nil);
      EXPECT(h.autocorrect == ResolvedAutocorrect::No);
      EXPECT(h.suppress_inline_prediction);
    } else {
      // macOS 14+ SDK maps every non-Off autofill hint to a non-nil typed NSTextContentType.
      if (@available(macOS 14.0, *)) {
        EXPECT(mac_content_type_for_autofill(hint) != nil);
      }
      // Critical QuickType rule: NEVER disable autocorrection while an autofill hint is set.
      EXPECT(h.autocorrect == ResolvedAutocorrect::Default);
      EXPECT(!h.suppress_inline_prediction);
    }
  }

  // Distinct macOS content types for key hints.
  EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_USERNAME) == NSTextContentTypeUsername);
  EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_CURRENT_PASSWORD) == NSTextContentTypePassword);
  EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_ONE_TIME_CODE) == NSTextContentTypeOneTimeCode);
  if (@available(macOS 14.0, *)) {
    EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_EMAIL) == NSTextContentTypeEmailAddress);
    EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_NEW_PASSWORD) == NSTextContentTypeNewPassword);
    EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_CC_NUMBER) == NSTextContentTypeCreditCardNumber);
    EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_CC_EXP) == NSTextContentTypeCreditCardExpiration);
    EXPECT(mac_content_type_for_autofill(NVE_AUTOFILL_HINT_CC_CSC) == NSTextContentTypeCreditCardSecurityCode);
  }
}

void test_input_mode_precedence_and_secure_pin_keyboard() {
  using namespace nve::apple;
  // Explicit input_mode wins over input_kind.
  {
    NodeSemantics sem{};
    sem.input_kind = NVE_INPUT_KIND_TEXT;
    sem.input_mode = NVE_INPUT_MODE_NUMERIC;
    const auto h = resolve_text_input_hints(sem);
    EXPECT(h.keyboard == ResolvedKeyboardKind::NumberPad);
    EXPECT(h.return_key == ResolvedReturnKey::Done);
    EXPECT(h.autocap == ResolvedAutocap::None);
    EXPECT(h.autocorrect == ResolvedAutocorrect::No);
  }
  {
    NodeSemantics sem{};
    sem.input_mode = NVE_INPUT_MODE_DECIMAL;
    const auto h = resolve_text_input_hints(sem);
    EXPECT(h.keyboard == ResolvedKeyboardKind::DecimalPad);
  }
  {
    NodeSemantics sem{};
    sem.input_mode = NVE_INPUT_MODE_SEARCH;
    const auto h = resolve_text_input_hints(sem);
    EXPECT(h.keyboard == ResolvedKeyboardKind::WebSearch);
    EXPECT(h.return_key == ResolvedReturnKey::Search);
  }
  // Multiline always keeps Default return key even if search/email.
  {
    NodeSemantics sem{};
    sem.input_mode = NVE_INPUT_MODE_SEARCH;
    sem.multiline = true;
    const auto h = resolve_text_input_hints(sem);
    EXPECT(h.return_key == ResolvedReturnKey::Default);
  }
  // Fallback from input_kind when input_mode == TEXT.
  {
    NodeSemantics sem{};
    sem.input_kind = NVE_INPUT_KIND_EMAIL;
    const auto h = resolve_text_input_hints(sem);
    EXPECT(h.keyboard == ResolvedKeyboardKind::Email);
    EXPECT(h.autocap == ResolvedAutocap::None);
  }
  {
    NodeSemantics sem{};
    sem.input_kind = NVE_INPUT_KIND_TEL;
    const auto h = resolve_text_input_hints(sem);
    EXPECT(h.keyboard == ResolvedKeyboardKind::Phone);
  }
  {
    NodeSemantics sem{};
    sem.input_kind = NVE_INPUT_KIND_URL;
    const auto h = resolve_text_input_hints(sem);
    EXPECT(h.keyboard == ResolvedKeyboardKind::Url);
  }
  {
    NodeSemantics sem{};
    sem.input_kind = NVE_INPUT_KIND_NUMBER;
    const auto h = resolve_text_input_hints(sem);
    EXPECT(h.keyboard == ResolvedKeyboardKind::DecimalPad);
  }
  // Secure PIN (secure + numeric/decimal/tel) uses NumberPad; secure text uses Default.
  {
    NodeSemantics sem{};
    sem.secure_text_entry = true;
    sem.input_mode = NVE_INPUT_MODE_NUMERIC;
    const auto h = resolve_text_input_hints(sem);
    EXPECT(h.keyboard == ResolvedKeyboardKind::NumberPad);
  }
  {
    NodeSemantics sem{};
    sem.secure_text_entry = true;
    sem.input_mode = NVE_INPUT_MODE_EMAIL;
    const auto h = resolve_text_input_hints(sem);
    EXPECT(h.keyboard == ResolvedKeyboardKind::Default);
  }
  // OTP with autofill keeps autocorrect Default (QuickType bar visible) and NumberPad.
  {
    NodeSemantics sem{};
    sem.input_mode = NVE_INPUT_MODE_NUMERIC;
    sem.autofill = NVE_AUTOFILL_HINT_ONE_TIME_CODE;
    const auto h = resolve_text_input_hints(sem);
    EXPECT(h.keyboard == ResolvedKeyboardKind::NumberPad);
    EXPECT(h.autocorrect == ResolvedAutocorrect::Default);
    EXPECT(h.autocap == ResolvedAutocap::None);
  }
}

void test_max_length_grapheme_guard() {
  using namespace nve::apple;
  // ASCII cap.
  EXPECT(should_allow_text_input_replacement(@"12345", NSMakeRange(5, 0), @"6", 6, NO) == YES);
  EXPECT(should_allow_text_input_replacement(@"123456", NSMakeRange(6, 0), @"7", 6, NO) == NO);
  // Backspace always allowed.
  EXPECT(should_allow_text_input_replacement(@"123456", NSMakeRange(5, 1), @"", 6, NO) == YES);
  // IME marked text always allowed so CJK composition never drops.
  EXPECT(should_allow_text_input_replacement(@"123456", NSMakeRange(6, 0), @"あ", 6, YES) == YES);
  // Grapheme cluster (family emoji = 1 grapheme, multiple UTF-16 code units).
  NSString *emoji = @"\U0001F468\u200D\U0001F469\u200D\U0001F467";
  EXPECT(should_allow_text_input_replacement(@"ab", NSMakeRange(2, 0), emoji, 3, NO) == YES);
  EXPECT(should_allow_text_input_replacement(@"abc", NSMakeRange(3, 0), emoji, 3, NO) == NO);
  // Multi-grapheme paste / OTP autofill exceeding maxLength is permitted here so downstream
  // `clamp_max_length` truncates it cleanly to the first `maxLength` graphemes instead of dropping it.
  EXPECT(should_allow_text_input_replacement(@"", NSMakeRange(0, 0), @"12345678", 6, NO) == YES);
  EXPECT(should_allow_text_input_replacement(@"1234", NSMakeRange(4, 0), @"5678", 6, NO) == YES);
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
    test_all_16_autofill_hints_and_quicktype_autocorrect();
    test_input_mode_precedence_and_secure_pin_keyboard();
    test_max_length_grapheme_guard();
    test_keyboard_geometry_and_le_encoding();
  }
  if (g_failures != 0) {
    std::fprintf(stderr, "apple_mobile_hints_insets_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("apple_mobile_hints_insets_test: all checks passed\n");
  return 0;
}
