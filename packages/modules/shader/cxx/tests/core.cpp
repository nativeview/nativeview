// ASan/UBSan C++20 unit tests for `nv_shader_cxx`:
//   - Zero-copy `ShaderUniformsView` & `ShaderSourceView` decoding against real Rust wire vectors
//   - Malformed / lying-length / non-zero-pad / `-0.0` / spoofed-hash rejection
//   - Pixel-for-pixel parity with Rust `nativeview_shader::eval_preset_rgba` across all 5 presets + Custom
//   - `ShaderRow` table descriptor checks, `ShaderSurfaceCache` LRU budget & `trim_memory`
#include <nv/shader/evaluator.hpp>
#include <nv/shader/paint_state.hpp>
#include <nv/shader/source.hpp>
#include <nv/shader/uniform_packer.hpp>
#include <nv/shader/uniforms.hpp>
#include "scene_helper.hpp"

#include <array>
#include <bit>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <limits>
#include <string>
#include <vector>

namespace {

using namespace nv::shader_cxx;

int g_failures = 0;

void check_impl(bool cond, const char* expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL core.cpp:%d: %s\n", line, expr);
    ++g_failures;
  }
}

#define CHECK(expr) check_impl(static_cast<bool>(expr), #expr, __LINE__)

std::vector<uint8_t> words_to_bytes(std::span<const uint32_t> words) {
  std::vector<uint8_t> out(words.size() * 4u, 0u);
  for (size_t i = 0u; i < words.size(); ++i) {
    nv_store_u32_le(out.data() + i * 4u, words[i]);
  }
  return out;
}

void stamp_hash(std::vector<uint8_t>& bytes, nv::host::Key64 kind) {
  const uint64_t h = nv::host::xxh64(std::span<const uint8_t>(bytes).subspan(8u), kind.value);
  nv_store_u32_le(bytes.data() + 0u, static_cast<uint32_t>(h & 0xFFFFFFFFu));
  nv_store_u32_le(bytes.data() + 4u, static_cast<uint32_t>(h >> 32u));
}

void push_u32(std::vector<uint8_t>& out, uint32_t v) {
  const size_t off = out.size();
  out.resize(off + 4u);
  nv_store_u32_le(out.data() + off, v);
}

void push_str_words(std::vector<uint8_t>& out, std::string_view s) {
  push_u32(out, static_cast<uint32_t>(s.size()));
  out.insert(out.end(), s.begin(), s.end());
  while ((out.size() & 3u) != 0u) out.push_back(0u);
}

std::vector<uint8_t> make_single_float_uniform(std::string_view name, uint32_t fbits) {
  std::vector<uint8_t> out;
  push_u32(out, 0u);
  push_u32(out, 0u);
  push_u32(out, 1u);
  const auto h = uniform_name_hash(name);
  push_u32(out, h.lo());
  push_u32(out, h.hi());
  push_u32(out, static_cast<uint32_t>(UniformType::Float));
  push_u32(out, fbits);
  push_str_words(out, name);
  stamp_hash(out, kUniformsKind);
  return out;
}

std::vector<uint8_t> make_source_bytes(uint32_t mask, std::array<std::string_view, 5> strs,
                                       std::span<const uint32_t> spirv = {}) {
  std::vector<uint8_t> out;
  push_u32(out, 0u);
  push_u32(out, 0u);
  push_u32(out, mask);
  push_u32(out, static_cast<uint32_t>(spirv.size()));
  for (const uint32_t w : spirv) push_u32(out, w);
  for (const auto s : strs) push_u32(out, static_cast<uint32_t>(s.size()));
  for (const auto s : strs) out.insert(out.end(), s.begin(), s.end());
  while ((out.size() & 3u) != 0u) out.push_back(0u);
  stamp_hash(out, kSourceKind);
  return out;
}

// Ground-truth wire words produced by Rust `nativeview_shader::ShaderUniforms::write_words`.
constexpr std::array<uint32_t, 117> kRustUniformWords = {
    0xA8B71634u, 0xD47E2648u, 0x0000000Fu, 0x40C84890u, 0x03B95588u, 0x00000001u, 0x3F000000u, 0x00000007u,
    0x6F6D4175u, 0x00746E75u, 0x7750D1A7u, 0x061F2D55u, 0x00000004u, 0x3DCCCCCDu, 0x3E4CCCCDu, 0x3E99999Au,
    0x3ECCCCCDu, 0x00000006u, 0x74784575u, 0x00006172u, 0x7D62685Bu, 0x0A8376AEu, 0x00000001u, 0x3ECCCCCDu,
    0x0000000Bu, 0x73694475u, 0x73726570u, 0x006E6F69u, 0xD36746F1u, 0x12189A17u, 0x00000001u, 0x3F4CCCCDu,
    0x0000000Au, 0x706D4175u, 0x7574696Cu, 0x00006564u, 0x233F2FBBu, 0x22B39B66u, 0x00000005u, 0xFF28B4F0u,
    0x00000008u, 0x69725075u, 0x7972616Du, 0xDAFA7639u, 0x2E023288u, 0x00000001u, 0x3FE00000u, 0x00000006u,
    0x65705375u, 0x00006465u, 0x40233F16u, 0x91DF2F5Au, 0x00000006u, 0xFFFFFFF9u, 0x00000005u, 0x646F4D75u,
    0x00000065u, 0xF189C601u, 0xA872ADA9u, 0x00000005u, 0xFFFFC8B4u, 0x00000005u, 0x6E695475u, 0x00000074u,
    0x95BBECC0u, 0xC2A6ECC8u, 0x00000003u, 0x3E800000u, 0x3F000000u, 0x3F400000u, 0x00000004u, 0x72694475u,
    0x894F8B6Fu, 0xC4C1D9F5u, 0x00000002u, 0x3E99999Au, 0x3F333333u, 0x00000007u, 0x6E654375u, 0x00726574u,
    0x78A904F1u, 0xE0ABAF76u, 0x00000001u, 0x41400000u, 0x0000000Au, 0x65724675u, 0x6E657571u, 0x00007963u,
    0x3FA2FB8Du, 0xE1D3390Cu, 0x00000005u, 0xFF2040FFu, 0x00000007u, 0x6C6F4375u, 0x0041726Fu, 0x5CD200FBu,
    0xE244D281u, 0x00000005u, 0xFF80DC10u, 0x00000007u, 0x6C6F4375u, 0x0042726Fu, 0x03AE4AD6u, 0xE478BEC7u,
    0x00000001u, 0x3FA00000u, 0x0000000Au, 0x746E4975u, 0x69736E65u, 0x00007974u, 0xD92BC90Au, 0xE753B061u,
    0x00000001u, 0x42000000u, 0x00000006u, 0x61635375u, 0x0000656Cu,
};

