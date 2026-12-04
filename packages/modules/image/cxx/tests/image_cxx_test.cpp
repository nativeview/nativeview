#include <array>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <string>
#include <unordered_map>
#include <vector>

#include <nve/generated/nve_tables.generated.h>
#include <nve/image/cache_guard.hpp>
#include <nve/image/image_cache_abi.h>
#include <nve/image/image_source.hpp>
#include <nve/image/nve_image_tables.generated.h>
#include <nve/image/paint_state.hpp>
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

void test_extract_base64_data_uri() {
  using nve::image::extract_base64_data_uri;

  assert(extract_base64_data_uri("data:image/png;base64,AAAA") == std::string_view("AAAA"));
  assert(extract_base64_data_uri("DATA:IMAGE/PNG;BASE64,QUFB") == std::string_view("QUFB"));
  assert(extract_base64_data_uri("data:image/jpeg;charset=utf-8;Base64,QVF=") ==
         std::string_view("QVF="));
  // Reject false `;base64,` match appearing after the first `,`.
  assert(!extract_base64_data_uri("data:image/svg+xml,<svg>;base64,AAAA").has_value());
  // Reject empty payload, empty subtype, missing comma/base64, or non-image scheme.
  assert(!extract_base64_data_uri("data:image/png;base64,").has_value());
  assert(!extract_base64_data_uri("data:image/;base64,AAAA").has_value());
  assert(!extract_base64_data_uri("data:image/png;base64").has_value());
  assert(!extract_base64_data_uri("data:image/png,AAAA").has_value());
  assert(!extract_base64_data_uri("data:text/plain;base64,AAAA").has_value());
  assert(!extract_base64_data_uri("https://example.com/a.png").has_value());
  assert(!extract_base64_data_uri("").has_value());
}

void pack_bits(uint32_t* row, NveFieldSpec f, uint32_t value) {
  const uint32_t mask = (f.bits == 32u) ? ~uint32_t{0u} : ((uint32_t{1u} << f.bits) - 1u);
  row[f.word] = (row[f.word] & ~(mask << f.shift)) | ((value & mask) << f.shift);
}

void pack_opt_color(uint32_t* row, NveFieldSpec f, std::optional<uint32_t> rgba) {
  if (rgba.has_value()) {
    row[f.word] |= (uint32_t{1u} << f.shift);
    row[f.val_word] = *rgba;
  } else {
    row[f.word] &= ~(uint32_t{1u} << f.shift);
    row[f.val_word] = 0u;
  }
}

struct FakeScene {
  static constexpr uint32_t kCap = 8u;
  std::array<NveNodeRow, kCap> rows{};
  std::array<NveLayoutRect, kCap> rects{};
  std::array<uint8_t, kCap> box_kinds{};
  std::array<uint8_t, kCap> top_layer{};
  std::array<uint8_t, kCap> focusable{};
  std::array<uint8_t, kCap * 16u> image_dest{};
  std::array<uint8_t, kCap * 4u> value_gen{};
  std::array<uint8_t, 4u> zero_scalar{};
  std::array<NveSceneFact, 7u> facts{};
  std::array<uint32_t, 1u> dir{0u};
  std::array<uint32_t, NVE_ROW_INDEX_PAGE_LEN> page{};
  std::vector<uint32_t> owners;
  std::vector<uint32_t> words;
  NveTableView tbl{};
  NveSceneView view{};

  FakeScene() {
    box_kinds.fill(NVE_BOX_KIND_BOX);
    top_layer.fill(NVE_TOP_LAYER_STATE_NONE);
    page.fill(0u);
    rows[0].flags = NVE_NODE_ROW_FLAG_LIVE;
    rows[0].generation = 1u;
  }

  uint32_t set_node(uint32_t idx, uint8_t flags = NVE_NODE_ROW_FLAG_LIVE,
                    uint8_t box_kind = NVE_BOX_KIND_BOX) {
    rows[idx].flags = flags;
    rows[idx].generation = 1u;
    box_kinds[idx] = box_kind;
    return nve::host::make_node_id(idx, 1u);
  }

