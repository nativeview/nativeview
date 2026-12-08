// Unit tests for `nv/host/leaf_measure.hpp`: row decoding, bounds checks, NaN/negative
// sanitization, padding/border subtraction, available-space modes, and text measurement helper.
#include <nv/host/leaf_measure.hpp>

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <limits>
#include <string_view>

namespace {

int g_failures = 0;

void expect_true(bool cond, const char* msg, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL leaf_measure.cpp:%d: %s\n", line, msg);
    ++g_failures;
  }
}

void expect_near(float actual, float expected, const char* msg, int line) {
  if (!std::isfinite(actual) || std::fabs(actual - expected) > 1e-4f) {
    std::fprintf(stderr, "FAIL leaf_measure.cpp:%d: %s (got %.4f, want %.4f)\n", line, msg, actual, expected);
    ++g_failures;
  }
}

#define EXPECT_TRUE(c) expect_true((c), #c, __LINE__)
#define EXPECT_NEAR(a, e) expect_near((a), (e), #a " == " #e, __LINE__)

NvLeafMeasureInput base_input() noexcept {
  NvLeafMeasureInput in{};
  in.known_width = std::numeric_limits<float>::quiet_NaN();
  in.known_height = std::numeric_limits<float>::quiet_NaN();
  in.avail_width = 0.0f;
  in.avail_height = 0.0f;
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  return in;
}

NvFieldSpec make_spec(uint8_t word, uint8_t shift, uint8_t bits) noexcept {
  NvFieldSpec s{};
  s.word = word;
  s.shift = shift;
  s.bits = bits;
  return s;
}