// Ground-truth 6-target wire words produced by Rust `nativeview_shader::ShaderSource::write_words`.
constexpr std::array<uint32_t, 90> kRustSourceWords = {
    0xEC3A0C3Au, 0xCA1076BEu, 0x0000003Fu, 0x00000007u, 0x07230203u, 0x00010300u, 0x00080001u, 0x00000007u,
    0x00000000u, 0x00020011u, 0x00000001u, 0x0000002Bu, 0x0000001Eu, 0x0000004Bu, 0x00000038u, 0x0000005Bu,
    0x666C6168u, 0x616D2034u, 0x66286E69u, 0x74616F6Cu, 0x29702032u, 0x72207B20u, 0x72757465u, 0x6168206Eu,
    0x2834666Cu, 0x29302E31u, 0x237D203Bu, 0x73726576u, 0x206E6F69u, 0x20303033u, 0x760A7365u, 0x2064696Fu,
    0x6E69616Du, 0x7B202928u, 0x7266407Du, 0x656D6761u, 0x6620746Eu, 0x7366206Eu, 0x69616D5Fu, 0x2029286Eu,
    0x40203E2Du, 0x61636F6Cu, 0x6E6F6974u, 0x20293028u, 0x34636576u, 0x3233663Cu, 0x207B203Eu, 0x75746572u,
    0x76206E72u, 0x3C346365u, 0x3E323366u, 0x302E3128u, 0x7D203B29u, 0x74735B5Bu, 0x68637469u, 0x656C6261u,
    0x68205D5Du, 0x34666C61u, 0x66286620u, 0x74616F6Cu, 0x29702032u, 0x72207B20u, 0x72757465u, 0x6168206Eu,
    0x2834666Cu, 0x68302E31u, 0x7D203B29u, 0x616F6C66u, 0x66203474u, 0x616D5F73u, 0x66286E69u, 0x74616F6Cu,
    0x6F702034u, 0x203A2073u, 0x505F5653u, 0x7469736Fu, 0x296E6F69u, 0x53203A20u, 0x61545F56u, 0x74656772u,
    0x72207B20u, 0x72757465u, 0x6C66206Eu, 0x3474616Fu, 0x302E3128u, 0x2E30202Cu, 0x30202C30u, 0x202C302Eu,
    0x29302E31u, 0x007D203Bu,
};

void test_uniforms_decode_and_lookup() {
  const auto bytes = words_to_bytes(kRustUniformWords);
  const auto view = ShaderUniformsView::decode(bytes);
  CHECK(view.has_value());
  if (!view) return;

  CHECK(view->content_hash() == 0xD47E2648A8B71634ULL);
  CHECK(view->size() == 15u);
  CHECK(!view->empty());

  // Verify zero-copy iteration & strict ascending hash order.
  size_t count = 0u;
  uint64_t prev_hash = 0u;
  for (const ShaderUniformRef& entry : *view) {
    CHECK(entry.name.data() >= reinterpret_cast<const char*>(bytes.data()));
    CHECK(entry.name.data() + entry.name.size() <= reinterpret_cast<const char*>(bytes.data() + bytes.size()));
    if (count > 0u) CHECK(entry.name_hash.value >= prev_hash);
    prev_hash = entry.name_hash.value;
    ++count;
  }
  CHECK(count == 15u);

  // Verify all 6 value types.
  const auto speed = view->get("uSpeed");
  CHECK(speed.has_value() && speed->as_float() == std::optional<float>(1.75f));
  const auto center = view->get("uCenter");
  CHECK(center.has_value() && center->as_vec2().has_value() && (*center->as_vec2())[0] == 0.3f &&
        (*center->as_vec2())[1] == 0.7f);
  const auto dir = view->get("uDir");
  CHECK(dir.has_value() && dir->as_vec3().has_value() && (*dir->as_vec3())[0] == 0.25f &&
        (*dir->as_vec3())[1] == 0.5f && (*dir->as_vec3())[2] == 0.75f);
  const auto extra = view->get("uExtra");
  CHECK(extra.has_value() && extra->as_vec4().has_value() && (*extra->as_vec4())[3] == 0.4f);
  const auto color_a = view->get_by_hash(kUColorA);
  CHECK(color_a.has_value() && color_a->as_color() == std::optional<ColorRgba>(ColorRgba::rgb(255u, 64u, 32u)));
  const auto mode = view->get("uMode");
  CHECK(mode.has_value() && mode->as_int() == std::optional<int32_t>(-7));

  // Hash-collision-safe name verification.
  CHECK(view->get_by_hash_and_name(kUSpeed, "uSpeed").has_value());
  CHECK(!view->get_by_hash_and_name(kUSpeed, "uWrongName").has_value());
  CHECK(!view->get("uDoesNotExist").has_value());
}

void test_uniforms_malformed_rejection() {
  const auto valid = words_to_bytes(kRustUniformWords);

  // Truncation at every byte boundary rejected.
  for (size_t cut = 0u; cut < valid.size(); ++cut) {
    CHECK(!ShaderUniformsView::decode(std::span<const uint8_t>(valid.data(), cut)).has_value());
  }

  // Trailing word rejected.
  {
    auto trailing = valid;
    push_u32(trailing, 0u);
    CHECK(!ShaderUniformsView::decode(trailing).has_value());
  }

  // Spoofed hash rejected.
  {
    auto spoofed = valid;
    spoofed[0] ^= 0x01u;
    CHECK(!ShaderUniformsView::decode(spoofed).has_value());
  }

  // Non-finite floats AND `-0.0f` rejected even when hash is recomputed validly!
  const std::array<uint32_t, 4> kBadFloatBits = {
      std::bit_cast<uint32_t>(std::numeric_limits<float>::quiet_NaN()),
      std::bit_cast<uint32_t>(std::numeric_limits<float>::infinity()),
      std::bit_cast<uint32_t>(-std::numeric_limits<float>::infinity()),
      0x80000000u,  // -0.0f
  };
  for (const uint32_t bad : kBadFloatBits) {
    const auto payload = make_single_float_uniform("uSpeed", bad);
    CHECK(!ShaderUniformsView::decode(payload).has_value());
  }

  // Sanity check: `+0.0f` is accepted.
  {
    const auto payload = make_single_float_uniform("uSpeed", 0x00000000u);
    const auto decoded = ShaderUniformsView::decode(payload);
    CHECK(decoded.has_value() && decoded->size() == 1u && decoded->float_by_hash_or(kUSpeed, 9.0f) == 0.0f);
  }

  // Non-zero trailing padding byte in name rejected even with recomputed hash.
  {
    auto bad_pad = make_single_float_uniform("uSpeed", 0x3F800000u);  // len 6 -> 2 pad bytes at end
    bad_pad.back() = 0x01u;
    stamp_hash(bad_pad, kUniformsKind);
    CHECK(!ShaderUniformsView::decode(bad_pad).has_value());
  }

  // Lying string length (claims 60 bytes inside a 2-word string payload) rejected.
  {
    auto lying = make_single_float_uniform("uSpeed", 0x3F800000u);
    nv_store_u32_le(lying.data() + 7u * 4u, 60u);
    stamp_hash(lying, kUniformsKind);
    CHECK(!ShaderUniformsView::decode(lying).has_value());
  }

  // Invalid uniform tag rejected.
  {
    auto bad_tag = make_single_float_uniform("uSpeed", 0x3F800000u);
    nv_store_u32_le(bad_tag.data() + 5u * 4u, 99u);
    stamp_hash(bad_tag, kUniformsKind);
    CHECK(!ShaderUniformsView::decode(bad_tag).has_value());
  }

  // Invalid uniform name rejected.
  {
    const auto bad_name = make_single_float_uniform("1bad", 0x3F800000u);
    CHECK(!ShaderUniformsView::decode(bad_name).has_value());
  }

  // Count > 32 rejected.
  {
    std::vector<uint8_t> over;
    push_u32(over, 0u);
    push_u32(over, 0u);
    push_u32(over, 33u);
    stamp_hash(over, kUniformsKind);
    CHECK(!ShaderUniformsView::decode(over).has_value());
  }

  // Duplicate / out-of-order entries rejected.
  {
    std::vector<uint8_t> dup;
    push_u32(dup, 0u);
    push_u32(dup, 0u);
    push_u32(dup, 2u);
    for (int i = 0; i < 2; ++i) {
      push_u32(dup, kUSpeed.lo());
      push_u32(dup, kUSpeed.hi());
      push_u32(dup, static_cast<uint32_t>(UniformType::Float));
      push_u32(dup, 0x3F800000u);
      push_str_words(dup, "uSpeed");
    }
    stamp_hash(dup, kUniformsKind);
    CHECK(!ShaderUniformsView::decode(dup).has_value());
  }
}

