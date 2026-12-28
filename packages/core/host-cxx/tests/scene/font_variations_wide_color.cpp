#include <nv/host/detail/background_fill.hpp>
#include <nv/host/core_resources.hpp>
#include <nv/host/font_settings.hpp>
#include <nv/host/text_style.hpp>

#include <bit>
#include <cmath>
#include <cstdio>
#include <limits>
#include <vector>

#include "../check.h"
#include "../scene_fixture.hpp"

namespace {

using namespace nv::host;

void put_u32(std::vector<uint8_t>& out, uint32_t w) {
  for (uint32_t s = 0u; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(w >> s));
}

void test_font_variations() {
  const auto wght = FontSetting::pack_tag("wght");
  const auto opsz = FontSetting::pack_tag("opsz");
  const auto slnt = FontSetting::pack_tag("slnt");
  CHECK(wght.has_value() && *wght == 0x77676874u);
  CHECK(opsz.has_value() && *opsz == 0x6F70737Au);
  CHECK(slnt.has_value() && *slnt == 0x736C6E74u);
  CHECK(!FontSetting::pack_tag("wgt").has_value());
  CHECK(!FontSetting::pack_tag("wght!").has_value());
  CHECK(!FontSetting::is_valid_tag(0x1F616263u));
  CHECK(!FontSetting::is_valid_tag(0x7F616263u));

  // DirectWrite little-endian FourCC order: 'wght' -> b0='w' in low byte.
  const FontSetting wght_axis{*wght, 650.0f};
  CHECK(wght_axis.tag_le_u32() == 0x74686777u);

  // Canonicalization: unsorted input, duplicate tag keeps last value, -0.0 -> +0.0, NaN skipped.
  const FontSetting input[] = {
      {*wght, 400.0f},
      {*opsz, 24.0f},
      {*wght, 650.0f},
      {*slnt, -0.0f},
      {0x77647468u /* wdth */, std::numeric_limits<float>::quiet_NaN()},
  };
  const std::vector<uint8_t> enc = encode_font_settings(input);
  const auto dec = decode_font_settings(enc);
  CHECK(dec.has_value() && dec->size() == 3u);
  if (dec && dec->size() == 3u) {
    CHECK((*dec)[0].tag_be_u32 == *opsz && (*dec)[0].value == 24.0f);
    CHECK((*dec)[1].tag_be_u32 == *slnt && std::bit_cast<uint32_t>((*dec)[1].value) == 0u);
    CHECK((*dec)[2].tag_be_u32 == *wght && (*dec)[2].value == 650.0f);
    CHECK(format_font_settings_css(*dec) == "\"opsz\" 24, \"slnt\" 0, \"wght\" 650");
    CHECK(format_font_variations_pango(*dec) == "opsz=24,slnt=0,wght=650");
  }

  // Empty list -> valid 4-byte payload, CSS "normal", Pango "".
  const std::vector<uint8_t> empty_enc = encode_font_settings({});
  CHECK(empty_enc.size() == 4u);
  const auto empty_dec = decode_font_settings(empty_enc);
  CHECK(empty_dec.has_value() && empty_dec->empty());
  CHECK(format_font_settings_css({}) == "normal");
  CHECK(format_font_variations_pango({}).empty());

  // CSS Syntax Level 3 escaping for `"` and `\`.
  const auto tricky = FontSetting::pack_tag("a\"\\z");
  CHECK(tricky.has_value());
  const FontSetting tricky_axis{*tricky, 1.0f};
  CHECK(format_font_settings_css(std::span<const FontSetting>(&tricky_axis, 1u)) == "\"a\\\"\\\\z\" 1");

  // Pango formatter skips tags containing `,` or BOTH `'` and `"` instead of corrupting them (#15).
  const auto both_q = FontSetting::pack_tag("a'\"b");
  const auto single_q = FontSetting::pack_tag("a'bc");
  const auto double_q = FontSetting::pack_tag("a\"bc");
  const auto comma_t = FontSetting::pack_tag("a,bc");
  CHECK(both_q && single_q && double_q && comma_t);
  const FontSetting pango_axes[] = {
      {*both_q, 1.0f}, {*comma_t, 2.0f}, {*single_q, 3.0f}, {*double_q, 4.0f}};
  CHECK(format_font_variations_pango(pango_axes) == "\"a'bc\"=3,'a\"bc'=4");

  // Per-run paragraph settings resolution: axes and features share one pool.
  const auto tnum = FontSetting::pack_tag("tnum");
  const auto ss01 = FontSetting::pack_tag("ss01");
  CHECK(tnum && ss01);
  const std::vector<uint8_t> fv_a = encode_font_settings(std::array{FontSetting{*wght, 300.0f}});
  const std::vector<uint8_t> fv_b = encode_font_settings(std::array{FontSetting{*wght, 800.0f}, FontSetting{*opsz, 24.0f}});
  const std::vector<uint8_t> ff_a = encode_font_settings(std::array{FontSetting{*tnum, 1.0f}, FontSetting{*ss01, 1.0f}});
  const std::vector<uint8_t> fam_a = *encode_text_res("JetBrains Mono, monospace");
  NvTextRun runs[3]{};
  runs[0].font_variations = 10u;
  runs[0].font_features = 30u;
  runs[0].font_family = 40u;
  runs[1].font_variations = 20u;
  runs[2].font_variations = 0u;  // explicit reset
  runs[2].font_features = 30u;
  NvTextParagraphView para{};
  para.runs = runs;
  para.run_count = 3u;
  const auto resolved = resolve_paragraph_font_settings(para, [&](uint32_t id, Key64 kind) -> std::span<const uint8_t> {
    if (id == 10u && kind == kFontVariationsKind) return fv_a;
    if (id == 20u && kind == kFontVariationsKind) return fv_b;
    if (id == 30u && kind == kFontFeaturesKind) return ff_a;
    if (id == 40u && kind == kTextResKind) return fam_a;
    return {};
  });
  CHECK(resolved.settings.size() == 7u);
  CHECK(run_font_family_view(resolved.view, resolved.view.runs[0]) == "JetBrains Mono, monospace");
  CHECK(run_font_family_view(resolved.view, resolved.view.runs[1]).empty());
  {
    // Regression: short SSO-sized family names ("Menlo") must survive move-construction and
    // move-assignment with `view.font_families_slab.ptr == families.data()` (no SSO dangling ptr).
    const std::vector<uint8_t> short_fam = *encode_text_res("Menlo");
    NvTextRun short_run{};
    short_run.font_family = 41u;
    NvTextParagraphView short_para{};
    short_para.runs = &short_run;
    short_para.run_count = 1u;
    auto make_short = [&] {
      return resolve_paragraph_font_settings(short_para, [&](uint32_t id, Key64 kind) -> std::span<const uint8_t> {
        return (id == 41u && kind == kTextResKind) ? std::span<const uint8_t>(short_fam) : std::span<const uint8_t>{};
      });
    };
    auto src = make_short();
    auto moved_ctor = std::move(src);
    CHECK(moved_ctor.view.font_families_slab.ptr == moved_ctor.families.data());
    CHECK(run_font_family_view(moved_ctor.view, moved_ctor.view.runs[0]) == "Menlo");
    ResolvedParagraphFontSettings moved_assign;
    moved_assign = std::move(moved_ctor);
    CHECK(moved_assign.view.font_families_slab.ptr == moved_assign.families.data());
    CHECK(run_font_family_view(moved_assign.view, moved_assign.view.runs[0]) == "Menlo");
  }
  const auto r0 = run_variations(resolved.view, resolved.view.runs[0]);
  const auto r1 = run_variations(resolved.view, resolved.view.runs[1]);
  const auto r2 = run_variations(resolved.view, resolved.view.runs[2]);
  CHECK(r0.size() == 1u && r0[0].tag_be_u32 == *wght && r0[0].value == 300.0f);
  CHECK(r1.size() == 2u && r1[0].tag_be_u32 == *opsz && r1[1].tag_be_u32 == *wght && r1[1].value == 800.0f);
  CHECK(r2.empty());
  const auto f0 = run_features(resolved.view, resolved.view.runs[0]);
  CHECK(f0.size() == 2u && f0[0].tag_be_u32 == *ss01 && f0[1].tag_be_u32 == *tnum);
  CHECK(run_features(resolved.view, resolved.view.runs[1]).empty());
  CHECK(run_features(resolved.view, resolved.view.runs[2]).size() == 2u);
  CHECK(format_font_settings_css(f0) == "\"ss01\" 1, \"tnum\" 1");

  // Feature payloads must be integral and in 0..=65535; axis payloads need not be.
  const std::vector<uint8_t> frac = encode_font_settings(std::array{FontSetting{*tnum, 1.5f}});
  CHECK(decode_font_settings(frac).has_value());
  CHECK(!decode_font_settings(frac, true).has_value());
  CHECK(!decode_font_settings(encode_font_settings(std::array{FontSetting{*tnum, -1.0f}}), true).has_value());
  CHECK(!decode_font_settings(encode_font_settings(std::array{FontSetting{*tnum, 65536.0f}}), true).has_value());
  CHECK(decode_font_settings(encode_font_settings(std::array{FontSetting{*tnum, 65535.0f}}), true).has_value());

  // A single run differing from the node style only by core-resolved script metrics or
  // features must paint its run.
  TextStyle style{};
  NvTextRun plain{};
  plain.font_size = style.font_size;
  plain.color = style.color;
  NvTextParagraphView single{};
  single.runs = &plain;
  single.run_count = 1u;
  CHECK(!paragraph_needs_runs(single, style));
  plain.baseline_shift = 4.8f;
  CHECK(paragraph_needs_runs(single, style));
  plain.baseline_shift = 0.0f;
  plain.font_features = 7u;
  CHECK(paragraph_needs_runs(single, style));
  style.font_features = 7u;
  CHECK(!paragraph_needs_runs(single, style));
  plain.font_size = 9.6f;
  CHECK(paragraph_needs_runs(single, style));
  plain.font_size = style.font_size;
  // A list marker: one run in the `::marker` color, the node in the inherited text color.
  plain.color = 0xFFE0A30Du;
  CHECK(paragraph_needs_runs(single, style));
  plain.color = style.color;
  // A single inline widget placeholder run must always route through run-based layout/paint.
  plain.run_flags = kTextRunFlagPlaceholder;
  CHECK(paragraph_needs_runs(single, style));
  plain.run_flags = 0u;

  // Cap at 32 unique axes.
  std::vector<FontSetting> many;
  for (uint32_t i = 0u; i < 35u; ++i) {
    const uint32_t tag = (uint32_t{'a'} << 24u) | (uint32_t{'a'} << 16u) |
                         ((uint32_t{'a'} + (i / 26u)) << 8u) | (uint32_t{'a'} + (i % 26u));
    many.push_back(FontSetting{tag, static_cast<float>(i)});
  }
  const auto many_dec = decode_font_settings(encode_font_settings(many));
  CHECK(many_dec.has_value() && many_dec->size() == kMaxFontSettings);

  // Reject malformed payloads: empty, unaligned, truncated, count > 32, -0.0, NaN, Inf, dup, unsorted, non-ASCII.
  CHECK(!decode_font_settings({}).has_value());
  const uint8_t unaligned[] = {0u, 0u, 0u};
  CHECK(!decode_font_settings(unaligned).has_value());
  for (size_t cut = 0u; cut < enc.size(); ++cut) {
    if (cut == 4u) continue;  // 4-byte payload would have count=3 != 0
    CHECK(!decode_font_settings(std::span<const uint8_t>(enc.data(), cut)).has_value());
  }
  std::vector<uint8_t> neg_zero;
  put_u32(neg_zero, 1u);
  put_u32(neg_zero, *slnt);
  put_u32(neg_zero, 0x80000000u);
  CHECK(!decode_font_settings(neg_zero).has_value());

  std::vector<uint8_t> dup;
  put_u32(dup, 2u);
  put_u32(dup, *wght);
  put_u32(dup, std::bit_cast<uint32_t>(400.0f));
  put_u32(dup, *wght);
  put_u32(dup, std::bit_cast<uint32_t>(700.0f));
  CHECK(!decode_font_settings(dup).has_value());

  std::vector<uint8_t> unsorted;
  put_u32(unsorted, 2u);
  put_u32(unsorted, *wght);
  put_u32(unsorted, std::bit_cast<uint32_t>(400.0f));
  put_u32(unsorted, *opsz);
  put_u32(unsorted, std::bit_cast<uint32_t>(16.0f));
  CHECK(!decode_font_settings(unsorted).has_value());

  std::vector<uint8_t> non_ascii;
  put_u32(non_ascii, 1u);
  put_u32(non_ascii, 0x00616263u);
  put_u32(non_ascii, std::bit_cast<uint32_t>(1.0f));
  CHECK(!decode_font_settings(non_ascii).has_value());

  std::vector<uint8_t> nan_val;
  put_u32(nan_val, 1u);
  put_u32(nan_val, *wght);
  put_u32(nan_val, std::bit_cast<uint32_t>(std::numeric_limits<float>::quiet_NaN()));
  CHECK(!decode_font_settings(nan_val).has_value());

  std::vector<uint8_t> over_max;
  put_u32(over_max, 33u);
  for (uint32_t i = 0u; i < 33u; ++i) {
    put_u32(over_max, 0x61616161u + i);
    put_u32(over_max, 0u);
  }
  CHECK(!decode_font_settings(over_max).has_value());
}

void test_wide_solid_background_fill() {
  // Tag 0 Solid round-trip.
  const auto solid_dec = decode_background_fill(encode_solid_fill(0xFF112233u));
  CHECK(solid_dec.has_value() && solid_dec->kind == BackgroundFill::Kind::Solid &&
        solid_dec->solid_rgba == 0xFF112233u);

  // Tag 3 WideSolid round-trip across all 5 color spaces including HDR > 1.0.
  const WideColor p3{1.0f, 0.25f, 0.0f, 0.8f, ColorSpace::DisplayP3};
  const std::vector<uint8_t> enc = encode_wide_solid_fill(p3);
  CHECK(enc.size() == 24u);
  const auto dec = decode_background_fill(enc);
  CHECK(dec.has_value() && dec->kind == BackgroundFill::Kind::WideSolid && dec->wide_solid == p3);

  const WideColor hdr{2.5f, 1.5f, 0.5f, 1.0f, ColorSpace::LinearSrgb};
  const auto dec_hdr = decode_background_fill(encode_wide_solid_fill(hdr));
  CHECK(dec_hdr.has_value() && dec_hdr->wide_solid == hdr);

  // Tag 4 Conic round-trip and strict ingress validation.
  const BackgroundFill::GradientStop cstops[2] = {{0.0f, 0xFF0000FFu}, {1.0f, 0xFFFF0000u}};
  const std::vector<uint8_t> conic_enc = encode_conic_fill(0.25f, 0.75f, 1.5707963f, cstops);
  const auto conic_dec = decode_background_fill(conic_enc);
  CHECK(conic_dec.has_value() && conic_dec->kind == BackgroundFill::Kind::Conic &&
        std::fabs(conic_dec->center_x - 0.25f) < 1e-5f && std::fabs(conic_dec->center_y - 0.75f) < 1e-5f &&
        conic_dec->stops.size() == 2u);
  const BackgroundFill::GradientStop one_stop[1] = {{0.0f, 0xFFFFFFFFu}};
  CHECK(!decode_background_fill(encode_conic_fill(0.5f, 0.5f, 0.0f, one_stop)).has_value());
  const BackgroundFill::GradientStop unsorted[2] = {{0.8f, 0xFF0000FFu}, {0.2f, 0xFFFF0000u}};
  CHECK(!decode_background_fill(encode_conic_fill(0.5f, 0.5f, 0.0f, unsorted)).has_value());
  const BackgroundFill::GradientStop oor[2] = {{0.0f, 0xFF0000FFu}, {1.2f, 0xFFFF0000u}};
  CHECK(!decode_background_fill(encode_conic_fill(0.5f, 0.5f, 0.0f, oor)).has_value());

  // Canonicalization of -0.0 on encode; strict rejection on raw wire decode.
  const auto canon_dec = decode_background_fill(encode_wide_solid_fill(WideColor{-0.0f, 0.0f, 0.0f, 1.0f, ColorSpace::Srgb}));
  CHECK(canon_dec.has_value() && std::bit_cast<uint32_t>(canon_dec->wide_solid.r) == 0u);

  std::vector<uint8_t> neg_zero = enc;
  neg_zero[8] = 0u; neg_zero[9] = 0u; neg_zero[10] = 0u; neg_zero[11] = 0x80u;
  CHECK(!decode_background_fill(neg_zero).has_value());

  std::vector<uint8_t> bad_space = enc;
  bad_space[4] = 5u;
  CHECK(!decode_background_fill(bad_space).has_value());

  std::vector<uint8_t> bad_alpha;
  put_u32(bad_alpha, 3u);
  put_u32(bad_alpha, 1u);
  put_u32(bad_alpha, std::bit_cast<uint32_t>(1.0f));
  put_u32(bad_alpha, 0u);
  put_u32(bad_alpha, 0u);
  put_u32(bad_alpha, std::bit_cast<uint32_t>(1.2f));
  CHECK(!decode_background_fill(bad_alpha).has_value());

  std::vector<uint8_t> bad_nan = enc;
  const uint32_t nan_bits = std::bit_cast<uint32_t>(std::numeric_limits<float>::quiet_NaN());
  for (size_t k = 0u; k < 4u; ++k) bad_nan[8u + k] = static_cast<uint8_t>(nan_bits >> (k * 8u));
  CHECK(!decode_background_fill(bad_nan).has_value());

  CHECK(!decode_background_fill(std::span<const uint8_t>(enc.data(), 20u)).has_value());

  // Color space conversion round-trip + Display P3 red -> LinearSrgb out-of-gamut preservation + OKLab gamut mapping.
  const WideColor srgb{220.0f / 255.0f, 60.0f / 255.0f, 40.0f / 255.0f, 1.0f, ColorSpace::Srgb};
  const WideColor back = wide_color_to_space(wide_color_to_space(srgb, ColorSpace::DisplayP3), ColorSpace::Srgb);
  CHECK(std::fabs(back.r - srgb.r) < 1e-4f && std::fabs(back.g - srgb.g) < 1e-4f && std::fabs(back.b - srgb.b) < 1e-4f);

  const WideColor p3_red{1.0f, 0.0f, 0.0f, 1.0f, ColorSpace::DisplayP3};
  const WideColor lin = wide_color_to_linear_srgb(p3_red);
  CHECK(lin.r > 1.0f && lin.g < 0.0f && lin.space == ColorSpace::LinearSrgb);
  const uint32_t mapped = wide_color_to_srgb_gamut_mapped_rgba(p3_red);
  CHECK((mapped & 0xFFu) >= 230u && ((mapped >> 8u) & 0xFFu) < 80u && ((mapped >> 24u) & 0xFFu) == 255u);
  CHECK(wide_color_to_css_color4(p3_red) == "color(display-p3 1.00000 0.00000 0.00000)");
  CHECK(wide_color_to_css_color4(p3) == "color(display-p3 1.00000 0.25000 0.00000 / 0.8000)");
}

void test_font_variations_inheritance_and_reset() {
  // 3-node chain: node 1 (root, fv=42) -> node 2 (inherits fv=42) -> node 3 (explicit reset fv=0).
  test_fixture::SceneFixture fix;
  fix.node_rows.resize(4u);
  fix.rects.resize(4u);
  fix.facts.top_layer_states.assign(4u, NV_TOP_LAYER_STATE_NONE);
  fix.facts.box_kinds.assign(4u, NV_BOX_KIND_BOX);
  for (uint32_t i = 1u; i < 4u; ++i) {
    fix.node_rows[i] = NvNodeRow{};
    fix.node_rows[i].flags = static_cast<uint8_t>(NV_NODE_ROW_FLAG_LIVE);
    fix.node_rows[i].table_set[0] = 1u;
  }
  fix.node_rows[1].parent = 0u;
  fix.node_rows[2].parent = make_node_id(1u, 0u);
  fix.node_rows[3].parent = make_node_id(2u, 0u);

  const uint32_t stride = NV_TABLE_TYPOGRAPHY_DESC.words;
  std::vector<uint32_t> typo_rows(size_t{4u} * stride, 0u);
  const uint32_t fv_bit = uint32_t{1} << NV_TABLE_TYPOGRAPHY_FONT_VARIATIONS.explicit_bit;
  const uint32_t fv_word = NV_TABLE_TYPOGRAPHY_FONT_VARIATIONS.word;
  // Node 1: explicit font_variations = 42.
  typo_rows[1u * stride + 0u] = fv_bit;
  typo_rows[1u * stride + fv_word] = 42u;
  // Node 2: no explicit font_variations -> inherits 42.
  typo_rows[2u * stride + 0u] = 0u;
  // Node 3: explicit font_variations = 0 -> resets to 0 (stops inheritance).
  typo_rows[3u * stride + 0u] = fv_bit;
  typo_rows[3u * stride + fv_word] = 0u;

  const Key64 typo_key{NV_TABLE_TYPOGRAPHY_DESC.key};
  fix.tables = {NvTableView{typo_key.lo(), typo_key.hi(), 0u, stride, 4u, 0u, 0u, 0u, 0u, 0u,
                            typo_rows.data(), nullptr, nullptr, nullptr, nullptr, nullptr}};

  const NvSceneView raw = fix.view();
  const auto reader = SceneReader::open(&raw);
  CHECK(reader.has_value());
  if (!reader) return;
  BoundTable typo;
  typo.bind(*reader, NV_TABLE_TYPOGRAPHY_DESC);
  CHECK(typo.slot().has_value());

  const TextStyle s1 = resolve_inherited_text_style(*reader, typo, 1u);
  const TextStyle s2 = resolve_inherited_text_style(*reader, typo, 2u);
  const TextStyle s3 = resolve_inherited_text_style(*reader, typo, 3u);
  CHECK(s1.font_variations == 42u);
  CHECK(s2.font_variations == 42u);
  CHECK(s3.font_variations == 0u);

  const TextStyle top_down_2 = inherit_text_style(s1, typo, *reader, 2u);
  const TextStyle top_down_3 = inherit_text_style(top_down_2, typo, *reader, 3u);
  CHECK(top_down_2.font_variations == 42u);
  CHECK(top_down_3.font_variations == 0u);
}

void test_text_res_codec() {
  for (std::string_view s : {"", "a", "ab", "abc", "abcd", "JetBrains Mono, monospace", "日本語🚀"}) {
    const auto enc = encode_text_res(s);
    CHECK(enc.has_value());
    if (!enc) continue;
    CHECK((enc->size() & 3u) == 0u);
    const auto dec = decode_text_res(*enc);
    CHECK(dec.has_value() && *dec == s);
    if (!s.empty()) {
      CHECK(dec->data() == reinterpret_cast<const char*>(enc->data() + 4u));  // zero-copy view
    }
  }
  // Reject malformed payloads: empty, unaligned, lying length, trailing word, non-zero pad, bad UTF-8, oversized.
  CHECK(!decode_text_res({}).has_value());
  const uint8_t unaligned[5] = {1u, 0u, 0u, 0u, 'a'};
  CHECK(!decode_text_res(unaligned).has_value());
  std::vector<uint8_t> lying_short;
  put_u32(lying_short, 8u);
  put_u32(lying_short, 0x64636261u);
  CHECK(!decode_text_res(lying_short).has_value());
  std::vector<uint8_t> trailing;
  put_u32(trailing, 0u);
  put_u32(trailing, 0u);
  CHECK(!decode_text_res(trailing).has_value());
  const uint8_t nonzero_pad[8] = {1u, 0u, 0u, 0u, 'a', 0xFFu, 0u, 0u};
  CHECK(!decode_text_res(nonzero_pad).has_value());
  const uint8_t bad_utf8[8] = {1u, 0u, 0u, 0u, 0x80u, 0u, 0u, 0u};
  CHECK(!decode_text_res(bad_utf8).has_value());
  const uint8_t overlong[8] = {2u, 0u, 0u, 0u, 0xC0u, 0xAFu, 0u, 0u};
  CHECK(!decode_text_res(overlong).has_value());
  std::vector<uint8_t> huge(4u + NV_RES_TEXT_MAX_BYTES + 4u, 'a');
  const uint32_t over = NV_RES_TEXT_MAX_BYTES + 1u;
  huge[0] = static_cast<uint8_t>(over);
  huge[1] = static_cast<uint8_t>(over >> 8u);
  huge[2] = static_cast<uint8_t>(over >> 16u);
  huge[3] = static_cast<uint8_t>(over >> 24u);
  CHECK(!decode_text_res(huge).has_value());
}

}  // namespace

int main() {
  test_font_variations();
  test_wide_solid_background_fill();
  test_font_variations_inheritance_and_reset();
  test_text_res_codec();
  if (g_failures != 0) return 1;
  std::puts("font_variations_wide_color: ok");
  return 0;
}
