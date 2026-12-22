/* C11 suite: <nv/host/api.h>, <nv/host/xxh64.h>, <nv/host/utf8.h>, <nv/host/table_word.h>, and
 * the generated <nv/generated/nv_abi.generated.h> / <nv/generated/nv_tables.generated.h>
 * (compiled strictly: -Wall -Wextra -Werror -pedantic). */
#include "nv/generated/nv_abi.generated.h"
#include "nv/generated/nv_tables.generated.h"
#include "nv/host/api.h"
#include "nv/host/linking_queue_abi.h"
#include "nv/host/table_word.h"
#include "nv/host/utf8.h"
#include "nv/host/window_manager_abi.h"
#include "nv/host/xxh64.h"
#include "vectors.h"

typedef struct LayoutProbe {
  uint32_t a;
  uint64_t b;
} LayoutProbe;

NV_STATIC_ASSERT(NV_OFFSETOF(LayoutProbe, b) == 8, "u64 field aligned to 8");
NV_STATIC_ASSERT(NV_ALIGNOF(NvKey64) == NV_ALIGNOF(uint64_t), "NvKey64 is one u64");
NV_STATIC_ASSERT(sizeof(NvFieldSpec) == 8, "NvFieldSpec packs into 8 bytes");
NV_STATIC_ASSERT(sizeof(NvEvent) == NV_EVENT_SIZE, "NvEvent is 64 bytes");
NV_STATIC_ASSERT(sizeof(NvFramePlane) == 12, "NvFramePlane is 12 bytes");
NV_STATIC_ASSERT(sizeof(NvVideoFrame) == 96 + 6 * sizeof(void*), "NvVideoFrame matches generated C ABI");

static void test_xxh64_vectors(void) {
  static uint8_t buf[NV_HASH_VECTOR_MAX_LEN];
  static const size_t steps[] = {1, 3, 7, 13, 24, 31, 32, 33, 64, 100};
  for (size_t v = 0; v < NV_HASH_VECTOR_COUNT; ++v) {
    const NvHashVector* hv = &NV_HASH_VECTORS[v];
    const size_t len = vector_bytes(hv, buf);
    CHECK(nv_xxh64(buf, len, hv->seed) == hv->expected);
    for (size_t s = 0; s < sizeof steps / sizeof steps[0]; ++s) {
      NvXxh64State st = nv_xxh64_init(hv->seed);
      for (size_t at = 0; at < len; at += steps[s]) {
        const size_t n = len - at < steps[s] ? len - at : steps[s];
        nv_xxh64_update(&st, buf + at, n);
      }
      CHECK(nv_xxh64_digest(&st) == hv->expected);
    }
  }
  /* NULL with zero length is the empty input. */
  CHECK(nv_xxh64(NULL, 0, 0) == UINT64_C(0xEF46DB3751D8E999));
  /* Digest does not consume the state. */
  NvXxh64State st = nv_xxh64_init(0);
  nv_xxh64_update(&st, (const uint8_t*)"ab", 2);
  CHECK(nv_xxh64_digest(&st) == nv_xxh64_digest(&st));
  nv_xxh64_update(&st, (const uint8_t*)"c", 1);
  CHECK(nv_xxh64_digest(&st) == UINT64_C(0x44BC2CF5AD770999));
}

static void test_key64(void) {
  NvKey64 k = {0};
  CHECK(nv_key64_of("nv.visual", 9, &k) == 1);
  CHECK(k.value == UINT64_C(0xB3745BAA3F92116C));
  /* A name that is not well-formed UTF-8 (lone surrogate / overlong) has no identity. */
  NvKey64 untouched = {UINT64_C(7)};
  CHECK(nv_key64_of("\xED\xA0\x80", 3, &untouched) == 0 && untouched.value == 7u);
  CHECK(nv_key64_of("\xC0\xAF", 2, &untouched) == 0 && untouched.value == 7u);
  /* NULL handling is total (UBSan): empty NULL name is the empty name; NULL with a length or NULL out is rejected. */
  NvKey64 empty = {0};
  CHECK(nv_key64_of(NULL, 0, &empty) == 1 && empty.value == UINT64_C(0xEF46DB3751D8E999));
  CHECK(nv_key64_of(NULL, 5, &untouched) == 0 && untouched.value == 7u);
  CHECK(nv_key64_of("a", 1, NULL) == 0);
  CHECK(nv_key64_lo(k) == UINT32_C(0x3F92116C));
  CHECK(nv_key64_hi(k) == UINT32_C(0xB3745BAA));
  CHECK(nv_key64_eq(nv_key64_from_halves(nv_key64_lo(k), nv_key64_hi(k)), k));
  CHECK(nv_key64_from_halves(UINT32_MAX, UINT32_MAX).value == UINT64_MAX);
}