void test_source_decode_and_validation() {
  const auto bytes = words_to_bytes(kRustSourceWords);
  const auto view = ShaderSourceView::try_decode(bytes);
  CHECK(view.has_value());
  if (!view) return;

  // Also verify aligned `std::span<const uint32_t>` overload.
  const auto word_view = ShaderSourceView::try_decode(std::span<const uint32_t>(kRustSourceWords));
  CHECK(word_view.has_value());
  CHECK(word_view->content_hash() == 0xCA1076BEEC3A0C3AULL);

  CHECK(view->content_hash() == 0xCA1076BEEC3A0C3AULL);
  CHECK(view->mask() == kAllLangMask);
  CHECK(view->has(ShaderLanguage::Sksl));
  CHECK(view->has(ShaderLanguage::GlslEs300));
  CHECK(view->has(ShaderLanguage::Wgsl));
  CHECK(view->has(ShaderLanguage::Msl));
  CHECK(view->has(ShaderLanguage::Hlsl));
  CHECK(view->has(ShaderLanguage::Spirv));
  CHECK(view->sksl() == std::optional<std::string_view>("half4 main(float2 p) { return half4(1.0); }"));
  CHECK(view->glsl_es300() == std::optional<std::string_view>("#version 300 es\nvoid main() {}"));
  CHECK(view->wgsl() ==
        std::optional<std::string_view>("@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }"));
  CHECK(view->msl() == std::optional<std::string_view>("[[stitchable]] half4 f(float2 p) { return half4(1.0h); }"));
  CHECK(view->hlsl() == std::optional<std::string_view>(
                            "float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1.0, 0.0, 0.0, 1.0); }"));
  CHECK(view->for_language(ShaderLanguage::Hlsl) == view->hlsl());
  CHECK(!view->for_language(ShaderLanguage::Spirv).has_value());

  constexpr std::array<uint32_t, 7> kExpectedSpirv = {
      kShaderSpirvMagic, 0x00010300u, 0x00080001u, 0x00000007u, 0x00000000u, 0x00020011u, 0x00000001u};
  // Word-backed view provides zero-copy `std::span<const uint32_t>` pointing into `kRustSourceWords`.
  const auto word_spv = word_view->spirv_words();
  CHECK(word_spv.has_value());
  if (word_spv) {
    CHECK(word_spv->size() == kExpectedSpirv.size());
    CHECK(word_spv->data() == kRustSourceWords.data() + 4u);
    for (size_t i = 0u; i < kExpectedSpirv.size(); ++i) {
      CHECK((*word_spv)[i] == kExpectedSpirv[i]);
    }
  }
  // Byte-backed view avoids strict-aliasing UB (`spirv_words()` is nullopt) and exposes safe accessors.
  CHECK(!view->spirv_words().has_value());
  CHECK(view->spirv_word_count() == kExpectedSpirv.size());
  CHECK(view->spirv_bytes().size() == kExpectedSpirv.size() * 4u);
  std::array<uint32_t, 7> copied_spv{};
  CHECK(view->copy_spirv_words(copied_spv) == kExpectedSpirv.size());
  CHECK(!view->spirv_word(kExpectedSpirv.size()).has_value());
  for (size_t i = 0u; i < kExpectedSpirv.size(); ++i) {
    CHECK(view->spirv_word(i) == std::optional<uint32_t>(kExpectedSpirv[i]));
    CHECK(copied_spv[i] == kExpectedSpirv[i]);
  }
  // Non-4-byte-aligned byte subspan (offset +1) decodes cleanly and reads identical SPIR-V words.
  {
    std::vector<uint8_t> unaligned(bytes.size() + 1u, 0xA5u);
    std::copy(bytes.begin(), bytes.end(), unaligned.begin() + 1u);
    const auto uview = ShaderSourceView::try_decode(std::span<const uint8_t>(unaligned).subspan(1u));
    CHECK(uview.has_value());
    if (uview) {
      CHECK(uview->content_hash() == 0xCA1076BEEC3A0C3AULL);
      CHECK(!uview->spirv_words().has_value());
      std::array<uint32_t, 7> unaligned_spv{};
      CHECK(uview->copy_spirv_words(unaligned_spv) == kExpectedSpirv.size());
      CHECK(unaligned_spv == kExpectedSpirv);
    }
  }

  // Verify C++ encoder helper reproduces the exact same 90-word Rust fixture & content hash!
  const auto rebuilt = make_source_bytes(
      kAllLangMask,
      {
          "half4 main(float2 p) { return half4(1.0); }",
          "#version 300 es\nvoid main() {}",
          "@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }",
          "[[stitchable]] half4 f(float2 p) { return half4(1.0h); }",
          "float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1.0, 0.0, 0.0, 1.0); }",
      },
      kExpectedSpirv);
  CHECK(rebuilt == bytes);

  // Comment-aware delimiter & entry point checks (including HLSL & SPIR-V binary target rejection).
  CHECK(validate_shader_text(ShaderLanguage::Sksl,
                             "// smiley :) { not open\n/* ( { */\nhalf4 main(float2 p) { return half4(1.0); }"));
  CHECK(validate_shader_text(ShaderLanguage::Wgsl,
                             "/* outer /* inner ( { */ still comment */\n@fragment fn fs_main() {}"));
  CHECK(!validate_shader_text(ShaderLanguage::Wgsl, "/* outer /* inner */ @fragment fn fs_main() {}"));
  CHECK(!validate_shader_text(ShaderLanguage::Sksl, "// half4 main() {}\nhalf4 domain() { return half4(1.0); }"));
  CHECK(!validate_shader_text(ShaderLanguage::GlslEs300, "/* void main() {} */ void main_helper() {}"));
  CHECK(!validate_shader_text(ShaderLanguage::Msl, "// [[stitchable]]\nhalf4 fragment_helper() {}"));
  CHECK(validate_shader_text(ShaderLanguage::Msl, "fragment half4 my_frag(float2 p) { return half4(1.0h); }"));
  CHECK(validate_shader_text(ShaderLanguage::Hlsl, "float4 main(float4 p : SV_Position) : SV_Target { return 1; }"));
  CHECK(validate_shader_text(ShaderLanguage::Hlsl, "// main() {\nfloat4 fs_main() : SV_Target { return 1; }"));
  CHECK(!validate_shader_text(ShaderLanguage::Hlsl, "// main()\n/* fs_main */\nfloat4 fs_main_helper() { return 1; }"));
  CHECK(!validate_shader_text(ShaderLanguage::Hlsl, "float4 main() { return 1;"));
  CHECK(!validate_shader_text(ShaderLanguage::Spirv, "void main() {}"));
  CHECK(!validate_shader_text(ShaderLanguage::Sksl, std::string_view("// \0\nhalf4 main() {}", 19u)));

  // SPIR-V word/byte validation edge cases.
  CHECK(validate_spirv_words(kExpectedSpirv));
  CHECK(validate_spirv_bytes(view->spirv_bytes()));
  CHECK(!validate_spirv_words({}));
  const std::array<uint32_t, 4> kShortSpv = {kShaderSpirvMagic, 0x00010000u, 0u, 1u};
  CHECK(!validate_spirv_words(kShortSpv));
  const std::array<uint32_t, 5> kBadMagic = {0xDEADBEEFu, 0x00010000u, 0u, 1u, 0u};
  CHECK(!validate_spirv_words(kBadMagic));
  const std::array<uint32_t, 5> kZeroBound = {kShaderSpirvMagic, 0x00010000u, 0u, 0u, 0u};
  CHECK(!validate_spirv_words(kZeroBound));
  const std::array<uint32_t, 5> kBadSchema = {kShaderSpirvMagic, 0x00010000u, 0u, 1u, 1u};
  CHECK(!validate_spirv_words(kBadSchema));
  CHECK(!validate_spirv_bytes(view->spirv_bytes().subspan(0u, view->spirv_bytes().size() - 1u)));
  {
    std::vector<uint32_t> huge(kMaxShaderSpirvWords + 1u, 0u);
    huge[0] = kShaderSpirvMagic;
    huge[3] = 1u;
    CHECK(!validate_spirv_words(huge));
  }

  // SPIR-V-only bundle decodes cleanly.
  {
    const auto spv_only = make_source_bytes(kLangBitSpirv, {"", "", "", "", ""}, kExpectedSpirv);
    const auto spv_view = ShaderSourceView::try_decode(spv_only);
    CHECK(spv_view.has_value());
    if (spv_view) {
      CHECK(spv_view->has(ShaderLanguage::Spirv));
      CHECK(!spv_view->has(ShaderLanguage::Sksl));
      CHECK(spv_view->spirv_word_count() == kExpectedSpirv.size());
      CHECK(spv_view->spirv_word(0u) == std::optional<uint32_t>(kShaderSpirvMagic));
      CHECK(!spv_view->hlsl().has_value());
    }
  }

  // Malformed source wire payloads rejected.
  {
    auto spoofed = bytes;
    spoofed[0] ^= 1u;
    CHECK(!ShaderSourceView::decode(spoofed).has_value());
  }
  {
    // Truncation at every byte boundary rejected.
    for (size_t cut = 0u; cut < bytes.size(); ++cut) {
      CHECK(!ShaderSourceView::decode(std::span<const uint8_t>(bytes.data(), cut)).has_value());
    }
  }
  {
    // Masked-out target carries non-empty string -> rejected.
    auto bad_mask = make_source_bytes(
        kLangBitSksl, {"half4 main(float2 p) { return half4(1.0); }", "#version 300 es\nvoid main() {}", "", "", ""});
    CHECK(!ShaderSourceView::decode(bad_mask).has_value());
  }
  {
    // Non-zero spirv_word_count when BIT_SPIRV unset -> rejected.
    auto bad_spv_wc = make_source_bytes(kLangBitHlsl, {"", "", "", "", "float4 main() { return 1; }"});
    nv_store_u32_le(bad_spv_wc.data() + 3u * 4u, 5u);
    stamp_hash(bad_spv_wc, kSourceKind);
    CHECK(!ShaderSourceView::decode(bad_spv_wc).has_value());
  }
  {
    // Corrupted SPIR-V magic/bound/schema on wire -> rejected even with recomputed hash.
    for (const auto [w_idx, bad_val] :
         std::array<std::pair<size_t, uint32_t>, 3>{{{4u, 0x12345678u}, {7u, 0u}, {8u, 1u}}}) {
      auto corrupt = bytes;
      nv_store_u32_le(corrupt.data() + w_idx * 4u, bad_val);
      stamp_hash(corrupt, kSourceKind);
      CHECK(!ShaderSourceView::decode(corrupt).has_value());
    }
  }
  {
    // Lying length -> rejected.
    auto lying = bytes;
    nv_store_u32_le(lying.data() + 11u * 4u, 9999u);
    stamp_hash(lying, kSourceKind);
    CHECK(!ShaderSourceView::decode(lying).has_value());
  }
  {
    // Non-zero trailing pad byte -> rejected.
    auto bad_pad = make_source_bytes(kLangBitSksl, {"half4 main(float2 p) { return half4(1.0); }", "", "", "", ""});
    bad_pad.back() = 0xFFu;
    stamp_hash(bad_pad, kSourceKind);
    CHECK(!ShaderSourceView::decode(bad_pad).has_value());
  }
}

