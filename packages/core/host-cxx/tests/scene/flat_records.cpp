// The generated flat record readers (`nv_mask_image`, `nv_box_shadows`, `nv_filter_list`) against the
// verdicts and values of the Rust reader, plus the owned forms hosts keep across frames.
#define NV_HOST_TEST_DEFINE_GLOBAL_ALLOC_HOOKS 1

#include <algorithm>
#include <cstdio>
#include <limits>
#include <string>
#include <string_view>
#include <vector>

#include <nv/host/testing/alloc_counter.hpp>

#include "../check.h"
#include "../flat_record_vectors.generated.hpp"
#include "nv/host/core_resources.hpp"
#include "nv/host/filter_stages.hpp"
#include "nv/host/scene_nodes.hpp"

namespace {

using namespace nv::host;
namespace vectors = flat_record_vectors;

/// `HEX` or `HEX+HEX*N` (the second part N times).
std::vector<uint8_t> parse_blob(std::string_view text) {
  const auto hex = [](std::string_view s) {
    std::vector<uint8_t> out;
    for (size_t i = 0u; i + 1u < s.size(); i += 2u) {
      out.push_back(static_cast<uint8_t>(ascii_hex(s[i]) * 16 + ascii_hex(s[i + 1u])));
    }
    return out;
  };
  const size_t plus = text.find('+');
  std::vector<uint8_t> out = hex(text.substr(0u, plus));
  if (plus != std::string_view::npos) {
    const size_t star = text.find('*');
    const std::vector<uint8_t> unit = hex(text.substr(plus + 1u, star - plus - 1u));
    for (int n = std::stoi(std::string(text.substr(star + 1u))); n > 0; --n) out.insert(out.end(), unit.begin(), unit.end());
  }
  return out;
}

struct Vector {
  std::string_view name;
  std::vector<uint8_t> bytes;
  std::optional<vectors::Words> values;
};

Vector parse(std::string_view line) {
  const size_t a = line.find('|'), b = line.find('|', a + 1u);
  Vector v{line.substr(0u, a), parse_blob(line.substr(a + 1u, b - a - 1u)), std::nullopt};
  if (const std::string_view values = line.substr(b + 1u); values != "reject") {
    const std::vector<uint8_t> raw = parse_blob(values);
    v.values.emplace();
    for (size_t i = 0u; i < raw.size(); i += 4u) v.values->push_back(nv_load_u32_le(raw.data() + i));
  }
  return v;
}

void test_vectors() {
  for (const vectors::Record& record : vectors::kRecords) {
    CHECK(record.vectors.size() > 50u);
    for (const std::string_view line : record.vectors) {
      const Vector v = parse(line);
      const bool ok = record.read(v.bytes) == v.values;
      if (!ok) std::fprintf(stderr, "%.*s: %.*s\n", int(record.kind.size()), record.kind.data(), int(v.name.size()), v.name.data());
      CHECK(ok);
      // Records are read at any address.
      std::vector<uint8_t> shifted(v.bytes.size() + 1u);
      std::copy(v.bytes.begin(), v.bytes.end(), shifted.begin() + 1);
      CHECK(record.read(std::span<const uint8_t>(shifted).subspan(1u)) == v.values);
    }
  }
}

void test_kinds() {
  CHECK(kMaskImageKind == Key64::of("nv.res.mask_image"));
  CHECK(kBoxShadowsKind == Key64::of("nv.res.box_shadows"));
  CHECK(kFilterListKind == Key64::of("nv.res.filter_list"));
}

void test_zero_allocations() {
  std::vector<std::vector<uint8_t>> inputs;
  for (const vectors::Record& record : vectors::kRecords) {
    for (const std::string_view line : record.vectors) inputs.push_back(parse(line).bytes);
  }
  uint64_t seen = 0u;
  testing::AllocScope counter;
  for (const std::vector<uint8_t>& bytes : inputs) {
    if (const auto m = decode_mask_image(bytes)) {
      seen += m->uri.size();
      for (uint32_t i = 0u; i < m->stop_count; ++i) seen += m->stop(i).color;
    }
    if (const auto s = decode_box_shadows(bytes)) {
      for (uint32_t i = 0u; i < s->shadow_count; ++i) seen += s->shadow(i).color;
    }
    seen += read_filter_stages(bytes).count;
  }
  CHECK(counter.allocs() == 0u);
  CHECK(seen > 0u);
}

void test_owned_shadows() {
  const BoxShadow a{1.0f, 2.0f, 3.0f, 4.0f, 0x04030201u, false}, b{-1.0f, 0.0f, 8.0f, 0.0f, 7u, true};
  const std::vector<uint8_t> two = encode_box_shadows(std::vector<BoxShadow>{a, b});
  std::vector<BoxShadow> kept;
  CHECK(assign_box_shadows(kept, two) && kept.size() == 2u && kept[0] == a && kept[1] == b);
  {
    testing::AllocScope counter;
    CHECK(!assign_box_shadows(kept, two));  // unchanged content never allocates
    CHECK(counter.allocs() == 0u);
  }
  CHECK(assign_box_shadows(kept, encode_box_shadows(std::vector<BoxShadow>{a, a})) && kept[1] == a);
  // Beyond the bounds every host paints within: read as the bound, like Rust.
  const BoxShadow huge{1e9f, -1e9f, 1e6f, -1e30f, 7u, true};
  CHECK(assign_box_shadows(kept, encode_box_shadows(std::span(&huge, 1u))));
  CHECK(kept.size() == 1u && kept[0] == (BoxShadow{4096.0f, -4096.0f, 256.0f, -4096.0f, 7u, true}));
  // Malformed (here: a NaN offset) means no shadows, not a shadow at 0.
  const BoxShadow bad{std::numeric_limits<float>::quiet_NaN(), 0.0f, 1.0f, 0.0f, 7u, false};
  CHECK(assign_box_shadows(kept, encode_box_shadows(std::span(&bad, 1u))) && kept.empty());
  CHECK(!assign_box_shadows(kept, {}));
  // Items past the end read as zero.
  for (const uint32_t i : {2u, 1u << 31, ~0u}) CHECK(decode_box_shadows(two)->shadow(i) == BoxShadow{});
}

void test_blend_modes() {
  CHECK(is_valid_blend_mode(NV_BLEND_MODE_NORMAL) && is_valid_blend_mode(NV_BLEND_MODE_PLUS_LIGHTER));
  CHECK(!is_valid_blend_mode(NV_OVERRIDE_MIX_BLEND_MODE_MAX + 1u));
}

}  // namespace

int main() {
  test_vectors();
  test_kinds();
  test_zero_allocations();
  test_owned_shadows();
  test_blend_modes();
  return g_failures == 0 ? 0 : 1;
}