  void set_image_row(uint32_t nid, uint32_t src_res, uint8_t fit, uint8_t sampling,
                     std::optional<uint32_t> tint) {
    const uint32_t idx = nve::host::node_index(nid);
    uint32_t r = 0u;
    if (page[idx] == 0u) {
      r = static_cast<uint32_t>(owners.size());
      owners.push_back(nid);
      words.resize(words.size() + NVE_TABLE_IMAGE_WORDS, 0u);
      page[idx] = r + 1u;
      rows[idx].table_set[0] = 1u;
    } else {
      r = page[idx] - 1u;
    }
    uint32_t* w = words.data() + static_cast<size_t>(r) * NVE_TABLE_IMAGE_WORDS;
    std::fill_n(w, NVE_TABLE_IMAGE_WORDS, 0u);
    pack_bits(w, NVE_TABLE_IMAGE_SRC, src_res);
    pack_bits(w, NVE_TABLE_IMAGE_FIT, fit);
    pack_bits(w, NVE_TABLE_IMAGE_SAMPLING, sampling);
    pack_opt_color(w, NVE_TABLE_IMAGE_TINT, tint);
  }

  void detach_image_row(uint32_t nid) {
    const uint32_t idx = nve::host::node_index(nid);
    page[idx] = 0u;
    rows[idx].table_set[0] = 0u;
  }

  nve::host::SceneReader open() {
    tbl = {};
    tbl.key_lo = static_cast<uint32_t>(NVE_TABLE_IMAGE_KEY);
    tbl.key_hi = static_cast<uint32_t>(NVE_TABLE_IMAGE_KEY >> 32u);
    tbl.slot = 0u;
    tbl.words = NVE_TABLE_IMAGE_WORDS;
    tbl.row_count = static_cast<uint32_t>(owners.size());
    tbl.rows = words.data();
    tbl.owners = owners.data();
    tbl.row_index_dir = dir.data();
    tbl.row_index_dir_len = 1u;
    tbl.row_index_pages = page.data();
    tbl.row_index_page_count = 1u;

    facts = {{
        {nve::host::SCENE_FACT_TOP_LAYER_STATES_ID, 1u, kCap, top_layer.data()},
        {nve::host::SCENE_FACT_CLOSE_TARGET_ID, 4u, 1u, zero_scalar.data()},
        {nve::host::SCENE_FACT_TOPMOST_MODAL_ID, 4u, 1u, zero_scalar.data()},
        {nve::host::SCENE_FACT_BOX_KINDS_ID, 1u, kCap, box_kinds.data()},
        {nve::host::SCENE_FACT_FOCUSABLE_ID, 1u, kCap, focusable.data()},
        {nve::host::SCENE_FACT_IMAGE_DEST_RECT_ID, 16u, kCap, image_dest.data()},
        {nve::host::SCENE_FACT_VALUE_GENERATION_ID, 4u, kCap, value_gen.data()},
    }};
    view = {};
    view.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
    view.frame_id = 1u;
    view.scene_epoch = 1u;
    view.node_capacity = kCap;
    view.rows = rows.data();
    view.rects = rects.data();
    view.table_count = 1u;
    view.tables = &tbl;
    view.fact_count = static_cast<uint32_t>(facts.size());
    view.facts = facts.data();

    auto opened = nve::host::SceneReader::open(&view);
    assert(opened.has_value());
    return *opened;
  }
};