void test_cpu_evaluator_parity_with_rust() {
  struct Sample {
    ShaderPreset preset;
    float u;
    float v;
    float t;
    std::array<uint8_t, 4> expected;
  };

  // Exact pixels emitted by Rust `nativeview_shader::eval_preset_rgba(..., None)`.
  constexpr std::array<Sample, 18> kDefaultSamples = {{
      {ShaderPreset::Custom, 0.15f, 0.25f, 0.4f, {15u, 23u, 42u, 255u}},
      {ShaderPreset::Custom, 0.85f, 0.75f, 1.25f, {15u, 23u, 42u, 255u}},
      {ShaderPreset::Custom, 0.5f, 0.5f, 0.0f, {15u, 23u, 42u, 255u}},
      {ShaderPreset::MeshGradient, 0.15f, 0.25f, 0.4f, {52u, 110u, 230u, 255u}},
      {ShaderPreset::MeshGradient, 0.85f, 0.75f, 1.25f, {196u, 79u, 174u, 255u}},
      {ShaderPreset::MeshGradient, 0.5f, 0.5f, 0.0f, {130u, 87u, 208u, 255u}},
      {ShaderPreset::AuroraGlow, 0.15f, 0.25f, 0.4f, {17u, 56u, 77u, 255u}},
      {ShaderPreset::AuroraGlow, 0.85f, 0.75f, 1.25f, {109u, 66u, 177u, 255u}},
      {ShaderPreset::AuroraGlow, 0.5f, 0.5f, 0.0f, {159u, 237u, 255u, 255u}},
      {ShaderPreset::RippleWave, 0.15f, 0.25f, 0.4f, {28u, 77u, 109u, 255u}},
      {ShaderPreset::RippleWave, 0.85f, 0.75f, 1.25f, {22u, 50u, 76u, 255u}},
      {ShaderPreset::RippleWave, 0.5f, 0.5f, 0.0f, {28u, 77u, 109u, 255u}},
      {ShaderPreset::NoiseGrain, 0.15f, 0.25f, 0.4f, {56u, 57u, 65u, 255u}},
      {ShaderPreset::NoiseGrain, 0.85f, 0.75f, 1.25f, {32u, 32u, 40u, 255u}},
      {ShaderPreset::NoiseGrain, 0.5f, 0.5f, 0.0f, {63u, 64u, 72u, 255u}},
      {ShaderPreset::ChromaticGlass, 0.15f, 0.25f, 0.4f, {151u, 133u, 103u, 255u}},
      {ShaderPreset::ChromaticGlass, 0.85f, 0.75f, 1.25f, {149u, 160u, 146u, 255u}},
      {ShaderPreset::ChromaticGlass, 0.5f, 0.5f, 0.0f, {67u, 52u, 72u, 255u}},
  }};

  for (const Sample& s : kDefaultSamples) {
    const auto got = eval_preset_rgba(s.preset, s.u, s.v, s.t, nullptr);
    CHECK(got == s.expected);
  }

  // Exact pixels emitted by Rust `nativeview_shader::eval_preset_rgba(..., Some(uview))`.
  const auto ubytes = words_to_bytes(kRustUniformWords);
  const auto uview = ShaderUniformsView::decode(ubytes);
  CHECK(uview.has_value());
  if (uview) {
    constexpr std::array<Sample, 6> kCustomSamples = {{
        {ShaderPreset::Custom, 0.35f, 0.62f, 0.75f, {15u, 23u, 42u, 255u}},
        {ShaderPreset::MeshGradient, 0.35f, 0.62f, 0.75f, {92u, 135u, 186u, 255u}},
        {ShaderPreset::AuroraGlow, 0.35f, 0.62f, 0.75f, {255u, 202u, 255u, 255u}},
        {ShaderPreset::RippleWave, 0.35f, 0.62f, 0.75f, {180u, 113u, 62u, 255u}},
        {ShaderPreset::NoiseGrain, 0.35f, 0.62f, 0.75f, {61u, 66u, 85u, 255u}},
        {ShaderPreset::ChromaticGlass, 0.35f, 0.62f, 0.75f, {92u, 155u, 255u, 255u}},
    }};
    for (const Sample& s : kCustomSamples) {
      const auto got = eval_preset_rgba(s.preset, s.u, s.v, s.t, &*uview);
      CHECK(got == s.expected);
    }
  }

  // Buffer rendering matches per-pixel `eval_preset_rgba` and rejects bad dims/buffers.
  std::vector<uint8_t> buf(4u * 3u * 4u, 0u);
  CHECK(!render_preset_rgba_buffer(ShaderPreset::MeshGradient, 0u, 3u, 0.0f, nullptr, buf));
  CHECK(!render_preset_rgba_buffer(ShaderPreset::MeshGradient, 4u, 0u, 0.0f, nullptr, buf));
  CHECK(!render_preset_rgba_buffer(ShaderPreset::MeshGradient, 4u, 3u, 0.0f, nullptr,
                                   std::span<uint8_t>(buf.data(), buf.size() - 1u)));
  CHECK(render_preset_rgba_buffer(ShaderPreset::AuroraGlow, 4u, 3u, 0.5f, nullptr, buf));
  for (uint32_t y = 0u; y < 3u; ++y) {
    for (uint32_t x = 0u; x < 4u; ++x) {
      const auto expected =
          eval_preset_rgba(ShaderPreset::AuroraGlow, (static_cast<float>(x) + 0.5f) / 4.0f,
                           (static_cast<float>(y) + 0.5f) / 3.0f, 0.5f, nullptr);
      const size_t off = (static_cast<size_t>(y) * 4u + x) * 4u;
      CHECK(buf[off + 0u] == expected[0] && buf[off + 1u] == expected[1] && buf[off + 2u] == expected[2] &&
            buf[off + 3u] == expected[3]);
    }
  }

  // Cairo ARGB32 strided rendering matches RGBA channels packed as `(a<<24)|(r<<16)|(g<<8)|b`.
  std::vector<uint8_t> argb(3u * 20u, 0u);  // stride 20 > 4*4
  CHECK(render_preset_argb32_strided(ShaderPreset::AuroraGlow, 4u, 3u, 0.5f, nullptr, argb.data(), 20u));
  for (uint32_t y = 0u; y < 3u; ++y) {
    const auto* row = reinterpret_cast<const uint32_t*>(argb.data() + static_cast<size_t>(y) * 20u);
    for (uint32_t x = 0u; x < 4u; ++x) {
      const size_t off = (static_cast<size_t>(y) * 4u + x) * 4u;
      const uint32_t expected_px = (static_cast<uint32_t>(buf[off + 3u]) << 24u) |
                                   (static_cast<uint32_t>(buf[off + 0u]) << 16u) |
                                   (static_cast<uint32_t>(buf[off + 1u]) << 8u) | static_cast<uint32_t>(buf[off + 2u]);
      CHECK(row[x] == expected_px);
    }
  }

  // Non-finite inputs sanitize cleanly to 0.0f without NaN propagation.
  const float nan = std::numeric_limits<float>::quiet_NaN();
  const auto zero_px = eval_preset_rgba(ShaderPreset::RippleWave, 0.0f, 0.0f, 0.0f, nullptr);
  const auto nan_px = eval_preset_rgba(ShaderPreset::RippleWave, nan, -0.0f, nan, nullptr);
  CHECK(nan_px == zero_px);
}

