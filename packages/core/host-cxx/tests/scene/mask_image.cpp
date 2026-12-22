// Unit and adversarial validation tests for `nv/host/mask_image.hpp`.
#include <bit>
#include <cmath>
#include <cstdint>
#include <limits>
#include <vector>

#include "nv/host/mask_image.hpp"
#include "../check.h"

namespace {

using namespace nv::host;

uint32_t fbits(float v) { return std::bit_cast<uint32_t>(v); }

uint32_t make_hdr(uint32_t tag, uint32_t mode) {
  return (tag & NV_MASK_IMAGE_TAG_MASK) | ((mode << NV_MASK_IMAGE_MODE_SHIFT) & NV_MASK_IMAGE_MODE_MASK);
}

std::vector<uint8_t> to_bytes(std::initializer_list<uint32_t> words) {
  std::vector<uint8_t> out(words.size() * 4u, 0u);
  size_t i = 0u;
  for (uint32_t w : words) {
    nv_store_u32_le(out.data() + i * 4u, w);
    ++i;
  }
  return out;
}

std::vector<uint8_t> encode_image_raw(uint32_t mode, std::string_view uri, uint8_t pad_byte = 0u) {
  const size_t uri_words = (uri.size() + 3u) / 4u;
  std::vector<uint8_t> out((NV_MASK_IMAGE_IMAGE_HDR_WORDS + uri_words) * 4u, pad_byte);
  nv_store_u32_le(out.data(), make_hdr(NV_MASK_IMAGE_TAG_IMAGE, mode));
  nv_store_u32_le(out.data() + 4u, static_cast<uint32_t>(uri.size()));
  for (size_t i = 0u; i < uri.size(); ++i) {
    out[8u + i] = static_cast<uint8_t>(uri[i]);
  }
  return out;
}

}  // namespace