static void test_le_loaders(void) {
  uint8_t b[9] = {0};
  nv_store_u64_le(b + 1, UINT64_C(0x0102030405060708)); /* unaligned on purpose */
  CHECK(b[1] == 0x08 && b[8] == 0x01);
  CHECK(nv_load_u64_le(b + 1) == UINT64_C(0x0102030405060708));
  CHECK(nv_load_u32_le(b + 1) == UINT32_C(0x05060708));
  CHECK(nv_load_u16_le(b + 1) == 0x0708);
  nv_store_u32_le(b, UINT32_C(0xFFFFFFFF));
  CHECK(nv_load_u32_le(b) == UINT32_MAX);
  nv_store_u16_le(b, 0xBEEF);
  CHECK(b[0] == 0xEF && b[1] == 0xBE);
}

static void test_bits(void) {
  CHECK(nv_bits_extract(UINT32_C(0xABCD1234), 0, 32) == UINT32_C(0xABCD1234));
  CHECK(nv_bits_extract(UINT32_C(0xABCD1234), 8, 8) == 0x12u);
  CHECK(nv_bits_extract(UINT32_C(0x80000000), 31, 1) == 1u);
  CHECK(nv_bits_sign_extend(0x7u, 3) == -1);
  CHECK(nv_bits_sign_extend(0x3u, 3) == 3);
  CHECK(nv_bits_sign_extend(0x4u, 3) == -4);
  CHECK(nv_bits_sign_extend(UINT32_C(0x80000000), 32) == INT32_MIN);
  CHECK(nv_bits_sign_extend(UINT32_C(0xFFFFFFFF), 32) == -1);
  CHECK(nv_bits_sign_extend(UINT32_C(0x7FFFFFFF), 32) == INT32_MAX);
  CHECK(nv_bits_sign_extend(1u, 1) == -1);
  /* Invalid ranges are total (0), never a UB shift (the suite runs under UBSan). */
  CHECK(nv_bits_extract(UINT32_MAX, 0, 0) == 0u);
  CHECK(nv_bits_extract(UINT32_MAX, 0, 33) == 0u);
  CHECK(nv_bits_extract(UINT32_MAX, 32, 1) == 0u);
  CHECK(nv_bits_extract(UINT32_MAX, 31, 2) == 0u);
  CHECK(nv_bits_extract(UINT32_MAX, UINT32_MAX, 2) == 0u);
  CHECK(nv_bits_sign_extend(1u, 0) == 0);
  CHECK(nv_bits_sign_extend(1u, 40) == 0);
}