void test_row_bits_and_str_bounds() {
  const uint32_t words[4] = {0x0000'00A5u, 3u, 5u, 0xFFFF'FFFEu};
  const char slab[] = "abcHelloXYZ";
  NvLeafMeasureInput in = base_input();
  in.row_words = words;
  in.row_word_count = 4u;
  in.text_slab = NvStrSlice{reinterpret_cast<const uint8_t*>(slab), sizeof(slab) - 1u};

  const NvFieldSpec bits_ok = make_spec(0u, 0u, 8u);
  const NvFieldSpec bits_oob = make_spec(4u, 0u, 8u);
  EXPECT_TRUE(nv::host::leaf_row_bits(in, bits_ok, 99u) == 0xA5u);
  EXPECT_TRUE(nv::host::leaf_row_bits(in, bits_oob, 99u) == 99u);

  const NvFieldSpec str_ok = make_spec(1u, 0u, 32u);
  EXPECT_TRUE(nv::host::leaf_row_str(in, str_ok) == "Hello");

  // Missing second word for Str (`spec.word + 1 >= row_word_count`).
  const NvFieldSpec str_tail = make_spec(3u, 0u, 32u);
  EXPECT_TRUE(nv::host::leaf_row_str(in, str_tail).empty());

  // Integer-overflow-resistant offset + len bounds check (`off + len` wraps uint32).
  const uint32_t wrap_words[2] = {10u, 0xFFFF'FFFCu};
  in.row_words = wrap_words;
  in.row_word_count = 2u;
  const NvFieldSpec str_wrap = make_spec(0u, 0u, 32u);
  EXPECT_TRUE(nv::host::leaf_row_str(in, str_wrap).empty());

  // Null row_words and null text_slab return safe fallbacks.
  NvLeafMeasureInput empty = base_input();
  EXPECT_TRUE(nv::host::leaf_row_bits(empty, bits_ok, 7u) == 7u);
  EXPECT_TRUE(nv::host::leaf_row_str(empty, str_ok).empty());
}

void test_fixed_box_and_clamped_box_modes() {
  const float nan = std::numeric_limits<float>::quiet_NaN();
  const float inf = std::numeric_limits<float>::infinity();
  float w = -1.0f;
  float h = -1.0f;

  // Visual children defer measurement (`return false`).
  NvLeafMeasureInput with_children = base_input();
  with_children.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  EXPECT_TRUE(!nv::host::leaf_measure_fixed_box(with_children, 44.0f, 24.0f, w, h));
  EXPECT_TRUE(!nv::host::leaf_measure_clamped_box(with_children, 180.0f, 36.0f, 64.0f, w, h));

  // Fixed box subtracts padding + 2*border, clamps to 0, and honors known dimensions.
  NvLeafMeasureInput fixed = base_input();
  fixed.padding_x = 8.0f;
  fixed.padding_y = 4.0f;
  fixed.border_width = 2.0f;
  EXPECT_TRUE(nv::host::leaf_measure_fixed_box(fixed, 44.0f, 24.0f, w, h));
  EXPECT_NEAR(w, 32.0f);  // 44 - (8 + 4)
  EXPECT_NEAR(h, 16.0f);  // 24 - (4 + 4)

  // Negative/NaN padding, border, and known dimensions sanitize cleanly to 0.
  fixed.padding_x = nan;
  fixed.padding_y = -10.0f;
  fixed.border_width = inf;
  fixed.known_width = -5.0f;
  fixed.known_height = 50.0f;
  EXPECT_TRUE(nv::host::leaf_measure_fixed_box(fixed, 44.0f, 24.0f, w, h));
  EXPECT_NEAR(w, 0.0f);
  EXPECT_NEAR(h, 50.0f);

  // Clamped box across MaxContent / Definite / MinContent + negative/NaN avail_width.
  NvLeafMeasureInput clamped = base_input();
  clamped.padding_x = 10.0f;
  clamped.border_width = 1.0f;  // inset_x = 12
  clamped.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  EXPECT_TRUE(nv::host::leaf_measure_clamped_box(clamped, 180.0f, 36.0f, 64.0f, w, h));
  EXPECT_NEAR(w, 168.0f);  // 180 - 12
  EXPECT_NEAR(h, 34.0f);   // 36 - 2

  clamped.avail_width_kind = NV_AVAIL_SPACE_DEFINITE;
  clamped.avail_width = 100.0f;
  EXPECT_TRUE(nv::host::leaf_measure_clamped_box(clamped, 180.0f, 36.0f, 64.0f, w, h));
  EXPECT_NEAR(w, 100.0f);

  clamped.avail_width = nan;
  EXPECT_TRUE(nv::host::leaf_measure_clamped_box(clamped, 180.0f, 36.0f, 64.0f, w, h));
  EXPECT_NEAR(w, 0.0f);

  clamped.avail_width_kind = NV_AVAIL_SPACE_MIN_CONTENT;
  EXPECT_TRUE(nv::host::leaf_measure_clamped_box(clamped, 180.0f, 36.0f, 64.0f, w, h));
  EXPECT_NEAR(w, 52.0f);  // 64 - 12
}

struct MockMeasureCtx {
  int calls = 0;
  float return_w = 0.0f;
  float return_h = 0.0f;
  float last_font_size = 0.0f;
  uint16_t last_weight = 0u;
  size_t last_len = 0u;
};

void mock_measure_text(void* ctx, NvStrSlice text, float font_size, uint16_t font_weight,
                       float /*max_width*/, float* out_w, float* out_h) {
  auto* m = static_cast<MockMeasureCtx*>(ctx);
  ++m->calls;
  m->last_font_size = font_size;
  m->last_weight = font_weight;
  m->last_len = text.len;
  *out_w = m->return_w;
  *out_h = m->return_h;
}

void test_leaf_measure_text_helper() {
  NvLeafMeasureInput in = base_input();
  float w = 99.0f;
  float h = 99.0f;

  // Null callback resets outputs to 0.
  nv::host::leaf_measure_text(in, "abc", 14.0f, 400u, 200.0f, w, h);
  EXPECT_NEAR(w, 0.0f);
  EXPECT_NEAR(h, 0.0f);

  MockMeasureCtx ctx{};
  ctx.return_w = 42.5f;
  ctx.return_h = 18.0f;
  in.measure_text = &mock_measure_text;
  in.measure_text_ctx = &ctx;

  // Empty text skips callback and returns 0.
  nv::host::leaf_measure_text(in, "", 14.0f, 400u, 200.0f, w, h);
  EXPECT_TRUE(ctx.calls == 0);
  EXPECT_NEAR(w, 0.0f);
  EXPECT_NEAR(h, 0.0f);

  // Normal measurement forwards arguments and returns dimensions.
  nv::host::leaf_measure_text(in, "Submit", 15.0f, 600u, 200.0f, w, h);
  EXPECT_TRUE(ctx.calls == 1);
  EXPECT_TRUE(ctx.last_len == 6u);
  EXPECT_NEAR(ctx.last_font_size, 15.0f);
  EXPECT_TRUE(ctx.last_weight == 600u);
  EXPECT_NEAR(w, 42.5f);
  EXPECT_NEAR(h, 18.0f);

  // Non-finite/negative callback results sanitize to 0.
  ctx.return_w = -3.0f;
  ctx.return_h = std::numeric_limits<float>::quiet_NaN();
  nv::host::leaf_measure_text(in, "Bad", 14.0f, 400u, 200.0f, w, h);
  EXPECT_NEAR(w, 0.0f);
  EXPECT_NEAR(h, 0.0f);
}

}  // namespace

int main() {
  test_row_bits_and_str_bounds();
  test_fixed_box_and_clamped_box_modes();
  test_leaf_measure_text_helper();
  return g_failures == 0 ? EXIT_SUCCESS : EXIT_FAILURE;
}