int main() {
  // Linear (Alpha)
  const auto lin_b = to_bytes({
      make_hdr(NV_MASK_IMAGE_TAG_LINEAR, NV_MASK_MODE_ALPHA),
      fbits(180.0f),
      2u,
      fbits(0.25f), 0xFF000000u,
      fbits(1.0f), 0x00000000u,
  });
  const auto lin = decode_mask_image(lin_b);
  CHECK(lin.has_value());
  CHECK(lin->tag == NV_MASK_IMAGE_TAG_LINEAR);
  CHECK(lin->mode == NV_MASK_MODE_ALPHA);
  CHECK(!lin->is_luminance());
  CHECK(std::fabs(lin->angle_deg - 180.0f) < 1e-6f);
  CHECK(lin->stop_count == 2u);
  CHECK(std::fabs(lin->stop(0u).offset - 0.25f) < 1e-6f);
  CHECK(lin->stop(0u).rgba == 0xFF000000u);
  CHECK(lin->stop(1u).rgba == 0x00000000u);

  // Radial (Luminance, elliptical)
  const auto rad_b = to_bytes({
      make_hdr(NV_MASK_IMAGE_TAG_RADIAL, NV_MASK_MODE_LUMINANCE),
      fbits(0.5f), fbits(0.25f), fbits(1.2f), fbits(0.8f),
      2u,
      fbits(0.0f), 0xFFFFFFFFu,
      fbits(1.0f), 0xFF000000u,
  });
  const auto rad = decode_mask_image(rad_b);
  CHECK(rad.has_value());
  CHECK(rad->tag == NV_MASK_IMAGE_TAG_RADIAL);
  CHECK(rad->is_luminance());
  CHECK(std::fabs(rad->rx - 1.2f) < 1e-6f);
  CHECK(std::fabs(rad->ry - 0.8f) < 1e-6f);

  // Conic (off-box center allowed)
  const auto con_b = to_bytes({
      make_hdr(NV_MASK_IMAGE_TAG_CONIC, NV_MASK_MODE_ALPHA),
      fbits(-0.25f), fbits(1.5f), fbits(1.5707963f),
      2u,
      fbits(0.0f), 0xFF000000u,
      fbits(0.5f), 0x00000000u,
  });
  const auto con = decode_mask_image(con_b);
  CHECK(con.has_value());
  CHECK(con->tag == NV_MASK_IMAGE_TAG_CONIC);
  CHECK(std::fabs(con->cx - (-0.25f)) < 1e-6f);

  // Image (UTF-8 path + data: URI with ';')
  const auto img_b = encode_image_raw(NV_MASK_MODE_LUMINANCE, "data:image/svg+xml;base64,PHN2Zz4=");
  const auto img = decode_mask_image(img_b);
  CHECK(img.has_value());
  CHECK(img->tag == NV_MASK_IMAGE_TAG_IMAGE);
  CHECK(img->is_luminance());
  CHECK(img->uri == "data:image/svg+xml;base64,PHN2Zz4=");

  // BlendMode bounds
  CHECK(is_valid_blend_mode(NV_BLEND_MODE_NORMAL));
  CHECK(is_valid_blend_mode(NV_BLEND_MODE_PLUS_LIGHTER));
  CHECK(!is_valid_blend_mode(NV_OVERRIDE_MIX_BLEND_MODE_MAX + 1u));

  // Adversarial rejections
  const float nan = std::numeric_limits<float>::quiet_NaN();
  const float inf = std::numeric_limits<float>::infinity();
  CHECK(!decode_mask_image({}).has_value());
  const uint8_t unaligned[5] = {1, 0, 0, 0, 0};
  CHECK(!decode_mask_image(unaligned).has_value());
  CHECK(!decode_mask_image(to_bytes({0x00010000u | make_hdr(NV_MASK_IMAGE_TAG_LINEAR, 0u), fbits(0.0f), 2u, fbits(0.0f), 0u, fbits(1.0f), 0u})).has_value());
  CHECK(!decode_mask_image(to_bytes({make_hdr(NV_MASK_IMAGE_TAG_LINEAR, 2u), fbits(0.0f), 2u, fbits(0.0f), 0u, fbits(1.0f), 0u})).has_value());
  CHECK(!decode_mask_image(to_bytes({make_hdr(5u, 0u), fbits(0.0f), 2u, fbits(0.0f), 0u, fbits(1.0f), 0u})).has_value());
  CHECK(!decode_mask_image(to_bytes({make_hdr(NV_MASK_IMAGE_TAG_LINEAR, 0u), fbits(nan), 2u, fbits(0.0f), 0u, fbits(1.0f), 0u})).has_value());
  CHECK(!decode_mask_image(to_bytes({make_hdr(NV_MASK_IMAGE_TAG_RADIAL, 0u), fbits(0.5f), fbits(0.5f), fbits(-0.1f), fbits(1.0f), 2u, fbits(0.0f), 0u, fbits(1.0f), 0u})).has_value());
  CHECK(!decode_mask_image(to_bytes({make_hdr(NV_MASK_IMAGE_TAG_CONIC, 0u), fbits(inf), fbits(0.5f), fbits(0.0f), 2u, fbits(0.0f), 0u, fbits(1.0f), 0u})).has_value());
  CHECK(!decode_mask_image(to_bytes({make_hdr(NV_MASK_IMAGE_TAG_LINEAR, 0u), fbits(0.0f), 1u, fbits(0.0f), 0u})).has_value());
  CHECK(!decode_mask_image(to_bytes({make_hdr(NV_MASK_IMAGE_TAG_LINEAR, 0u), fbits(0.0f), 4097u})).has_value());
  CHECK(!decode_mask_image(to_bytes({make_hdr(NV_MASK_IMAGE_TAG_LINEAR, 0u), fbits(0.0f), 2u, fbits(0.7f), 0u, fbits(0.3f), 0u})).has_value());
  CHECK(!decode_mask_image(to_bytes({make_hdr(NV_MASK_IMAGE_TAG_LINEAR, 0u), fbits(0.0f), 2u, fbits(0.0f), 0u, fbits(1.1f), 0u})).has_value());
  CHECK(!decode_mask_image(to_bytes({make_hdr(NV_MASK_IMAGE_TAG_LINEAR, 0u), fbits(0.0f), 2u, fbits(0.0f), 0u, fbits(1.0f), 0u, 0u})).has_value());
  CHECK(!decode_mask_image(to_bytes({make_hdr(NV_MASK_IMAGE_TAG_IMAGE, 0u), 0u})).has_value());
  CHECK(!decode_mask_image(encode_image_raw(0u, "abc", 0xFFu)).has_value());
  auto bad_utf8 = encode_image_raw(0u, "abcd");
  bad_utf8[8] = 0xFFu;
  CHECK(!decode_mask_image(bad_utf8).has_value());
  CHECK(!decode_mask_image(encode_image_raw(0u, "/a)b.svg")).has_value());
  CHECK(!decode_mask_image(encode_image_raw(0u, "/a\"b.svg")).has_value());
  CHECK(!decode_mask_image(encode_image_raw(0u, "  JaVaScRiPt:alert(1)")).has_value());
  CHECK(!decode_mask_image(encode_image_raw(0u, "</style><script>")).has_value());
  CHECK(!decode_mask_image(encode_image_raw(0u, "\xEF\xBB\xBF" "javascript:alert(1)")).has_value());
  CHECK(!decode_mask_image(encode_image_raw(0u, "  \xEF\xBB\xBF/mask.png")).has_value());
  CHECK(!decode_mask_image(encode_image_raw(0u, "\xC2\xA0" "javascript:alert(1)")).has_value());
  CHECK(!decode_mask_image(encode_image_raw(0u, "   ")).has_value());
  CHECK(!decode_mask_image(encode_image_raw(0u, "data:text/html,<script>alert(1)</script>")).has_value());
  CHECK(!decode_mask_image(encode_image_raw(0u, "  DATA: text/html;base64,PHNjcmlwdD4=")).has_value());
  CHECK(!decode_mask_image(encode_image_raw(0u, "data:application/xhtml+xml,<svg/>")).has_value());
  return g_failures ? 1 : 0;
}