void test_row_and_surface_cache() {
  // Default `RowRef` reads generated `NV_TABLE_SHADER_DEFAULTS`.
  const nv::host::RowRef def_ref(nullptr, 0u, &NV_TABLE_SHADER_DESC);
  const ShaderRow def_row = ShaderRow::from_row_ref(def_ref);
  CHECK(def_row.preset == ShaderPreset::MeshGradient);
  CHECK(def_row.source_id == 0u);
  CHECK(def_row.uniforms_id == 0u);
  CHECK(def_row.time_s == 0.0f);
  CHECK(def_row.flags.clip_to_bounds());
  CHECK(!def_row.flags.animate());
  CHECK(!def_row.flags.paused());
  CHECK(!def_row.flags.is_running());

  // Quantization & raster bounds edge cases.
  CHECK(quantize_time_s(0.0f) == 0);
  CHECK(quantize_time_s(-0.0f) == 0);
  CHECK(quantize_time_s(std::numeric_limits<float>::quiet_NaN()) == 0);
  CHECK(quantize_time_s(1.25f) == 75);
  CHECK(dequantize_time_s(75) == 1.25f);
  using U32Pair = std::pair<uint32_t, uint32_t>;
  CHECK(resolve_raster_dimensions(0.0f, 100.0f) == U32Pair(0u, 0u));
  CHECK(resolve_raster_dimensions(std::numeric_limits<float>::infinity(), 100.0f) == U32Pair(0u, 0u));
  const auto capped = resolve_raster_dimensions(10000.0f, 5000.0f, 2.0f);
  CHECK(capped.first == kMaxShaderRasterDim && capped.second == kMaxShaderRasterDim / 2u);

  // Bounded LRU cache eviction & `trim_memory(NvMemoryPressureLevel)`.
  size_t destroyed = 0u;
  auto deleter = [&](int& handle) noexcept {
    if (handle != 0) {
      ++destroyed;
      handle = 0;
    }
  };
  ShaderSurfaceCache<int, decltype(deleter)> cache(4u, 8192u, deleter);
  const ShaderSurfaceKey k1{1u, 11u, 0, 16u, 16u};
  const ShaderSurfaceKey k2{2u, 22u, 1, 16u, 16u};
  const ShaderSurfaceKey k3{3u, 33u, 2, 16u, 16u};
  const ShaderSurfaceKey k4{4u, 44u, 3, 16u, 16u};

  CHECK(cache.insert(k1, 101, 2048u) != nullptr);
  CHECK(cache.insert(k2, 102, 2048u) != nullptr);
  CHECK(cache.insert(k3, 103, 2048u) != nullptr);
  CHECK(cache.insert(k4, 104, 2048u) != nullptr);
  CHECK(cache.size() == 4u && cache.total_bytes() == 8192u);

  // Touch k1 so k2 becomes LRU, then insert k5 (cost 2048) -> evicts k2.
  CHECK(cache.find(k1) != nullptr && *cache.find(k1) == 101);
  const ShaderSurfaceKey k5{5u, 55u, 4, 16u, 16u};
  CHECK(cache.insert(k5, 105, 2048u) != nullptr);
  CHECK(cache.find(k2) == nullptr);
  CHECK(cache.find(k1) != nullptr);
  CHECK(destroyed == 1u);

  // Moderate pressure trims to 50% (<= 2 entries / <= 4096 bytes).
  cache.trim_memory(NV_MEMORY_PRESSURE_MODERATE);
  CHECK(cache.size() <= 2u && cache.total_bytes() <= 4096u);

  // Background / Critical clears completely.
  cache.trim_memory(NV_MEMORY_PRESSURE_BACKGROUND);
  CHECK(cache.empty() && cache.total_bytes() == 0u);
  CHECK(destroyed == 5u);
}

