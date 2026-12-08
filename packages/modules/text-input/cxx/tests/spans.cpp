// Comprehensive C++20 unit tests for `nv.res.text_input_spans` decoding, UTF-8/UTF-16 clamping,
// monotonic offset mapping, password suppression, and `TextInputSpansCache` resource binding.
#include <nv/text_input/spans.hpp>
#include <nv/text_input/state.hpp>

#include <nv/host/utf16.hpp>
#include <nv/host/xxh64.hpp>

#include <array>
#include <cassert>
#include <cstdint>
#include <cstring>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace {

using namespace nv::text_input;

std::vector<uint8_t> encode_spans_words(std::span<const TextInputSpan> spans) {
  return encode_text_input_spans(spans);
}

void test_decode_valid_and_malformed() {
  // Empty span list (0 spans) is valid with canonical empty-payload xxh64 hash.
  const std::vector<uint8_t> empty_bytes = encode_spans_words({});
  const auto empty_dec = decode_text_input_spans(empty_bytes);
  assert(empty_dec.has_value());
  assert(empty_dec->content_hash == nv::host::xxh64(std::span<const uint8_t>{}, kTextInputSpansKind.value));
  assert(empty_dec->spans.empty());

  // Multi-span payload with all flags, RGBA channels, and weights.
  const TextInputSpan items[2] = {
      TextInputSpan{
          .start_byte = 0u,
          .end_byte = 4u,
          .color_rgba = 0xFF112233u,
          .background_rgba = 0x80445566u,
          .font_weight = 700u,
          .flags = NV_TEXT_INPUT_SPAN_FLAG_ITALIC | NV_TEXT_INPUT_SPAN_FLAG_MONOSPACE,
      },
      TextInputSpan{
          .start_byte = 4u,
          .end_byte = 9u,
          .color_rgba = 0x00FF0000u,  // alpha == 0 -> has_color() == false
          .background_rgba = 0u,
          .font_weight = 1000u,
          .flags = NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE | NV_TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH,
      },
  };
  const std::vector<uint8_t> valid = encode_spans_words(items);
  const auto dec = decode_text_input_spans(valid);
  assert(dec.has_value() && dec->spans.size() == 2u);
  assert(dec->content_hash ==
         nv::host::xxh64(std::span<const uint8_t>(valid).subspan(kSpansHeaderWords * sizeof(uint32_t)),
                         kTextInputSpansKind.value));
  assert(dec->spans[0].has_color() && dec->spans[0].has_background() && dec->spans[0].has_style());
  assert(span_rgba_r(dec->spans[0].color_rgba) == 0x33u);
  assert(span_rgba_g(dec->spans[0].color_rgba) == 0x22u);
  assert(span_rgba_b(dec->spans[0].color_rgba) == 0x11u);
  assert(span_rgba_a(dec->spans[0].color_rgba) == 0xFFu);
  assert(dec->spans[0].italic() && dec->spans[0].monospace());
  assert(!dec->spans[0].underline() && !dec->spans[0].strikethrough());
  assert(!dec->spans[1].has_color() && !dec->spans[1].has_background() && dec->spans[1].has_style());
  assert(dec->spans[1].underline() && dec->spans[1].strikethrough() && dec->spans[1].font_weight == 1000u);

  // Tampered hash rejected (even when structural invariants hold).
  std::vector<uint8_t> bad_hash = valid;
  bad_hash[4u] ^= 0x80u;
  assert(!decode_text_input_spans(bad_hash).has_value());
  std::vector<uint8_t> bad_payload = valid;
  bad_payload.back() ^= 0x01u;
  assert(!decode_text_input_spans(bad_payload).has_value());

  // Unaligned byte length rejected.
  assert(!decode_text_input_spans(std::span<const uint8_t>(valid).subspan(0u, valid.size() - 1u)).has_value());
  // Too short (< 3 words) rejected.
  assert(!decode_text_input_spans(std::span<const uint8_t>(valid).subspan(0u, 8u)).has_value());
  // Trailing extra word rejected.
  std::vector<uint8_t> extra = valid;
  extra.resize(extra.size() + 4u, 0u);
  assert(!decode_text_input_spans(extra).has_value());

  // Count > NV_MAX_TEXT_INPUT_SPANS rejected.
  const uint32_t over_cap[3] = {NV_MAX_TEXT_INPUT_SPANS + 1u, 0u, 0u};
  assert(!decode_text_input_spans(std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(over_cap), sizeof(over_cap)))
              .has_value());

  // Empty span (start == end) rejected.
  const TextInputSpan empty_span[1] = {TextInputSpan{.start_byte = 3u, .end_byte = 3u}};
  assert(!decode_text_input_spans(encode_spans_words(empty_span)).has_value());

  // Inverted span (start > end) rejected.
  const TextInputSpan inverted[1] = {TextInputSpan{.start_byte = 5u, .end_byte = 2u}};
  assert(!decode_text_input_spans(encode_spans_words(inverted)).has_value());

  // Overlapping spans rejected.
  const TextInputSpan overlap[2] = {
      TextInputSpan{.start_byte = 0u, .end_byte = 6u},
      TextInputSpan{.start_byte = 5u, .end_byte = 9u},
  };
  assert(!decode_text_input_spans(encode_spans_words(overlap)).has_value());

  // Out-of-order spans rejected.
  const TextInputSpan reversed[2] = {
      TextInputSpan{.start_byte = 6u, .end_byte = 9u},
      TextInputSpan{.start_byte = 0u, .end_byte = 4u},
  };
  assert(!decode_text_input_spans(encode_spans_words(reversed)).has_value());

  // Font weight > 1000 rejected.
  const TextInputSpan bad_weight[1] = {TextInputSpan{.start_byte = 0u, .end_byte = 3u, .font_weight = 1001u}};
  assert(!decode_text_input_spans(encode_spans_words(bad_weight)).has_value());

  // Unknown flag bit rejected.
  const TextInputSpan bad_flags[1] = {TextInputSpan{.start_byte = 0u, .end_byte = 3u, .flags = 0x0010u}};
  assert(!decode_text_input_spans(encode_spans_words(bad_flags)).has_value());
}