static void test_table_word(void) {
  const NvFieldSpec opacity = {2, 8, 8, NV_FIELD_U32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec delta = {0, 4, 4, NV_FIELD_I32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec label = {3, 0, 32, NV_FIELD_STR, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec big_u64 = {1, 0, 32, NV_FIELD_U64, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec grid_col = {0, 0, 16, NV_FIELD_GRID_LINE, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  CHECK(nv_field_bits(UINT32_C(0x0000AB00), opacity) == 0xABu);
  CHECK(nv_field_i32(UINT32_C(0x000000F0), delta) == -1);
  CHECK(nv_field_fits(opacity, 3));
  CHECK(!nv_field_fits(opacity, 2));
  CHECK(nv_field_fits(label, 5));
  CHECK(!nv_field_fits(label, 4)); /* second string word missing */
  CHECK(nv_field_fits(big_u64, 3) && !nv_field_fits(big_u64, 2));
  CHECK(nv_field_fits(grid_col, 1));
  const NvFieldSpec too_wide = {0, 24, 16, NV_FIELD_U32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  CHECK(!nv_field_fits(too_wide, 1));
  const NvFieldSpec zero_bits = {0, 0, 0, NV_FIELD_U32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  CHECK(!nv_field_fits(zero_bits, 1));
  const NvFieldSpec past_row = {32, 0, 32, NV_FIELD_U32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec str_past_row = {31, 0, 32, NV_FIELD_STR, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec u64_past_row = {31, 0, 32, NV_FIELD_U64, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec bad_kind = {0, 0, 32, 14, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec bad_opt = {0, 0, 32, NV_FIELD_U32, 6, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec bad_wide = {0, 0, 1, NV_FIELD_F32, NV_OPT_WIDE_BIT, 0, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec bad_tag_xor = {0, 0, 32, NV_FIELD_U32, NV_OPT_TAG_XOR, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  CHECK(!nv_field_valid(past_row) && !nv_field_valid(str_past_row) && !nv_field_valid(u64_past_row));
  CHECK(!nv_field_valid(bad_kind) && !nv_field_valid(bad_opt) && !nv_field_valid(bad_wide) && !nv_field_valid(bad_tag_xor));
  CHECK(nv_field_valid(label) && nv_field_valid(opacity) && nv_field_valid(big_u64) && nv_field_valid(grid_col));
  CHECK(nv_field_i32(UINT32_MAX, zero_bits) == 0);

  /* Optional encodings (all 6) + explicit bit + EventSet word + 64-bit read. */
  const uint32_t u64_row[3] = {0x00000005u, UINT32_C(0x89ABCDEF), UINT32_C(0x01234567)};
  CHECK(nv_field_u64(u64_row, 3, big_u64) == UINT64_C(0x0123456789ABCDEF));
  CHECK(nv_field_u64(u64_row, 2, big_u64) == 0u);
  CHECK(nv_row_events(u64_row, 3, 0) == 5u && nv_row_events(u64_row, 3, NV_NO_EVENTS_WORD) == 0u);
  const NvFieldSpec inh_set = {1, 0, 32, NV_FIELD_U32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, 2, 1};
  const NvFieldSpec inh_unset = {1, 0, 32, NV_FIELD_U32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, 1, 1};
  CHECK(nv_field_explicit(u64_row, 3, inh_set) == 1 && nv_field_explicit(u64_row, 3, inh_unset) == 0);
  CHECK(nv_field_explicit(u64_row, 3, opacity) == 1);

  /* ZeroNiche, Bit0Present (unsigned + signed), PlusOne, TagXor (Length + GridLine), WideBit. */
  const NvFieldSpec opt_zn = {0, 0, 16, NV_FIELD_U32, NV_OPT_ZERO_NICHE, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec opt_b0_i = {0, 1, 17, NV_FIELD_I32, NV_OPT_BIT0_PRESENT, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec opt_p1 = {0, 0, 6, NV_FIELD_ENUM, NV_OPT_PLUS_ONE, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec opt_len = {0, 0, 32, NV_FIELD_LENGTH, NV_OPT_TAG_XOR, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec opt_gl = {0, 0, 16, NV_FIELD_GRID_LINE, NV_OPT_TAG_XOR, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0};
  const NvFieldSpec opt_wb = {0, 3, 1, NV_FIELD_F32, NV_OPT_WIDE_BIT, 1, NV_NO_EXPLICIT_BIT, 0};
  uint32_t out_u = 0u, wb = 0u, vw = 0u;
  int32_t out_i = 0;
  const uint32_t zero_row[2] = {0u, 0u};
  CHECK(!nv_field_opt_bits(zero_row, 2, opt_zn, &out_u) && !nv_field_opt_i32(zero_row, 2, opt_b0_i, &out_i));
  CHECK(!nv_field_opt_bits(zero_row, 2, opt_p1, &out_u) && !nv_field_opt_bits(zero_row, 2, opt_len, &out_u));
  CHECK(!nv_field_opt_bits(zero_row, 2, opt_gl, &out_u) && !nv_field_opt_bits(zero_row, 2, opt_wb, &out_u));
  CHECK(nv_field_opt_encode(opt_b0_i, 1, (uint32_t)(-5), &wb, &vw));
  const uint32_t b0_row[1] = {wb << 1u};
  CHECK(nv_field_opt_i32(b0_row, 1, opt_b0_i, &out_i) && out_i == -5);
  CHECK(nv_field_opt_encode(opt_p1, 1, 0u, &wb, &vw) && wb == 1u);
  const uint32_t p1_row[1] = {wb};
  CHECK(nv_field_opt_bits(p1_row, 1, opt_p1, &out_u) && out_u == 0u);
  CHECK(nv_field_opt_encode(opt_len, 1, NV_LENGTH_AUTO, &wb, &vw));
  const uint32_t len_row[1] = {wb};
  CHECK(nv_field_opt_bits(len_row, 1, opt_len, &out_u) && nv_length_unit(out_u) == NV_LENGTH_AUTO);
  const NvGridLine gl_in = {NV_GRID_LINE_LINE, -7, 0u};
  CHECK(nv_field_opt_encode(opt_gl, 1, nv_grid_line_encode(gl_in), &wb, &vw));
  const uint32_t gl_row[1] = {wb};
  CHECK(nv_field_opt_bits(gl_row, 1, opt_gl, &out_u));
  const NvGridLine gl_out = nv_grid_line_decode(out_u);
  CHECK(gl_out.kind == NV_GRID_LINE_LINE && gl_out.line == -7);
  /* GridLine saturation & Span round-trip. */
  const NvGridLine gl_hi = {NV_GRID_LINE_LINE, 30000, 0u};
  const NvGridLine gl_lo = {NV_GRID_LINE_LINE, -30000, 0u};
  const NvGridLine gl_sp = {NV_GRID_LINE_SPAN, 0, 20000u};
  CHECK(nv_grid_line_decode(nv_grid_line_encode(gl_hi)).line == NV_GRID_LINE_MAX_LINE);
  CHECK(nv_grid_line_decode(nv_grid_line_encode(gl_lo)).line == NV_GRID_LINE_MIN_LINE);
  CHECK(nv_grid_line_decode(nv_grid_line_encode(gl_sp)).span == NV_GRID_LINE_MAX_SPAN);
  CHECK(nv_grid_line_decode(0xC123u).kind == NV_GRID_LINE_AUTO); /* tag 11 normalizes to Auto */
  CHECK(nv_field_opt_encode(opt_wb, 1, UINT32_C(0x3F800000), &wb, &vw) && wb == 1u && vw == UINT32_C(0x3F800000));
  const uint32_t wb_row[2] = {wb << 3u, vw};
  CHECK(nv_field_opt_bits(wb_row, 2, opt_wb, &out_u) && out_u == UINT32_C(0x3F800000));

  /* Length: 1.0f points, 50 % percent, auto, and the unused tag `11`. */
  CHECK(nv_length_unit(UINT32_C(0x3F800000)) == NV_LENGTH_POINTS);
  CHECK(nv_length_value_bits(UINT32_C(0x3F800000)) == UINT32_C(0x3F800000));
  CHECK(nv_length_unit(UINT32_C(0x42480001)) == NV_LENGTH_PERCENT);
  CHECK(nv_length_value_bits(UINT32_C(0x42480001)) == UINT32_C(0x42480000));
  CHECK(nv_length_unit(2u) == NV_LENGTH_AUTO);
  CHECK(nv_length_value_bits(2u) == 0u);
  CHECK(nv_length_unit(UINT32_C(0x3F800003)) == NV_LENGTH_AUTO);
  CHECK(nv_length_value_bits(UINT32_C(0x3F800003)) == 0u);
  CHECK(nv_length_unit(UINT32_C(0x42480006)) == NV_LENGTH_CQW);
  CHECK(nv_length_value_bits(UINT32_C(0x42480006)) == UINT32_C(0x42480000));
  CHECK(nv_length_unit(UINT32_C(0x41C8000A)) == NV_LENGTH_CQH);
  CHECK(nv_length_value_bits(UINT32_C(0x41C8000A)) == UINT32_C(0x41C80000));
  CHECK(nv_length_unit(UINT32_C(0x4120000E)) == NV_LENGTH_CQI);
  CHECK(nv_length_value_bits(UINT32_C(0x4120000E)) == UINT32_C(0x41200000));
  CHECK(nv_length_unit(UINT32_C(0x42960012)) == NV_LENGTH_CQB);
  CHECK(nv_length_value_bits(UINT32_C(0x42960012)) == UINT32_C(0x42960000));
  CHECK(nv_length_unit(UINT32_C(0x42480016)) == NV_LENGTH_VW);
  CHECK(nv_length_value_bits(UINT32_C(0x42480016)) == UINT32_C(0x42480000));
  CHECK(nv_length_unit(UINT32_C(0x42C8001E)) == NV_LENGTH_DVH);
  CHECK(nv_length_value_bits(UINT32_C(0x42C8001E)) == UINT32_C(0x42C80000));
  CHECK(nv_length_unit(UINT32_C(0x00000032)) == NV_LENGTH_MIN_CONTENT);
  CHECK(nv_length_value_bits(UINT32_C(0x00000032)) == 0u);
  CHECK(nv_length_unit(UINT32_C(0x00000036)) == NV_LENGTH_MAX_CONTENT);
  CHECK(nv_length_unit(UINT32_C(0x43A0003A)) == NV_LENGTH_FIT_CONTENT);
  CHECK(nv_length_value_bits(UINT32_C(0x43A0003A)) == UINT32_C(0x43A00000));
  CHECK(nv_length_unit(UINT32_C(0x0003003E)) == NV_LENGTH_CALC);
  CHECK(nv_length_value_bits(UINT32_C(0x0003003E)) == 0u);
  CHECK(nv_color_channel(UINT32_C(0x80402010), 0) == 0x10);
  CHECK(nv_color_channel(UINT32_C(0x80402010), 3) == 0x80);
  CHECK(nv_color_channel(UINT32_C(0x80402010), 4) == 0); /* no shift by 32 (UBSan) */
  CHECK(nv_color_channel(UINT32_C(0x80402010), 99) == 0);
  CHECK(nv_color_channel(UINT32_C(0x80402010), UINT32_MAX) == 0);
}

static void test_utf8(void) {
  const uint8_t ok_ascii[] = "plain";
  const uint8_t ok_multi[] = {0xC3, 0xA9, 0xE2, 0x80, 0x94, 0xF0, 0x9F, 0x9A, 0x80, 0xF4, 0x8F, 0xBF, 0xBF};
  const uint8_t overlong2[] = {0xC0, 0xAF};
  const uint8_t overlong3[] = {0xE0, 0x80, 0xAF};
  const uint8_t overlong4[] = {0xF0, 0x80, 0x80, 0xAF};
  const uint8_t surrogate[] = {0xED, 0xA0, 0x80};
  const uint8_t too_big[] = {0xF4, 0x90, 0x80, 0x80};
  const uint8_t truncated[] = {0xE2, 0x80};
  const uint8_t bad_cont[] = {0xE2, 0x28, 0xA1};
  const uint8_t stray_cont[] = {0x80};
  const uint8_t f5[] = {0xF5, 0x80, 0x80, 0x80};
  CHECK(nv_utf8_valid(ok_ascii, 5));
  CHECK(nv_utf8_valid(ok_multi, sizeof ok_multi));
  CHECK(nv_utf8_valid(NULL, 0));
  CHECK(!nv_utf8_valid(NULL, 5)); /* never dereferences NULL */
  CHECK(!nv_utf8_valid(overlong2, sizeof overlong2));
  CHECK(!nv_utf8_valid(overlong3, sizeof overlong3));
  CHECK(!nv_utf8_valid(overlong4, sizeof overlong4));
  CHECK(!nv_utf8_valid(surrogate, sizeof surrogate));
  CHECK(!nv_utf8_valid(too_big, sizeof too_big));
  CHECK(!nv_utf8_valid(truncated, sizeof truncated));
  CHECK(!nv_utf8_valid(bad_cont, sizeof bad_cont));
  CHECK(!nv_utf8_valid(stray_cont, sizeof stray_cont));
  CHECK(!nv_utf8_valid(f5, sizeof f5));
}

int main(void) {
  test_xxh64_vectors();
  test_key64();
  test_le_loaders();
  test_bits();
  test_table_word();
  test_utf8();
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_c11_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_c11_test: ok (%u vectors)\n", (unsigned)NV_HASH_VECTOR_COUNT);
  return 0;
}