void test_paint_state_lifecycle_and_clock() {
  nv::shader_test::ShaderSceneFixture fx;
  const auto uniforms_v1 = make_single_float_uniform("uSpeed", std::bit_cast<uint32_t>(1.0f));
  const auto uniforms_v2 = make_single_float_uniform("uSpeed", std::bit_cast<uint32_t>(3.5f));
  const auto source_v1 = make_source_bytes(kLangBitSksl, {"half4 main(float2 p) { return half4(1.0); }", "", "", "", ""});
  fx.set_resource(10u, kUniformsKind, uniforms_v1);
  fx.set_resource(20u, kSourceKind, source_v1);

  const uint32_t nid = fx.add_shader_node({
      .preset = ShaderPreset::MeshGradient,
      .source_id = 20u,
      .uniforms_id = 10u,
      .time_s = 1.0f,
      .flags = kShaderFlagClipToBounds | kShaderFlagAnimate,
      .border_radius = 12.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
  });

  ShaderPaintState state;
  nv::host::ResourceUsers res_users;
  std::vector<uint32_t> invalidated;
  const nv::host::PaintInvalidator invalidator{
      [](void* ctx, uint32_t node_id) noexcept { static_cast<std::vector<uint32_t>*>(ctx)->push_back(node_id); },
      &invalidated,
  };

  auto sync = [&](std::span<const uint32_t> dirty, std::span<const uint32_t> detached,
                  std::span<const uint32_t> res_dirty, bool full, uint64_t now_ms) {
    invalidated.clear();
    const auto reader = fx.open_scene();
    nv::host::SceneTables tables;
    tables.bind(reader);
    const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_SHADER_DESC.key});
    CHECK(tbl.has_value());
    if (!tbl) return;
    nv::host::ResourceBinder binder(res_users, static_cast<uint16_t>(tbl->slot()));
    state.prepare_batch_at(reader, tables, *tbl, dirty, detached, res_dirty, binder, fx.resource_lookup(), invalidator,
                           full, now_ms);
  };

  // Initial sync at t=1000ms: animated node runs, binds resources, invalidates once.
  const std::array<uint32_t, 1> one_nid = {nid};
  sync(one_nid, {}, {}, true, 1000u);
  CHECK(state.size() == 1u);
  CHECK(state.has_live_nodes());
  CHECK(invalidated.size() == 1u && invalidated[0] == nid);
  const auto* e = state.find(nid);
  CHECK(e != nullptr);
  if (e == nullptr) return;
  CHECK(e->corner_curve == NV_CORNER_CURVE_CONTINUOUS);
  CHECK(e->border_radius == 12.0f);
  CHECK(e->uniforms_view.has_value() && e->uniforms_view->float_by_hash_or(kUSpeed, 0.0f) == 1.0f);
  CHECK(e->source_view.has_value() && e->source_view->sksl().has_value());
  CHECK(e->source_hash == e->source_view->content_hash() && e->source_hash != 0u);
  CHECK(std::fabs(e->resolved_time_s(1500u) - 1.5f) < 1e-5f);

  // Resource-dirty invalidation without any shader table edit re-reads uniforms & preserves running clock.
  fx.set_resource(10u, kUniformsKind, uniforms_v2);
  sync({}, {}, one_nid, false, 1500u);
  CHECK(invalidated.size() == 1u && invalidated[0] == nid);
  CHECK(e->uniforms_view.has_value() && e->uniforms_view->float_by_hash_or(kUSpeed, 0.0f) == 3.5f);
  CHECK(std::fabs(e->resolved_time_s(2000u) - 2.0f) < 1e-5f);

  // Pause at t=2250ms: accumulates 1.25s, stops running, freezes time at 2.25s.
  fx.set_shader_node(nid, {
      .preset = ShaderPreset::MeshGradient,
      .source_id = 20u,
      .uniforms_id = 10u,
      .time_s = 1.0f,
      .flags = kShaderFlagClipToBounds | kShaderFlagAnimate | kShaderFlagPaused,
      .border_radius = 12.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
  });
  sync(one_nid, {}, {}, false, 2250u);
  CHECK(!state.has_live_nodes());
  CHECK(std::fabs(e->resolved_time_s(9999u) - 2.25f) < 1e-5f);

  // Resume at t=5000ms: continues smoothly from 2.25s (+0.5s at 5500ms -> 2.75s).
  fx.set_shader_node(nid, {
      .preset = ShaderPreset::MeshGradient,
      .source_id = 20u,
      .uniforms_id = 10u,
      .time_s = 1.0f,
      .flags = kShaderFlagClipToBounds | kShaderFlagAnimate,
      .border_radius = 12.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
  });
  sync(one_nid, {}, {}, false, 5000u);
  CHECK(state.has_live_nodes());
  CHECK(std::fabs(e->resolved_time_s(5500u) - 2.75f) < 1e-5f);

  // Base time_s change resets accumulated clock cleanly.
  fx.set_shader_node(nid, {
      .preset = ShaderPreset::MeshGradient,
      .source_id = 20u,
      .uniforms_id = 10u,
      .time_s = 4.0f,
      .flags = kShaderFlagClipToBounds | kShaderFlagAnimate,
      .border_radius = 12.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
  });
  sync(one_nid, {}, {}, false, 6000u);
  CHECK(std::fabs(e->resolved_time_s(6250u) - 4.25f) < 1e-5f);

  // Live node invalidation callback fires for running nodes.
  invalidated.clear();
  state.invalidate_live_nodes(invalidator);
  CHECK(invalidated.size() == 1u && invalidated[0] == nid);

  // Detach removes node and clears live set.
  fx.detach_shader_node(nid);
  sync({}, one_nid, {}, false, 7000u);
  CHECK(state.size() == 0u);
  CHECK(!state.has_live_nodes());
  CHECK(state.find(nid) == nullptr);
}