void test_utf8_and_utf16_clamping_multibyte() {
  // Layout of `text`:
  //   "a"          -> bytes [0, 1),  chars [0, 1), utf16 [0, 1)
  //   "\xD9\x85"   -> Arabic Meem (2 bytes: [1, 3), char [1, 2), utf16 [1, 2))
  //   "\xE6\xBC\xA2" -> CJK Han   (3 bytes: [3, 6), char [2, 3), utf16 [2, 3))
  //   "\xF0\x9F\x9A\x80" -> Rocket emoji (4 bytes: [6, 10), char [3, 4), utf16 [3, 5))
  //   "z"          -> bytes [10, 11), chars [4, 5), utf16 [5, 6)
  const std::string text = "a\xD9\x85\xE6\xBC\xA2\xF0\x9F\x9A\x80z";
  assert(text.size() == 11u);
  const auto u16_full = nv::host::utf8_to_utf16(text);
  assert(u16_full.has_value() && u16_full->size() == 6u);

  // Exact boundaries.
  assert((clamp_span_to_utf8(text, 0u, 11u) == std::pair<uint32_t, uint32_t>{0u, 11u}));
  assert((clamp_span_to_utf16(text, 0u, 11u) == std::pair<uint32_t, uint32_t>{0u, 6u}));
  assert((clamp_span_to_utf16(text, 6u, 10u) == std::pair<uint32_t, uint32_t>{3u, 5u}));  // surrogate pair
  assert((clamp_span_to_utf16(text, 10u, 11u) == std::pair<uint32_t, uint32_t>{5u, 6u}));

  // Mid-codepoint start rounds UP, mid-codepoint end rounds DOWN (matches Rust `clamp_span_to_text`).
  // Start inside Arabic [1,3) at 2 -> rounds up to 3; end inside emoji [6,10) at 8 -> rounds down to 6.
  assert((clamp_span_to_utf8(text, 2u, 8u) == std::pair<uint32_t, uint32_t>{3u, 6u}));
  assert((clamp_span_to_utf16(text, 2u, 8u) == std::pair<uint32_t, uint32_t>{2u, 3u}));

  // Range strictly inside a single multibyte codepoint collapses to nullopt.
  assert(!clamp_span_to_utf8(text, 7u, 9u).has_value());
  assert(!clamp_span_to_utf16(text, 7u, 9u).has_value());

  // Out-of-bounds end clamps to text.size(); out-of-bounds start yields nullopt.
  assert((clamp_span_to_utf8(text, 6u, 999u) == std::pair<uint32_t, uint32_t>{6u, 11u}));
  assert((clamp_span_to_utf16(text, 6u, 999u) == std::pair<uint32_t, uint32_t>{3u, 6u}));
  assert(!clamp_span_to_utf8(text, 11u, 20u).has_value());
  assert(!clamp_span_to_utf8("", 0u, 5u).has_value());
  assert(!clamp_span_to_utf8(text, 4u, 4u).has_value());

  // `Utf8OffsetCursor` tracks exact `(byte_pos, char_pos, utf16_pos)` monotonically.
  Utf8OffsetCursor cur(text);
  cur.advance_to_byte(1u);
  assert(cur.byte_pos == 1u && cur.char_pos == 1u && cur.utf16_pos == 1u);
  cur.advance_to_byte(3u);
  assert(cur.byte_pos == 3u && cur.char_pos == 2u && cur.utf16_pos == 2u);
  cur.advance_to_byte(6u);
  assert(cur.byte_pos == 6u && cur.char_pos == 3u && cur.utf16_pos == 3u);
  cur.advance_to_byte(10u);
  assert(cur.byte_pos == 10u && cur.char_pos == 4u && cur.utf16_pos == 5u);
  cur.advance_to_byte(11u);
  assert(cur.byte_pos == 11u && cur.char_pos == 5u && cur.utf16_pos == 6u);

  // `map_spans_to_utf16` skips unstyled spans and maps styled ones in one pass.
  const TextInputSpan spans[3] = {
      TextInputSpan{.start_byte = 0u, .end_byte = 3u, .color_rgba = 0xFF0000FFu},
      TextInputSpan{.start_byte = 3u, .end_byte = 6u},  // unstyled -> skipped
      TextInputSpan{.start_byte = 6u, .end_byte = 11u, .flags = NV_TEXT_INPUT_SPAN_FLAG_ITALIC},
  };
  const std::vector<Utf16SpanRange> mapped = map_spans_to_utf16(text, spans);
  assert(mapped.size() == 2u);
  assert(mapped[0].start_u16 == 0u && mapped[0].end_u16 == 2u && mapped[0].style.color_rgba == 0xFF0000FFu);
  assert(mapped[1].start_u16 == 3u && mapped[1].end_u16 == 6u && mapped[1].style.italic());

  // CRLF-normalized mapping: `\r\n` advances 2 UTF-8 bytes / 1 UTF-16 unit, matching `QPlainTextEdit`/`RICHEDIT50W`.
  // "ab\r\n🚀\r\ncd":
  //   "ab" = [0,2) u16 [0,2)
  //   "\r\n" = [2,4) u16 [2,3)
  //   "🚀" = [4,8) u16 [3,5)
  //   "\r\n" = [8,10) u16 [5,6)
  //   "cd" = [10,12) u16 [6,8)
  const std::string crlf_text = "ab\r\n\xF0\x9F\x9A\x80\r\ncd";
  assert(equals_crlf_normalized(crlf_text, "ab\n\xF0\x9F\x9A\x80\ncd"));
  assert(!equals_crlf_normalized(crlf_text, "ab\n\xF0\x9F\x9A\x80\nce"));
  const TextInputSpan crlf_spans[3] = {
      TextInputSpan{.start_byte = 0u, .end_byte = 2u, .font_weight = 700u},
      TextInputSpan{.start_byte = 4u, .end_byte = 8u, .flags = NV_TEXT_INPUT_SPAN_FLAG_ITALIC},
      TextInputSpan{.start_byte = 10u, .end_byte = 12u, .flags = NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE},
  };
  const std::vector<Utf16SpanRange> crlf_mapped = map_spans_to_utf16(crlf_text, crlf_spans, /*crlf_normalized=*/true);
  assert(crlf_mapped.size() == 3u);
  assert(crlf_mapped[0].start_u16 == 0u && crlf_mapped[0].end_u16 == 2u);
  assert(crlf_mapped[1].start_u16 == 3u && crlf_mapped[1].end_u16 == 5u);
  assert(crlf_mapped[2].start_u16 == 6u && crlf_mapped[2].end_u16 == 8u);
}