void test_image_paint_state() {
  using namespace nve::image;
  namespace h = nve::host;

  FakeScene f;
  const uint32_t n1 = f.set_node(1u);
  const uint32_t n2 = f.set_node(2u);
  const uint32_t n_inline = f.set_node(3u, NVE_NODE_ROW_FLAG_LIVE | NVE_NODE_ROW_FLAG_INLINE);
  const uint32_t n_contents = f.set_node(4u, NVE_NODE_ROW_FLAG_LIVE, NVE_BOX_KIND_CONTENTS);

  std::unordered_map<uint32_t, std::vector<uint8_t>> res_map;
  const std::string long_url = "https://example.com/" + std::string(160u, 'x') + ".png";
  const std::vector<uint8_t> bytes_a(256u, 0xABu);
  const std::vector<uint8_t> bytes_b(64u, 0xCDu);
  res_map[10u] = encode_image_url(long_url);
  res_map[11u] = encode_image_bytes(bytes_a);
  res_map[12u] = encode_image_url("file:///tmp/short.png");

  const h::ResourceLookup lookup{
      [](void* ctx, uint32_t id, h::Key64 kind) noexcept -> std::span<const uint8_t> {
        if (kind != kImageSrcKind) return {};
        auto* m = static_cast<std::unordered_map<uint32_t, std::vector<uint8_t>>*>(ctx);
        const auto it = m->find(id);
        return it == m->end() ? std::span<const uint8_t>{} : std::span<const uint8_t>(it->second);
      },
      &res_map,
  };

  struct Log {
    std::vector<uint32_t> dropped;
    std::vector<std::pair<uint32_t, ChangeFlags>> updated;
    std::vector<uint32_t> invalidated;
  } log;

  const h::PaintInvalidator inv{
      [](void* ctx, uint32_t nid) noexcept { static_cast<Log*>(ctx)->invalidated.push_back(nid); },
      &log,
  };
  const auto on_drop = [](void* ctx, uint32_t nid) noexcept {
    static_cast<Log*>(ctx)->dropped.push_back(nid);
  };
  const auto on_update = [](void* ctx, uint32_t nid, const ImagePaintState::Entry&,
                            ChangeFlags flags) {
    static_cast<Log*>(ctx)->updated.emplace_back(nid, flags);
  };

  h::ResourceUsers users;
  h::ResourceBinder binder(users, 0u);
  ImagePaintState state;

  auto run_batch = [&](std::span<const uint32_t> dirty, std::span<const uint32_t> detached,
                       std::span<const uint32_t> res_dirty, bool full) {
    log = {};
    const h::SceneReader scene = f.open();
    const auto tbl = scene.table(0u);
    assert(tbl.has_value());
    state.prepare_batch(scene, *tbl, dirty, detached, res_dirty, binder, lookup, inv, full,
                        on_drop, &log, on_update, &log);
  };

  // 1. Insert URL node: zero URL double-storage (`cache_key` stays empty, `cache_key_view()` == url).
  f.set_image_row(n1, 10u, NVE_IMAGE_FIT_CONTAIN, NVE_IMAGE_SAMPLING_LINEAR, std::nullopt);
  f.set_image_row(n2, 11u, NVE_IMAGE_FIT_COVER, NVE_IMAGE_SAMPLING_AUTO, 0xFF112233u);
  f.set_image_row(n_inline, 10u, NVE_IMAGE_FIT_COVER, NVE_IMAGE_SAMPLING_AUTO, std::nullopt);
  f.set_image_row(n_contents, 10u, NVE_IMAGE_FIT_COVER, NVE_IMAGE_SAMPLING_AUTO, std::nullopt);
  const uint32_t init_dirty[] = {n1, n2, n_inline, n_contents};
  run_batch(init_dirty, {}, {}, false);

  const auto* e1 = state.find(n1);
  assert(e1 != nullptr && !e1->empty() && e1->is_url && e1->url == long_url);
  assert(e1->cache_key.empty());  // zero URL double-storage
  assert(e1->cache_key_view() == long_url);
  assert(e1->fit == NVE_IMAGE_FIT_CONTAIN && e1->sampling == NVE_IMAGE_SAMPLING_LINEAR);
  const auto* e2 = state.find(n2);
  assert(e2 != nullptr && !e2->empty() && !e2->is_url && e2->url.empty());
  assert(e2->cache_key_view() == image_cache_key(ImageSource::from_encoded(bytes_a)));
  assert(e2->tint == 0xFF112233u);
  // Inline and display:contents nodes are not live owners.
  assert(state.find(n_inline) == nullptr && state.find(n_contents) == nullptr);
  assert(log.updated.size() == 2u);
  assert(log.updated[0].first == n1 &&
         log.updated[0].second == (ChangeFlags::Source | ChangeFlags::Props));
  assert(log.updated[1].first == n2 &&
         log.updated[1].second == (ChangeFlags::Source | ChangeFlags::Props | ChangeFlags::Tint));

  // 2. Unchanged dirty owner -> no callback, no invalidation.
  const uint32_t d1[] = {n1};
  run_batch(d1, {}, {}, false);
  assert(log.updated.empty() && log.invalidated.empty());

  // 3. Tint-only update -> ChangeFlags::Tint only (not Source, not Props).
  f.set_image_row(n1, 10u, NVE_IMAGE_FIT_CONTAIN, NVE_IMAGE_SAMPLING_LINEAR, 0xFF00FF00u);
  run_batch(d1, {}, {}, false);
  assert(log.updated.size() == 1u && log.updated[0].second == ChangeFlags::Tint);
  assert(log.invalidated.size() == 1u && log.invalidated[0] == n1);

  // 4. Fit/sampling-only update -> ChangeFlags::Props only (not Source, not Tint).
  f.set_image_row(n1, 10u, NVE_IMAGE_FIT_FILL, NVE_IMAGE_SAMPLING_NEAREST, 0xFF00FF00u);
  run_batch(d1, {}, {}, false);
  assert(log.updated.size() == 1u && log.updated[0].second == ChangeFlags::Props);

  // 5. Source transition URL -> EncodedBytes releases old long URL capacity.
  const size_t sso_cap = std::string().capacity();
  assert(state.find(n1)->url.capacity() > sso_cap);
  f.set_image_row(n1, 11u, NVE_IMAGE_FIT_FILL, NVE_IMAGE_SAMPLING_NEAREST, 0xFF00FF00u);
  run_batch(d1, {}, {}, false);
  assert(log.updated.size() == 1u && log.updated[0].second == ChangeFlags::Source);
  assert(!state.find(n1)->is_url && state.find(n1)->url.empty());
  assert(state.find(n1)->url.capacity() <= sso_cap);
  assert(state.find(n1)->encoded == bytes_a);

  // 6. Resource-dirty republish on same resource id re-reads bytes and updates cache_key.
  res_map[11u] = encode_image_bytes(bytes_b);
  run_batch({}, {}, d1, false);
  assert(log.updated.size() == 1u && log.updated[0].second == ChangeFlags::Source);
  assert(state.find(n1)->encoded == bytes_b);
  assert(state.find(n1)->cache_key_view() == image_cache_key(ImageSource::from_encoded(bytes_b)));

  // 7. Source transition EncodedBytes -> URL releases encoded vector capacity & clears cache_key.
  f.set_image_row(n1, 12u, NVE_IMAGE_FIT_FILL, NVE_IMAGE_SAMPLING_NEAREST, 0xFF00FF00u);
  run_batch(d1, {}, {}, false);
  assert(state.find(n1)->is_url && state.find(n1)->encoded.empty());
  assert(state.find(n1)->encoded.capacity() == 0u && state.find(n1)->cache_key.empty());
  assert(state.find(n1)->cache_key_view() == "file:///tmp/short.png");

  // 8. Clearing to missing/empty resource drops source & releases buffers.
  f.set_image_row(n1, 0u, NVE_IMAGE_FIT_FILL, NVE_IMAGE_SAMPLING_NEAREST, 0xFF00FF00u);
  run_batch(d1, {}, {}, false);
  assert(log.updated.size() == 1u && log.updated[0].second == ChangeFlags::Source);
  assert(state.find(n1)->empty() && !state.find(n1)->has_source);

  // 9. `full == true` prunes nodes that became display:contents or inline or detached.
  f.box_kinds[2u] = NVE_BOX_KIND_CONTENTS;
  run_batch({}, {}, {}, true);
  assert(state.find(n2) == nullptr && state.find(n1) != nullptr);
  assert(log.dropped.size() == 1u && log.dropped[0] == n2);
  assert(log.invalidated.size() == 1u && log.invalidated[0] == n2);

  // 10. Explicit `detached_owners` drops entry and invalidates.
  run_batch({}, d1, {}, false);
  assert(state.find(n1) == nullptr);
  assert(log.dropped.size() == 1u && log.dropped[0] == n1);
}

}  // namespace

int main() {
  test_generated_abi_and_table_coexistence();
  test_image_source_codec();
  test_extract_base64_data_uri();
  test_image_paint_state();
  std::puts("nve_image_cxx_test: ok");
  return 0;
}