void test_source_hash_uniform_packer_and_program_cache() {
  // 1. ShaderSurfaceKey distinguishes identical presets/uniforms with different source_hash or scale.
  const ShaderSurfaceKey ka{static_cast<uint8_t>(ShaderPreset::Custom), 7u, 0, 32u, 32u, 0x1111u, quantize_scale(1.0f)};
  const ShaderSurfaceKey kb{static_cast<uint8_t>(ShaderPreset::Custom), 7u, 0, 32u, 32u, 0x2222u, quantize_scale(1.0f)};
  const ShaderSurfaceKey kc{static_cast<uint8_t>(ShaderPreset::Custom), 7u, 0, 32u, 32u, 0x1111u, quantize_scale(2.0f)};
  CHECK(ka != kb);
  CHECK(ShaderSurfaceKeyHash{}(ka) != ShaderSurfaceKeyHash{}(kb));
  CHECK(ka != kc);
  CHECK(ShaderSurfaceKeyHash{}(ka) != ShaderSurfaceKeyHash{}(kc));
  CHECK(quantize_scale(1.0f) == 1000u && quantize_scale(2.5f) == 2500u &&
        quantize_scale(-1.0f) == 1000u && quantize_scale(std::numeric_limits<float>::quiet_NaN()) == 1000u);

  // 2. Reflection-driven std140 packing matches Rust `ShaderReflection::pack_std140`.
  const auto ubytes = words_to_bytes(kRustUniformWords);
  const auto uview = ShaderUniformsView::decode(ubytes);
  CHECK(uview.has_value());
  if (!uview) return;

  const std::vector<ReflectedUniformSlot> slots = {
      {kBuiltinResolution, "iResolution", 0u, 8u, ReflectedUniformKind::Resolution},
      {kBuiltinTime, "iTime", 8u, 4u, ReflectedUniformKind::Time},
      {kBuiltinScale, "iScale", 12u, 4u, ReflectedUniformKind::Scale},
      {uniform_name_hash("uColorA"), "uColorA", 16u, 16u, ReflectedUniformKind::Vec4},
      {uniform_name_hash("uSpeed"), "uSpeed", 32u, 4u, ReflectedUniformKind::Float},
      {uniform_name_hash("uMode"), "uMode", 36u, 4u, ReflectedUniformKind::Int},
      {uniform_name_hash("uCenter"), "uCenter", 40u, 8u, ReflectedUniformKind::Vec2},
      {uniform_name_hash("uDir"), "uDir", 48u, 12u, ReflectedUniformKind::Vec3},
  };
  std::array<uint8_t, 64> buf{};
  buf.fill(0xAAu);
  const CustomUniformInputs inputs{
      .width = 128.0f,
      .height = 64.0f,
      .time_s = std::numeric_limits<float>::quiet_NaN(),  // sanitized -> 0.0f
      .scale = -2.0f,                                     // invalid -> 1.0f
      .uniforms = &*uview,
  };
  CHECK(pack_reflected_uniforms_std140(slots, 64u, inputs, std::span<uint8_t>(buf.data(), 32u)) == 0u);
  CHECK(pack_reflected_uniforms_std140(slots, 64u, inputs, buf) == 64u);

  const auto read_f32 = [&](size_t off) noexcept { return std::bit_cast<float>(nv_load_u32_le(buf.data() + off)); };
  CHECK(read_f32(0u) == 128.0f);
  CHECK(read_f32(4u) == 64.0f);
  CHECK(read_f32(8u) == 0.0f);
  CHECK(read_f32(12u) == 1.0f);
  CHECK(std::fabs(read_f32(16u) - 1.0f) < 1e-5f);           // uColorA.r = 255/255
  CHECK(std::fabs(read_f32(20u) - (64.0f / 255.0f)) < 1e-5f);  // uColorA.g
  CHECK(std::fabs(read_f32(24u) - (32.0f / 255.0f)) < 1e-5f);  // uColorA.b
  CHECK(std::fabs(read_f32(28u) - 1.0f) < 1e-5f);           // uColorA.a
  CHECK(read_f32(32u) == 1.75f);                            // uSpeed
  CHECK(static_cast<int32_t>(nv_load_u32_le(buf.data() + 36u)) == -7);  // uMode
  CHECK(read_f32(40u) == 0.3f && read_f32(44u) == 0.7f);    // uCenter
  CHECK(read_f32(48u) == 0.25f && read_f32(52u) == 0.5f && read_f32(56u) == 0.75f);  // uDir
  CHECK(nv_load_u32_le(buf.data() + 60u) == 0u);            // zero-padded tail

  // Canonical std140 packer produces 16-byte-aligned output with built-ins at offset 0.
  std::vector<uint8_t> canonical;
  const size_t packed = pack_custom_uniforms_std140(inputs, canonical);
  CHECK(packed >= 16u && (packed % 16u) == 0u && canonical.size() == packed);
  CHECK(std::bit_cast<float>(nv_load_u32_le(canonical.data() + 0u)) == 128.0f);
  CHECK(std::bit_cast<float>(nv_load_u32_le(canonical.data() + 12u)) == 1.0f);

  // 3. ShaderProgramCache hit / miss / negative cache / LRU eviction.
  int destroyed = 0;
  auto deleter = [&](int& handle) noexcept {
    if (handle != 0) {
      ++destroyed;
      handle = 0;
    }
  };
  {
    ShaderProgramCache<int, decltype(deleter)> pcache(2u, deleter);
    int* out = nullptr;
    CHECK(pcache.lookup(100u, &out) == ProgramCacheLookup::Miss && out == nullptr);
    CHECK(pcache.insert_compiled(100u, 10) != nullptr);
    pcache.insert_failed(200u);
    CHECK(pcache.size() == 2u);
    CHECK(pcache.lookup(200u, &out) == ProgramCacheLookup::Failed && out == nullptr);
    CHECK(pcache.lookup(100u, &out) == ProgramCacheLookup::Hit && out != nullptr && *out == 10);
    // Inserting 300u evicts LRU (200u, failed -> no destructor call).
    CHECK(pcache.insert_compiled(300u, 30) != nullptr);
    CHECK(destroyed == 0);
    CHECK(pcache.lookup(200u, &out) == ProgramCacheLookup::Miss);
    // Inserting 400u evicts 100u (compiled -> destructor called once).
    CHECK(pcache.insert_compiled(400u, 40) != nullptr);
    CHECK(destroyed == 1);
  }
  CHECK(destroyed == 3);  // 300u and 400u destroyed on scope exit.

  // 4. GLSL ES 3.00 -> Desktop Core 3.30 header adapter edge cases:
  //    - standard #version 300 es + standalone precision line
  //    - multiple precision directives on the same line + tab-separated precision\thighp
  //    - missing #version 300 es prepends #version 330 core\n
  //    - identifiers starting with "precision_" are preserved verbatim
  const std::string adapted = adapt_glsl_es300_for_desktop_core("#version 300 es\nprecision highp float;\nvoid main(){}");
  CHECK(adapted.starts_with("#version 330 core\n"));
  CHECK(adapted.find("precision highp float") == std::string::npos);
  CHECK(adapted.find("void main(){}") != std::string::npos);

  const std::string multi_prec = adapt_glsl_es300_for_desktop_core(
      "#version 300 es\n  precision\thighp float; precision mediump int; out vec4 fragColor;\n"
      "void main(){ float precision_val = 1.0; fragColor = vec4(precision_val); }");
  CHECK(multi_prec.starts_with("#version 330 core\n"));
  CHECK(multi_prec.find("highp") == std::string::npos);
  CHECK(multi_prec.find("mediump") == std::string::npos);
  CHECK(multi_prec.find("out vec4 fragColor;") != std::string::npos);
  CHECK(multi_prec.find("precision_val") != std::string::npos);

  const std::string no_ver = adapt_glsl_es300_for_desktop_core("precision\thighp float;\nvoid main(){}");
  CHECK(no_ver.starts_with("#version 330 core\n"));
  CHECK(no_ver.find("highp") == std::string::npos);
  CHECK(no_ver.find("void main(){}") != std::string::npos);

  // Built-in shader uniform guard helper.
  CHECK(is_builtin_shader_uniform("iResolution"));
  CHECK(is_builtin_shader_uniform("iTime"));
  CHECK(is_builtin_shader_uniform("iScale"));
  CHECK(!is_builtin_shader_uniform("uTint"));
  static_assert(noexcept(std::declval<ShaderProgramCache<int, decltype(deleter)>&>().insert_compiled(1u, 2)));
  static_assert(noexcept(std::declval<ShaderProgramCache<int, decltype(deleter)>&>().insert_failed(1u)));

  // 5. SPIR-V header inspection against Rust 6-target fixture.
  const auto src_bytes = words_to_bytes(kRustSourceWords);
  const auto src_view = ShaderSourceView::decode(src_bytes);
  CHECK(src_view.has_value());
  if (src_view) {
    const auto hdr = inspect_spirv_header(*src_view);
    CHECK(hdr.has_value() && hdr->version_major == 1u && hdr->version_minor == 3u && hdr->bound == 7u &&
          hdr->word_count == 7u);
  }

  // 6. Premultiplied readback conversions preserve premultiplied shader output without
  //    double-premultiplying, while defensively clamping malformed channels (`rgb <= a`).
  //    2x2 GL bottom-up image:
  //      y_gl=0 (bottom): valid premul (128, 64, 32, 128), malformed out-of-range (200, 100, 50, 128)
  //      y_gl=1 (top):    opaque blue  (10, 20, 240, 255), malformed transparent  (99, 88, 77, 0)
  const std::array<uint8_t, 16> gl_pixels = {
      128u, 64u, 32u, 128u,  200u, 100u, 50u, 128u,
      10u,  20u, 240u, 255u, 99u,  88u,  77u, 0u,
  };
  std::array<uint8_t, 24> qt_rgba{};    // stride 12 > 2*4
  std::array<uint8_t, 24> cairo_bgra{}; // stride 12 > 2*4
  flip_premultiplied_rgba_to_rgba_strided(gl_pixels.data(), 2u, 2u, qt_rgba.data(), 12u);
  flip_premultiplied_rgba_to_argb32_strided(gl_pixels.data(), 2u, 2u, cairo_bgra.data(), 12u);
  // Top row (y=0): opaque blue + clamped transparent (0,0,0,0).
  CHECK(qt_rgba[0] == 10u && qt_rgba[1] == 20u && qt_rgba[2] == 240u && qt_rgba[3] == 255u);
  CHECK(qt_rgba[4] == 0u && qt_rgba[5] == 0u && qt_rgba[6] == 0u && qt_rgba[7] == 0u);
  CHECK(cairo_bgra[0] == 240u && cairo_bgra[1] == 20u && cairo_bgra[2] == 10u && cairo_bgra[3] == 255u);
  CHECK(cairo_bgra[4] == 0u && cairo_bgra[5] == 0u && cairo_bgra[6] == 0u && cairo_bgra[7] == 0u);
  // Bottom row (y=1): semi-transparent premul (128, 64, 32, 128) survives intact (NOT 64, 32, 16!),
  // and malformed (200, 100, 50, 128) clamps R to 128 while preserving G=100, B=50.
  CHECK(qt_rgba[12] == 128u && qt_rgba[13] == 64u && qt_rgba[14] == 32u && qt_rgba[15] == 128u);
  CHECK(qt_rgba[16] == 128u && qt_rgba[17] == 100u && qt_rgba[18] == 50u && qt_rgba[19] == 128u);
  CHECK(cairo_bgra[12] == 32u && cairo_bgra[13] == 64u && cairo_bgra[14] == 128u && cairo_bgra[15] == 128u);
  CHECK(cairo_bgra[16] == 50u && cairo_bgra[17] == 100u && cairo_bgra[18] == 128u && cairo_bgra[19] == 128u);

  // Direct3D11 top-down strided BGRA copy preserves premultiplied pixels and clamps `b, g, r <= a`.
  const std::array<uint8_t, 24> d3d_src = {
      32u,  64u,  128u, 128u, 50u, 100u, 200u, 128u, 0xFFu, 0xFFu, 0xFFu, 0xFFu,
      240u, 20u,  10u,  255u, 77u, 88u,  99u,  0u,   0xFFu, 0xFFu, 0xFFu, 0xFFu,
  };
  std::array<uint8_t, 16> d2d_dst{};
  copy_premultiplied_bgra_strided(d3d_src.data(), 12u, 2u, 2u, d2d_dst.data(), 8u);
  CHECK(d2d_dst[0] == 32u && d2d_dst[1] == 64u && d2d_dst[2] == 128u && d2d_dst[3] == 128u);
  CHECK(d2d_dst[4] == 50u && d2d_dst[5] == 100u && d2d_dst[6] == 128u && d2d_dst[7] == 128u);
  CHECK(d2d_dst[8] == 240u && d2d_dst[9] == 20u && d2d_dst[10] == 10u && d2d_dst[11] == 255u);
  CHECK(d2d_dst[12] == 0u && d2d_dst[13] == 0u && d2d_dst[14] == 0u && d2d_dst[15] == 0u);

  // In-place premultiplied RGBA clamp (used on Metal readback) preserves valid premul & clamps overflow.
  std::array<uint8_t, 8> metal_rgba = {128u, 64u, 32u, 128u, 250u, 90u, 130u, 128u};
  clamp_premultiplied_rgba_in_place(metal_rgba.data(), 8u, 2u, 1u);
  CHECK(metal_rgba[0] == 128u && metal_rgba[1] == 64u && metal_rgba[2] == 32u && metal_rgba[3] == 128u);
  CHECK(metal_rgba[4] == 128u && metal_rgba[5] == 90u && metal_rgba[6] == 128u && metal_rgba[7] == 128u);
}

}  // namespace

int main() {
  test_uniforms_decode_and_lookup();
  test_uniforms_malformed_rejection();
  test_source_decode_and_validation();
  test_cpu_evaluator_parity_with_rust();
  test_row_and_surface_cache();
  test_paint_state_lifecycle_and_clock();
  test_source_hash_uniform_packer_and_program_cache();
  if (g_failures != 0) {
    std::fprintf(stderr, "nv_shader_core_test FAILED (%d failures)\n", g_failures);
    return EXIT_FAILURE;
  }
  std::printf("nv_shader_core_test PASSED\n");
  return EXIT_SUCCESS;
}