void test_snapshot_resolve_password_suppression_and_cache() {
  static_assert(kTextInputSpansKind == nv::host::Key64::of("nv.res.text_input_spans"));

  const TextInputSpan s1[1] = {
      TextInputSpan{.start_byte = 0u, .end_byte = 5u, .color_rgba = 0xFF0000FFu, .font_weight = 700u}};
  const TextInputSpan s2[1] = {
      TextInputSpan{.start_byte = 1u, .end_byte = 4u, .background_rgba = 0xFF00FFFFu, .flags = NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE}};
  std::unordered_map<uint32_t, std::pair<nv::host::Key64, std::vector<uint8_t>>> res_map;
  const std::vector<uint8_t> s1_bytes = encode_spans_words(s1);
  const std::vector<uint8_t> s2_bytes = encode_spans_words(s2);
  const uint64_t h1 = nv::host::xxh64(std::span<const uint8_t>(s1_bytes).subspan(kSpansHeaderWords * sizeof(uint32_t)),
                                      kTextInputSpansKind.value);
  const uint64_t h2 = nv::host::xxh64(std::span<const uint8_t>(s2_bytes).subspan(kSpansHeaderWords * sizeof(uint32_t)),
                                      kTextInputSpansKind.value);
  res_map[77u] = {kTextInputSpansKind, s1_bytes};
  res_map[88u] = {nv::host::Key64::of("nv.res.wrong_kind"), s1_bytes};

  struct FakeGuard {
    struct Res {
      nv::host::Key64 kind;
      std::span<const uint8_t> bytes;
    };
    const std::unordered_map<uint32_t, std::pair<nv::host::Key64, std::vector<uint8_t>>>* map = nullptr;
    std::optional<Res> resource(uint32_t id) const noexcept {
      const auto it = map->find(id);
      if (it == map->end()) return std::nullopt;
      return Res{it->second.first, it->second.second};
    }
  };
  const FakeGuard guard{&res_map};
  const nv::host::ResourceLookup lookup{
      [](void* ctx, uint32_t id, nv::host::Key64 kind) noexcept -> std::span<const uint8_t> {
        const auto* m = static_cast<const decltype(res_map)*>(ctx);
        const auto it = m->find(id);
        return (it != m->end() && it->second.first == kind) ? std::span<const uint8_t>(it->second.second)
                                                            : std::span<const uint8_t>{};
      },
      &res_map,
  };

  TextInputSnapshot snap;
  snap.value = "hello";
  snap.spans_res = 77u;

  // Normal input resolves cleanly via both `ResourceLookup` and guard overloads.
  const auto r1 = resolve_text_input_spans(snap, lookup);
  const auto r2 = resolve_text_input_spans(snap, &guard);
  assert(r1.has_value() && r2.has_value() && *r1 == *r2 && r1->content_hash == h1);

  // `secure = true` or `InputKind::Password` strictly suppresses spans.
  snap.secure = true;
  assert(!resolve_text_input_spans(snap, lookup).has_value());
  assert(!resolve_text_input_spans(snap, &guard).has_value());
  snap.secure = false;
  snap.input_kind = NV_INPUT_KIND_PASSWORD;
  assert(!resolve_text_input_spans(snap, lookup).has_value());
  snap.input_kind = NV_INPUT_KIND_TEXT;

  // Wrong resource kind or id == 0 returns nullopt.
  snap.spans_res = 88u;
  assert(!resolve_text_input_spans(snap, lookup).has_value());
  snap.spans_res = 0u;
  assert(!resolve_text_input_spans(snap, lookup).has_value());

  // Build synthetic scene with 2 nodes (node 1 normal with spans_res=77, node 2 password with spans_res=77)
  // to test `read_text_input_snapshot` + `TextInputSpansCache` + `ResourceBinder` dirty invalidation.
  std::array<uint32_t, 2u * NV_TABLE_TEXT_INPUT_WORDS> words{};
  for (size_t r = 0u; r < 2u; ++r) {
    std::memcpy(words.data() + r * NV_TABLE_TEXT_INPUT_WORDS, NV_TABLE_TEXT_INPUT_DEFAULTS,
                NV_TABLE_TEXT_INPUT_WORDS * sizeof(uint32_t));
  }
  words[0u * NV_TABLE_TEXT_INPUT_WORDS + NV_TABLE_TEXT_INPUT_SPANS.word] = 77u;
  words[1u * NV_TABLE_TEXT_INPUT_WORDS + NV_TABLE_TEXT_INPUT_SPANS.word] = 77u;
  words[1u * NV_TABLE_TEXT_INPUT_WORDS + NV_TABLE_TEXT_INPUT_SECURE.word] = 1u;

  const uint32_t row_index_dir[1] = {0u};
  std::array<uint32_t, NV_ROW_INDEX_PAGE_LEN> row_index_pages{};
  row_index_pages[1u] = 1u;
  row_index_pages[2u] = 2u;
  const uint32_t owners[2] = {1u, 2u};

  NvTableView tv{};
  tv.key_lo = static_cast<uint32_t>(NV_TABLE_TEXT_INPUT_KEY & 0xFFFFFFFFu);
  tv.key_hi = static_cast<uint32_t>(NV_TABLE_TEXT_INPUT_KEY >> 32u);
  tv.slot = 0u;
  tv.words = NV_TABLE_TEXT_INPUT_WORDS;
  tv.row_count = 2u;
  tv.rows = words.data();
  tv.owners = owners;
  tv.row_index_dir = row_index_dir;
  tv.row_index_dir_len = 1u;
  tv.row_index_pages = row_index_pages.data();
  tv.row_index_page_count = 1u;

  NvNodeRow rows[3]{};
  NvLayoutRect rects[3]{};
  for (uint32_t i = 1u; i <= 2u; ++i) {
    rows[i].flags = NV_NODE_ROW_FLAG_LIVE;
    rows[i].primary_slot = 0u;
    rows[i].table_set[0] = 1u;
  }
  NvSceneView sv{};
  sv.schema_hash = NV_RUNTIME_SCHEMA_HASH;
  sv.node_capacity = 3u;
  sv.rows = rows;
  sv.rects = rects;
  sv.tables = &tv;
  sv.table_count = 1u;
  nv::host::SceneFactsTable facts{};
  facts.top_layer_states.assign(sv.node_capacity, 0u);
  facts.bind(sv);

  const auto reader = nv::host::SceneReader::open(&sv);
  assert(reader.has_value());
  const auto tbl = reader->find_table(nv::host::Key64{NV_TABLE_TEXT_INPUT_KEY});
  assert(tbl.has_value());

  TextInputSnapshot snap1, snap2;
  assert(read_text_input_snapshot(*reader, *tbl, 1u, snap1) && snap1.spans_res == 77u && !snap1.effective_secure());
  assert(read_text_input_snapshot(*reader, *tbl, 2u, snap2) && snap2.spans_res == 77u && snap2.effective_secure());

  nv::host::ResourceUsers users;
  users.reserve_views(3u);
  nv::host::ResourceBinder binder(users, 0u);
  TextInputSpansCache cache;
  const uint32_t dirty_all[2] = {1u, 2u};
  cache.prepare_batch(*reader, *tbl, dirty_all, {}, {}, binder, lookup, true);

  // Node 1 decoded & subscribed; Node 2 (secure) strictly suppressed.
  const DecodedTextInputSpans* d1 = cache.find(1u);
  assert(d1 != nullptr && d1->content_hash == h1 && d1->spans.size() == 1u);
  assert(cache.find(2u) == nullptr);

  // Mutate resource 77 in-place and deliver via `resource_dirty_owners`.
  res_map[77u] = {kTextInputSpansKind, s2_bytes};
  const uint32_t res_dirty[1] = {1u};
  cache.prepare_batch(*reader, *tbl, {}, {}, res_dirty, binder, lookup, false);
  const DecodedTextInputSpans* d1_next = cache.find(1u);
  assert(d1_next != nullptr && d1_next->content_hash == h2 && d1_next->spans[0].underline());

  // Detaching node 1 drops its cached spans cleanly.
  const uint32_t detached[1] = {1u};
  cache.prepare_batch(*reader, *tbl, {}, detached, {}, binder, lookup, false);
  assert(cache.find(1u) == nullptr);
}

}  // namespace

void test_text_input_spans_suite() {
  test_decode_valid_and_malformed();
  test_utf8_and_utf16_clamping_multibyte();
  test_snapshot_resolve_password_suppression_and_cache();
}
