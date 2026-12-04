#include <cassert>
#include <cstdint>
#include <cstdio>
#include <string>
#include <vector>

#include <nve/generated/nve_tables.generated.h>
#include <nve/image/image_cache_abi.h>
#include <nve/image/image_source.hpp>
#include <nve/image/nve_image_tables.generated.h>
#include <nve/media_fit/placement.hpp>

namespace {

void test_generated_abi_and_table_coexistence() {
  static_assert(NVE_IMAGE_LOOKUP_MISS == 0);
  static_assert(NVE_IMAGE_LOOKUP_HIT == 1);
  static_assert(NVE_IMAGE_LOOKUP_IN_FLIGHT == 2);
  static_assert(NVE_IMAGE_LOOKUP_FAILED_BACKOFF == 3);
  static_assert(NVE_IMAGE_LOOKUP_INVALID == 4);
  static_assert(NVE_MEMORY_PRESSURE_MODERATE == 1);
  static_assert(NVE_MEMORY_PRESSURE_BACKGROUND == 2);
  static_assert(NVE_MEMORY_PRESSURE_CRITICAL == 3);

  static_assert(NVE_TABLE_IMAGE_WORDS == 7u);
  static_assert(NVE_TABLE_IMAGE_DENSE == 0);
  static_assert(nve::image::kImageSrcKind.value == NVE_TABLE_IMAGE_SRC_RESOURCE_KIND);
  static_assert(nve::image::kImageSrcKind == nve::host::Key64::of("nve.res.image_src"));

  static_assert(NVE_IMAGE_FIT_COVER == 0u);
  static_assert(NVE_IMAGE_FIT_SCALE_DOWN == 4u);
  static_assert(NVE_IMAGE_SAMPLING_AUTO == 0u);
  static_assert(NVE_IMAGE_SAMPLING_HIGH == 3u);

  NveImageLookupResult res{};
  res.status = NVE_IMAGE_LOOKUP_HIT;
  res.bucket = 256u;
  res.generation = 1u;
  res.width = 64u;
  res.height = 64u;
  res.user_handle = 0x1234u;
  assert(res.status == NVE_IMAGE_LOOKUP_HIT);
  assert(res.user_handle == 0x1234u);
}

void test_image_source_codec() {
  using namespace nve::image;

  // URL roundtrip.
  const auto url_wire = encode_image_url("https://example.com/a.png");
  assert(!url_wire.empty());
  const auto dec_url = decode_image_src(url_wire);
  assert(dec_url.has_value());
  assert(dec_url->is_url());
  assert(dec_url->url == "https://example.com/a.png");
  assert(image_cache_key(*dec_url) == "https://example.com/a.png");

  // Empty URL vs empty encoded bytes: both valid and have distinct cache keys.
  const auto empty_url_wire = encode_image_url("");
  assert(empty_url_wire.size() == 8u);
  const auto empty_url = decode_image_src(empty_url_wire);
  assert(empty_url.has_value() && empty_url->is_url() && empty_url->url.empty());

  const std::vector<uint8_t> empty_vec;
  const auto empty_bytes_wire = encode_image_bytes(empty_vec);
  assert(empty_bytes_wire.size() == 8u);
  const auto empty_bytes = decode_image_src(empty_bytes_wire);
  assert(empty_bytes.has_value() && empty_bytes->is_encoded_bytes() && empty_bytes->encoded.empty());
  assert(image_cache_key(*empty_url).empty());
  assert(image_cache_key(*empty_bytes) == "bytes:ef46db3751d8e999:0");
  assert(image_cache_key(*empty_url) != image_cache_key(*empty_bytes));

  // Encoded bytes roundtrip + exact XXH64 cache key.
  const std::vector<uint8_t> png_prefix = {0x89u, 0x50u, 0x4Eu, 0x47u, 0x0Du};
  const auto bytes_wire = encode_image_bytes(png_prefix);
  const auto dec_bytes = decode_image_src(bytes_wire);
  assert(dec_bytes.has_value() && dec_bytes->is_encoded_bytes());
  assert(dec_bytes->encoded.size() == png_prefix.size());
  char expected_key[48];
  std::snprintf(expected_key, sizeof(expected_key), "bytes:%016llx:5",
                static_cast<unsigned long long>(nve::host::xxh64(png_prefix)));
  assert(image_cache_key(*dec_bytes) == expected_key);

  // Non-zero padding on URLs and bytes rejected.
  auto bad_url_pad = url_wire;
  bad_url_pad.back() = 0x01u;
  assert(!decode_image_src(bad_url_pad).has_value());
  auto bad_bytes_pad = bytes_wire;
  bad_bytes_pad.back() = 0x01u;
  assert(!decode_image_src(bad_bytes_pad).has_value());

  // Unknown tag, invalid UTF-8, unaligned, truncated, trailing.
  auto bad_tag = bytes_wire;
  bad_tag[0] = 2u;
  assert(!decode_image_src(bad_tag).has_value());
  std::vector<uint8_t> bad_utf8 = {0, 0, 0, 0, 2, 0, 0, 0, 0xFFu, 0xFEu, 0, 0};
  assert(!decode_image_src(bad_utf8).has_value());
  std::vector<uint8_t> unaligned(9u, 0u);
  assert(!decode_image_src(unaligned).has_value());
  std::vector<uint8_t> truncated(4u, 0u);
  assert(!decode_image_src(truncated).has_value());
  auto trailing = url_wire;
  trailing.resize(trailing.size() + 4u, 0u);
  assert(!decode_image_src(trailing).has_value());

  // Overflow (`0xFFFF_FFFF`) and length-cap guards on decode and encode.
  std::vector<uint8_t> overflow_hdr = {1, 0, 0, 0, 0xFFu, 0xFFu, 0xFFu, 0xFFu};
  assert(!decode_image_src(overflow_hdr).has_value());
  std::vector<uint8_t> over_url_hdr = {0, 0, 0, 0, 0x01u, 0x00u, 0x04u, 0x00u};
  assert(!decode_image_src(over_url_hdr).has_value());
  std::vector<uint8_t> over_img_hdr = {1, 0, 0, 0, 0x01u, 0x00u, 0x00u, 0x02u};
  assert(!decode_image_src(over_img_hdr).has_value());

  std::string huge_url(kMaxImageUrlBytes + 1u, 'a');
  assert(encode_image_url(huge_url).empty());
}

}  // namespace

int main() {
  test_generated_abi_and_table_coexistence();
  test_image_source_codec();
  std::puts("nve_image_cxx_test: ok");
  return 0;
}
