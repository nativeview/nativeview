// `OwnedEvents` (64-byte-aligned `NvEvent` + flat byte arena + `NV0V` v2 wire codec) and
// `HostSession::pump`'s outbound event path: deep copy + out-of-bounds span sanitization, inline
// and split UTF-8 key packing, custom events, `NV0V` v2 wire round-trip and rejection of malformed
// frames, zero C++ allocations (counting both default and C++17 aligned `operator new`) for a
// reused buffer and for a steady-state `pump`, and a sink that destroys its session under ASan.
#include <algorithm>
#include <array>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <memory>
#include <new>
#include <span>
#include <string>
#include <string_view>
#include <type_traits>
#include <vector>

#include "../check.h"
#include "nv/host/bin_codec.hpp"
#include "nv/host/drag_events.hpp"
#include "nv/host/session.hpp"
#include "nv/host/owned_events.hpp"

// --- Counting global allocator (this test binary only; counts both default and aligned new) -----
namespace {
thread_local bool g_counting = false;
thread_local size_t g_allocs = 0u;

void* aligned_alloc_compat(size_t align, size_t n) {
  const size_t a = align < sizeof(void*) ? sizeof(void*) : align;
  const size_t sz = n != 0u ? n : a;
#if defined(_WIN32)
  return _aligned_malloc(sz, a);
#else
  void* p = nullptr;
  return posix_memalign(&p, a, sz) == 0 ? p : nullptr;
#endif
}
void aligned_free_compat(void* p) noexcept {
#if defined(_WIN32)
  _aligned_free(p);
#else
  std::free(p);
#endif
}
}  // namespace

void* operator new(std::size_t n) {
  if (g_counting) ++g_allocs;
  if (void* p = std::malloc(n != 0u ? n : 1u)) return p;
  throw std::bad_alloc();
}
void operator delete(void* p) noexcept { std::free(p); }
void operator delete(void* p, std::size_t) noexcept { std::free(p); }
void* operator new(std::size_t n, std::align_val_t al) {
  if (g_counting) ++g_allocs;
  if (void* p = aligned_alloc_compat(static_cast<size_t>(al), n)) return p;
  throw std::bad_alloc();
}
void operator delete(void* p, std::align_val_t) noexcept { aligned_free_compat(p); }
void operator delete(void* p, std::size_t, std::align_val_t) noexcept { aligned_free_compat(p); }

namespace {

using namespace nv::host;

/// C++ allocations made while running `fn`.
template <class Fn>
size_t allocations(Fn&& fn) {
  g_allocs = 0u;
  g_counting = true;
  fn();
  g_counting = false;
  return g_allocs;
}

void test_owned_events_builders_and_copy() {
  OwnedEvents src;
  CHECK(src.push_press(1u, 7u, 100u, 12.5f, 24.0f));
  CHECK(src.push_key(1u, 8u, 101u, NV_INTERACTION_EVENT_KEY_DOWN, "ArrowUp", "ArrowUp",
                     NV_EVENT_FLAG_MOD_SHIFT, 38u));
  // > 16 B key exercises the `KEY_SPLIT_BYTES` arena path with multi-byte UTF-8.
  const std::string long_key = "MediaTrackNext\xC3\xA9""123";
  CHECK(long_key.size() > NV_EVENT_INLINE_KEY_CAP);
  CHECK(src.push_key(1u, 9u, 102u, NV_INTERACTION_EVENT_KEY_UP, long_key, "MediaTrackNext",
                     NV_EVENT_FLAG_MOD_META, 176u));
  constexpr uint64_t kSampleTable = xxh64("nv.test.sample");
  CHECK(src.push_table_event_text(kSampleTable, 1u, 10u, 103u, 0u, "h\xC3\xA9llo"));
  const std::array<uint8_t, 4> payload{9u, 8u, 7u, 6u};
  CHECK(src.push_custom(1u, 11u, 104u, "analytics.click", payload));
  CHECK(src.push_custom(1u, 12u, 105u, "close", {}, NV_EVENT_FLAG_NO_BUBBLE | NV_EVENT_FLAG_UTF8_BYTES));
  // Invalid UTF-8 is rejected before touching the slabs.
  CHECK(!src.push_table_event_text(kSampleTable, 1u, 10u, 105u, 0u, std::string_view("\xFF", 1u)));
  CHECK(!src.push_key(1u, 10u, 106u, NV_INTERACTION_EVENT_KEY_DOWN, std::string_view("\xC0\xAF", 2u)));
  CHECK(!src.push_custom(1u, 10u, 107u, std::string_view("\xED\xA0\x80", 3u), payload));

  const NvEventBatch src_batch = src.batch();
  CHECK(validate_event_batch(src_batch));
  CHECK(reinterpret_cast<uintptr_t>(src_batch.events) % NV_EVENT_ALIGN == 0u);

  OwnedEvents owned;
  owned.assign(src_batch);
  src.clear();  // owned must not alias `src`

  const auto check = [&](const OwnedEvents& o) {
    const NvEventBatch b = o.batch();
    CHECK(o.size() == 6u && validate_event_batch(b));
    CHECK(reinterpret_cast<uintptr_t>(b.events) % NV_EVENT_ALIGN == 0u);
    CHECK(is_interaction_event(b.events[0], NV_INTERACTION_EVENT_PRESS));
    CHECK(event_payload_f32(b.events[0], 0u) == 12.5f && event_payload_f32(b.events[0], 1u) == 24.0f);
    CHECK(is_interaction_event(b.events[1], NV_INTERACTION_EVENT_KEY_DOWN));
    CHECK((b.events[1].flags & NV_EVENT_FLAG_INLINE_KEY_UTF8) != 0u);
    CHECK(event_key(b.events[1], b) == "ArrowUp" && event_code(b.events[1], b) == "ArrowUp");
    CHECK(event_text(b.events[1], b).empty());  // inline key physical code never leaks as text()
    CHECK(is_interaction_event(b.events[2], NV_INTERACTION_EVENT_KEY_UP));
    CHECK((b.events[2].flags & NV_EVENT_FLAG_KEY_SPLIT_BYTES) != 0u);
    CHECK(event_key(b.events[2], b) == long_key && event_code(b.events[2], b) == "MediaTrackNext");
    CHECK(event_text(b.events[2], b).empty());
    CHECK(b.events[3].table == kSampleTable && b.events[3].event == 0u);
    CHECK(event_text(b.events[3], b) == "h\xC3\xA9llo");
    CHECK(is_custom_event(b.events[4]) && event_bubbles(b.events[4]) &&
          event_custom_name(b.events[4], b) == "analytics.click");
    const std::span<const uint8_t> d = event_custom_data(b.events[4], b);
    CHECK(d.size() == 4u && d[0] == 9u && d[3] == 6u);
    CHECK(is_custom_event(b.events[5]) && !event_bubbles(b.events[5]) &&
          b.events[5].flags == (NV_EVENT_FLAG_NO_BUBBLE | NV_EVENT_FLAG_CUSTOM_NAMED) &&
          event_custom_name(b.events[5], b) == "close" && event_custom_data(b.events[5], b).empty());
  };
  check(owned);

  // Moves keep the exact 64-byte-aligned slab pointer.
  const NvEvent* before = owned.events().data();
  OwnedEvents moved(std::move(owned));
  CHECK(moved.events().data() == before);
  check(moved);
  OwnedEvents assigned;
  assigned = std::move(moved);
  check(assigned);
  static_assert(std::is_nothrow_move_constructible_v<OwnedEvents> && std::is_nothrow_move_assignable_v<OwnedEvents>);

  // Hostile batch: NULL with non-zero counts, or out-of-bounds event byte span -> sanitized.
  assigned.assign(NvEventBatch{nullptr, nullptr, 5u, 9u});
  CHECK(assigned.empty());
  alignas(NV_EVENT_ALIGN) NvEvent oob{};
  oob.table = kSampleTable;
  oob.flags = NV_EVENT_FLAG_UTF8_BYTES;
  oob.bytes = RawEventBytes{4u, 20u};
  const std::array<uint8_t, 6> small_arena{'a', 'b', 'c', 'd', 'e', 'f'};
  assigned.assign(NvEventBatch{&oob, small_arena.data(), 1u, static_cast<uint32_t>(small_arena.size())});
  CHECK(assigned.size() == 1u && assigned.events()[0].bytes.len == 0u &&
        event_text(assigned.events()[0], assigned.batch()).empty());
}

/// `NV0V` v2 wire round-trip and hostile-frame rejection (magic, version, truncation, trailing,
/// conflicting flags, invalid UTF-8 in inline/split/custom/text payloads).
void test_raw_pointer_samples() {
  OwnedEvents src;
  CHECK(src.push_pointer(2u, 8u, 1u, NV_INTERACTION_EVENT_POINTER_DOWN, 1.0f, 2.0f, 9u, NV_EVENT_FLAG_RAW_POINTER, 1u,
                         NV_POINTER_TYPE_TOUCH, true));
  const NvPointerExt ext{0.5f, 0.0f, 30.0f, -10.0f, 90.0f, 4.0f, 6.0f, 99u};
  const std::array<NvPointerSample, 2> samples{NvPointerSample{1u, 1.0f, 2.0f, 0.25f, 0u},
                                               NvPointerSample{2u, 3.0f, 4.0f, 0.5f, 0u}};
  CHECK(src.push_pointer_raw(2u, 2u, NV_INTERACTION_EVENT_POINTER_MOVE, 5.0f, 6.0f, 4u, 0u, 1u, NV_POINTER_TYPE_PEN,
                             &ext, samples));
  CHECK(src.push_pointer_raw(2u, 3u, NV_INTERACTION_EVENT_POINTER_CANCEL, 0.0f, 0.0f, NV_POINTER_ID_ALL,
                             NV_EVENT_FLAG_POINTER_EXT));
  std::array<NvPointerSample, NV_POINTER_MAX_COALESCED + 1u> too_many{};
  CHECK(!src.push_pointer_raw(2u, 4u, NV_INTERACTION_EVENT_POINTER_MOVE, 0.0f, 0.0f, 4u, 0u, 0u, 0u, &ext, too_many));
  const std::optional<OwnedEvents> dec = OwnedEvents::decode_wire(src.to_wire_bytes());
  CHECK(dec.has_value() && dec->size() == 3u);
  if (!dec) return;
  const NvEventBatch b = dec->batch();
  CHECK(b.events[0].node == 8u && event_pointer_is_primary(b.events[0]) && !event_is_raw_pointer(b.events[0]));
  CHECK(event_pointer_type(b.events[0]) == NV_POINTER_TYPE_TOUCH);
  CHECK(b.events[1].node == 0u && event_is_raw_pointer(b.events[1]) && !event_pointer_is_primary(b.events[1]));
  CHECK(event_bytes(b.events[1], b).size() == NV_POINTER_EXT_SIZE + 2u * NV_POINTER_SAMPLE_SIZE);
  const std::optional<NvPointerExt> got = event_pointer_ext(b.events[1], b);
  CHECK(got.has_value() && got->pressure == 0.5f && got->tilt_y == -10.0f && got->coalesced_count == 2u);
  CHECK(b.events[2].payload[2] == NV_POINTER_ID_ALL && event_is_raw_pointer(b.events[2]));
  CHECK(!event_pointer_ext(b.events[2], b).has_value() && (b.events[2].flags & NV_EVENT_FLAG_POINTER_EXT) == 0u);
}

/// Scrub samples (`push_pointer_scrub`) name a node or, without one, a host-owned row.
void test_scrub_samples() {
  OwnedEvents src;
  CHECK(src.push_pointer_scrub(2u, 1u, NV_INTERACTION_EVENT_POINTER_MOVE, 1.0f, 2.0f, 4u, NV_POINTER_TYPE_TOUCH, 7u, 9u));
  CHECK(src.push_pointer_scrub(2u, 2u, NV_INTERACTION_EVENT_POINTER_UP, 1.0f, 2.0f, 4u, NV_POINTER_TYPE_TOUCH, 0u, 9u));
  const std::span<const NvEvent> ev(src.batch().events, src.batch().event_count);
  CHECK(ev.size() == 2u && ev[0].flags == NV_EVENT_FLAG_SCRUB && ev[1].flags == NV_EVENT_FLAG_SCRUB);
  CHECK(ev[0].node == 7u && ev[0].payload[4] == 0u && ev[1].node == 0u && ev[1].payload[4] == 9u);
}

/// Raw trackpad samples (`push_trackpad_raw`): modifiers only, `RAW_POINTER`, payload
/// `[x, y, delta, phase, 0, 0]`; every sample Rust ingress would reject is refused.
void test_raw_trackpad_samples() {
  OwnedEvents src;
  CHECK(src.push_trackpad_raw(2u, 5u, NV_INTERACTION_EVENT_MAGNIFY, 10.0f, 20.0f, 1.25f, NV_TRACKPAD_PHASE_BEGAN,
                              NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_UTF8_BYTES | NV_EVENT_FLAG_POINTER_EXT));
  CHECK(src.push_trackpad_raw(2u, 6u, NV_INTERACTION_EVENT_ROTATE, 1.0f, 2.0f, -0.5f, NV_TRACKPAD_PHASE_ENDED));
  CHECK(src.push_trackpad_raw(2u, 7u, NV_INTERACTION_EVENT_ROTATE, 1.0f, 2.0f, 0.0f, NV_TRACKPAD_PHASE_CHANGED));
  const float nan = std::numeric_limits<float>::quiet_NaN();
  CHECK(!src.push_trackpad_raw(2u, 8u, NV_INTERACTION_EVENT_MAGNIFY, 0.0f, 0.0f, 0.0f, NV_TRACKPAD_PHASE_BEGAN));
  CHECK(!src.push_trackpad_raw(2u, 8u, NV_INTERACTION_EVENT_MAGNIFY, 0.0f, 0.0f, -1.0f, NV_TRACKPAD_PHASE_BEGAN));
  CHECK(!src.push_trackpad_raw(2u, 8u, NV_INTERACTION_EVENT_ROTATE, nan, 0.0f, 0.1f, NV_TRACKPAD_PHASE_BEGAN));
  CHECK(!src.push_trackpad_raw(2u, 8u, NV_INTERACTION_EVENT_ROTATE, 0.0f, 0.0f, nan, NV_TRACKPAD_PHASE_BEGAN));
  CHECK(!src.push_trackpad_raw(2u, 8u, NV_INTERACTION_EVENT_WHEEL, 0.0f, 0.0f, 1.0f, NV_TRACKPAD_PHASE_BEGAN));
  CHECK(!src.push_trackpad_raw(2u, 8u, NV_INTERACTION_EVENT_ROTATE, 0.0f, 0.0f, 1.0f, 4u));
  volatile int negative = -1;  // a negative phase word from a C caller (MSVC's `int` enums)
  CHECK(!src.push_trackpad_raw(2u, 8u, NV_INTERACTION_EVENT_ROTATE, 0.0f, 0.0f, 1.0f, static_cast<uint32_t>(negative)));
  const std::optional<OwnedEvents> dec = OwnedEvents::decode_wire(src.to_wire_bytes());
  CHECK(dec.has_value() && dec->size() == 3u);
  if (!dec) return;
  const NvEventBatch b = dec->batch();
  const NvEvent& m = b.events[0];
  CHECK(m.node == 0u && m.event == NV_INTERACTION_EVENT_MAGNIFY && m.flags == (NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_RAW_POINTER));
  CHECK(std::bit_cast<float>(m.payload[0]) == 10.0f && std::bit_cast<float>(m.payload[1]) == 20.0f);
  CHECK(std::bit_cast<float>(m.payload[2]) == 1.25f && m.payload[3] == NV_TRACKPAD_PHASE_BEGAN);
  CHECK(m.payload[4] == 0u && m.payload[5] == 0u && m.bytes.len == 0u);
  CHECK(b.events[1].event == NV_INTERACTION_EVENT_ROTATE && std::bit_cast<float>(b.events[1].payload[2]) == -0.5f);
  CHECK(b.events[1].payload[3] == NV_TRACKPAD_PHASE_ENDED && b.events[1].flags == NV_EVENT_FLAG_RAW_POINTER);
}

void test_nv0v_v2_wire_codec() {
  OwnedEvents src;
  CHECK(src.push_press(2u, 3u, 55u, 1.0f, 2.0f));
  CHECK(src.push_key(2u, 4u, 56u, NV_INTERACTION_EVENT_KEY_DOWN, "Enter", "Enter", 0u, 13u));
  CHECK(src.push_key(2u, 5u, 57u, NV_INTERACTION_EVENT_KEY_UP, "VeryLongCustomKeyName", "CodeX", 0u, 0u));
  CHECK(src.push_table_event_text(xxh64("nv.test.sample"), 2u, 6u, 58u, 0u, "caf\xC3\xA9"));
  const std::array<uint8_t, 3> raw_data{1u, 2u, 3u};
  CHECK(src.push_custom(2u, 7u, 59u, "ping", raw_data));
  CHECK(src.push_pointer(2u, 8u, 60u, NV_INTERACTION_EVENT_POINTER_DOWN, 11.5f, 22.5f, 9u,
                         NV_EVENT_FLAG_CAPTURE | (2u << NV_EVENT_FLAG_BUTTON_SHIFT), 0x0005u, 2u));
  CHECK(src.push_scroll_snap(2u, 9u, 61u, 320.0f, 0.0f, 960.0f, 200.0f));

  const std::vector<uint8_t> wire = src.to_wire_bytes();
  CHECK(wire.size() == kEventWireHeaderSize + 7u * NV_EVENT_SIZE + src.bytes().size());
  CHECK(wire[0] == 'N' && wire[1] == 'V' && wire[2] == '0' && wire[3] == 'V');
  CHECK(nv_load_u16_le(wire.data() + 4u) == 2u);

  const std::optional<OwnedEvents> dec = OwnedEvents::decode_wire(wire);
  CHECK(dec.has_value() && dec->size() == 7u);
  if (dec) {
    const NvEventBatch b = dec->batch();
    CHECK(event_key(b.events[1], b) == "Enter" && event_code(b.events[1], b) == "Enter");
    CHECK(event_key(b.events[2], b) == "VeryLongCustomKeyName" && event_code(b.events[2], b) == "CodeX");
    CHECK(event_text(b.events[3], b) == "caf\xC3\xA9");
    CHECK(event_custom_name(b.events[4], b) == "ping" && event_custom_data(b.events[4], b).size() == 3u);
    CHECK(is_interaction_event(b.events[5], NV_INTERACTION_EVENT_POINTER_DOWN));
    CHECK(event_payload_f32(b.events[5], 0u) == 11.5f && event_payload_f32(b.events[5], 1u) == 22.5f);
    CHECK(b.events[5].payload[2] == 9u && event_pointer_buttons(b.events[5]) == 0x0005u &&
          event_pointer_type(b.events[5]) == 2u);
    CHECK(is_scroll_event(b.events[6], NV_SCROLL_EVENT_SNAP));
    CHECK(event_payload_f32(b.events[6], 0u) == 320.0f && event_payload_f32(b.events[6], 1u) == 0.0f &&
          event_payload_f32(b.events[6], 2u) == 960.0f && event_payload_f32(b.events[6], 3u) == 200.0f);
  }

  // `EventFactory::scroll_snap` & `scroll_prepare` match `OwnedEvents::push_scroll_*`.
  {
    const EventFactory f{2u};
    const NvEvent snap = f.scroll_snap(9u, 320.0f, 0.0f, 960.0f, 200.0f);
    CHECK(is_scroll_event(snap, NV_SCROLL_EVENT_SNAP) && snap.surface == 2u && snap.node == 9u);
    CHECK(event_payload_f32(snap, 0u) == 320.0f && event_payload_f32(snap, 1u) == 0.0f &&
          event_payload_f32(snap, 2u) == 960.0f && event_payload_f32(snap, 3u) == 200.0f);
    const NvEvent prep = f.scroll_prepare(9u, 0.0f, 600.0f, 400.0f, 900.0f);
    CHECK(is_scroll_event(prep, NV_SCROLL_EVENT_PREPARE) && prep.surface == 2u && prep.node == 9u);
    CHECK(event_payload_f32(prep, 0u) == 0.0f && event_payload_f32(prep, 1u) == 600.0f &&
          event_payload_f32(prep, 2u) == 400.0f && event_payload_f32(prep, 3u) == 900.0f);
    OwnedEvents prep_src;
    CHECK(prep_src.push_scroll_prepare(2u, 9u, 62u, 0.0f, 600.0f, 400.0f, 900.0f));
    const auto prep_dec = OwnedEvents::decode_wire(prep_src.to_wire_bytes());
    CHECK(prep_dec.has_value() && prep_dec->size() == 1u);
    if (prep_dec) {
      const NvEvent& e = prep_dec->events()[0];
      CHECK(is_scroll_event(e, NV_SCROLL_EVENT_PREPARE) && e.surface == 2u && e.node == 9u && e.timestamp == 62u);
      CHECK(event_payload_f32(e, 0u) == 0.0f && event_payload_f32(e, 1u) == 600.0f &&
            event_payload_f32(e, 2u) == 400.0f && event_payload_f32(e, 3u) == 900.0f);
    }
  }

  // Every truncated prefix and trailing byte must fail.
  for (size_t cut = 0u; cut < wire.size(); ++cut) {
    CHECK(!OwnedEvents::decode_wire(std::span<const uint8_t>(wire.data(), cut)).has_value());
  }
  std::vector<uint8_t> trailing = wire;
  trailing.push_back(0u);
  CHECK(!OwnedEvents::decode_wire(trailing).has_value());

  // Wrong magic / version v1 rejected.
  std::vector<uint8_t> bad_magic = wire;
  bad_magic[3] = 'X';
  CHECK(!OwnedEvents::decode_wire(bad_magic).has_value());
  std::vector<uint8_t> v1 = wire;
  v1[4] = 1u;
  CHECK(!OwnedEvents::decode_wire(v1).has_value());

  // Conflicting framing flags rejected.
  std::vector<uint8_t> conflict = wire;
  const uint32_t bad_flags = NV_EVENT_FLAG_INLINE_KEY_UTF8 | NV_EVENT_FLAG_KEY_SPLIT_BYTES;
  nv_store_u32_le(conflict.data() + kEventWireHeaderSize + 28u, bad_flags);
  CHECK(!OwnedEvents::decode_wire(conflict).has_value());

  // Invalid UTF-8 in text arena rejected.
  std::vector<uint8_t> bad_utf8 = wire;
  const size_t arena_off = kEventWireHeaderSize + 7u * NV_EVENT_SIZE;
  const size_t text_off = src.events()[3].bytes.offset;
  bad_utf8[arena_off + text_off] = 0xFFu;
  CHECK(!OwnedEvents::decode_wire(bad_utf8).has_value());

  // Handle canonicalization (`0x01000000` -> `0`) on wire decode & push, and `CUSTOM_NAMED | UTF8_BYTES`
  // never leaks through `event_text()`.
  {
    OwnedEvents single;
    const std::string_view payload_txt = "data";
    CHECK(single.push_custom(0x01000000u, 0x01000000u, 7u, "ping",
                             std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(payload_txt.data()),
                                                      payload_txt.size())));
    CHECK(single.events()[0].surface == 0u && single.events()[0].node == 0u);
    std::vector<uint8_t> raw = single.to_wire_bytes();
    nv_store_u32_le(raw.data() + kEventWireHeaderSize + 16u, 0x01000000u);  // surface
    nv_store_u32_le(raw.data() + kEventWireHeaderSize + 20u, 0x01000000u);  // node
    nv_store_u32_le(raw.data() + kEventWireHeaderSize + 28u, NV_EVENT_FLAG_CUSTOM_NAMED | NV_EVENT_FLAG_UTF8_BYTES);
    const auto decoded = OwnedEvents::decode_wire(raw);
    CHECK(decoded.has_value() && decoded->size() == 1u);
    if (decoded) {
      const NvEventBatch db = decoded->batch();
      CHECK(db.events[0].surface == 0u && db.events[0].node == 0u);
      CHECK(event_text(db.events[0], db).empty());
      CHECK(event_custom_name(db.events[0], db) == "ping" && event_custom_data(db.events[0], db).size() == 4u);
    }
  }
}

/// A reused `OwnedEvents` allocates nothing once its slabs are sized.
void test_owned_events_reuse_allocates_nothing() {
  OwnedEvents src;
  for (uint32_t i = 0u; i < 3u; ++i) {
    CHECK(src.push_custom(1u, i + 1u, i, "evt", std::span<const uint8_t>(reinterpret_cast<const uint8_t*>("payload"), 7u)));
  }
  OwnedEvents owned;
  owned.assign(src.batch());  // sizes both slabs
  CHECK(allocations([&] {
          for (int i = 0; i < 100; ++i) {
            NvEventBatch sub = src.batch();
            sub.event_count = 1u + static_cast<uint32_t>(i % 3);
            owned.assign(sub);
          }
        }) == 0u);
  CHECK(owned.size() == 1u + 99u % 3u && event_custom_name(owned.events()[0], owned.batch()) == "evt");
}

/// The runtime's own root `Layout` event: on its first tick with a valid viewport, `libnv_runtime`
/// tells every attached app the viewport (its root trait store reads `ContainerSize` from it).
/// The spy apps below record only the events their test dispatches.
constexpr bool is_runtime_viewport_event(const NvEvent& ev) noexcept {
  return is_layout_event(ev, NV_LAYOUT_EVENT_LAYOUT);
}

/// A C ABI app that emits one custom event (name + `NvBinValue` payload) per dispatched event
/// without allocating, so `pump`'s own allocations are what the counter sees.
class Emitter {
 public:
  static const void* get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events, nullptr, nullptr};
    static const NvComponentApi kComponent{&set_props, &drain};
    if (id == NV_IFACE_SURFACE) return &kSurface;
    if (id == NV_IFACE_COMPONENT) return &kComponent;
    return nullptr;
  }

 private:
  static NvAppHandle create(uint32_t) { return new Emitter(); }
  static void destroy(NvAppHandle h) { delete static_cast<Emitter*>(h); }
  static NvBufferSlice render(NvAppHandle, uint64_t) { return NvBufferSlice{nullptr, 0u}; }
  static uint32_t set_props(NvAppHandle, const NvMapEntry*, uint32_t) { return 0u; }

  static uint32_t dispatch_events(NvAppHandle h, NvEventBatch batch) {
    auto* self = static_cast<Emitter*>(h);
    for (uint32_t i = 0u; batch.events != nullptr && i < batch.event_count && self->len_ < self->pending_.size(); ++i) {
      if (is_runtime_viewport_event(batch.events[i])) continue;
      ++self->count_;
      static constexpr char kName[] = "rich";
      uint8_t* dst = self->arena_.data() + self->arena_len_;
      std::memcpy(dst, kName, 4u);
      nv_store_u64_le(dst + 4u, static_cast<uint64_t>(self->count_));
      NvEvent& ev = self->pending_[self->len_++];
      ev = NvEvent{};
      ev.table = NV_TABLE_CUSTOM;
      ev.surface = batch.events[i].surface;
      ev.node = batch.events[i].node;
      ev.flags = NV_EVENT_FLAG_CUSTOM_NAMED;
      ev.payload[0] = 4u;
      ev.bytes = RawEventBytes{self->arena_len_, 12u};
      self->arena_len_ += 12u;
    }
    return 0u;
  }

  static NvEventBatch drain(NvAppHandle h) {
    auto* self = static_cast<Emitter*>(h);
    const NvEventBatch out{self->len_ != 0u ? self->pending_.data() : nullptr,
                            self->arena_len_ != 0u ? self->arena_.data() : nullptr, self->len_, self->arena_len_};
    self->len_ = 0u;
    self->arena_len_ = 0u;
    return out;
  }

  alignas(NV_EVENT_ALIGN) std::array<NvEvent, 8> pending_{};
  std::array<uint8_t, 128> arena_{};
  uint32_t len_ = 0u;
  uint32_t arena_len_ = 0u;
  int64_t count_ = 0;
};

bool rich_event_ok(const NvEvent& ev, NvEventBatch batch, int64_t expected_count) {
  if (!is_custom_event(ev) || event_custom_name(ev, batch) != "rich") return false;
  const std::span<const uint8_t> d = event_custom_data(ev, batch);
  return d.size() == 8u && static_cast<int64_t>(nv_load_u64_le(d.data())) == expected_count;
}

/// Steady-state `pump` with a sink: the copy reuses its 64-byte-aligned slabs and the sink is
/// shared, not copied, so a dispatch + pump makes zero C++ allocations (default OR aligned).
void test_steady_state_pump_allocates_nothing() {
  auto host = HostSession::create(RuntimeSession::default_config());
  CHECK(host != nullptr);
  if (!host) return;
  CHECK(host->attach(&Emitter::get_interface));
  int64_t expected = 0;
  size_t delivered = 0u;
  bool all_ok = true;
  host->set_event_sink([&](NvEventBatch batch) {
    for (const NvEvent& ev : batch_events(batch)) {
      all_ok = all_ok && rich_event_ok(ev, batch, ++expected);
      ++delivered;
    }
  });
  const NvEvent press = host->events().press(3u, 0.0f, 0.0f);
  for (int i = 0; i < 4; ++i) (void)host->dispatch(press);  // warm-up sizes every slab
  CHECK(allocations([&] {
          for (int i = 0; i < 200; ++i) (void)host->dispatch(press);
        }) == 0u);
  CHECK(all_ok && delivered == 204u);
}

/// `HostSession::dispatch_pointer_raw` (every scene host's pointer path) reuses its sample batch:
/// mouse hovers and touch contacts with an `NvPointerExt` make zero C++ allocations once warm.
void test_dispatch_pointer_raw_allocates_nothing() {
  auto host = HostSession::create(RuntimeSession::default_config());
  CHECK(host != nullptr);
  if (!host) return;
  CHECK(host->attach(&Emitter::get_interface));
  NvPointerExt ext{};
  ext.pressure = 0.5f;
  const auto cycle = [&](float x) {
    (void)host->dispatch_pointer_raw(NV_INTERACTION_EVENT_POINTER_MOVE, x, 4.0f, 1u, NV_POINTER_TYPE_MOUSE);
    (void)host->dispatch_pointer_raw(NV_INTERACTION_EVENT_POINTER_DOWN, x, 4.0f, 7u, NV_POINTER_TYPE_TOUCH, 0u, 1u, &ext);
    (void)host->dispatch_pointer_raw(NV_INTERACTION_EVENT_POINTER_UP, x, 4.0f, 7u, NV_POINTER_TYPE_TOUCH, 0u, 0u, &ext);
  };
  for (int i = 0; i < 4; ++i) cycle(static_cast<float>(i));
  CHECK(allocations([&] {
          for (int i = 0; i < 100; ++i) cycle(static_cast<float>(i));
        }) == 0u);
}

/// `HostSession::dispatch_magnify_raw` / `dispatch_rotate_raw` reach the runtime's trackpad stage and
/// reuse the sample batch: zero C++ allocations once warm; an invalid sample is refused (`0`).
void test_dispatch_trackpad_raw_allocates_nothing() {
  auto host = HostSession::create(RuntimeSession::default_config());
  CHECK(host != nullptr);
  if (!host) return;
  CHECK(host->attach(&Emitter::get_interface));
  CHECK(host->dispatch_magnify_raw(4.0f, 4.0f, 0.0f, NV_TRACKPAD_PHASE_BEGAN) == 0u);
  const auto cycle = [&](float x) {
    (void)host->dispatch_magnify_raw(x, 4.0f, 1.1f, NV_TRACKPAD_PHASE_BEGAN);
    (void)host->dispatch_rotate_raw(x, 4.0f, 0.2f, NV_TRACKPAD_PHASE_CHANGED, NV_EVENT_FLAG_MOD_SHIFT);
    (void)host->dispatch_magnify_raw(x, 4.0f, 0.9f, NV_TRACKPAD_PHASE_ENDED);
  };
  for (int i = 0; i < 4; ++i) cycle(static_cast<float>(i));
  CHECK(allocations([&] {
          for (int i = 0; i < 100; ++i) cycle(static_cast<float>(i));
        }) == 0u);
}

/// A sink may destroy its session: `pump` (and the `dispatch` that called it) never touch the
/// destroyed members afterwards (ASan proves it), and the sink still reads its whole batch.
void test_sink_destroying_the_session() {
  std::unique_ptr<HostSession> host = HostSession::create(RuntimeSession::default_config());
  CHECK(host != nullptr);
  if (!host) return;
  CHECK(host->attach(&Emitter::get_interface));
  bool batch_ok = false;
  host->set_event_sink([&](NvEventBatch batch) {
    host.reset();  // destroys the session, its runtime, the app, and the event buffer
    batch_ok = batch.event_count == 1u && rich_event_ok(batch.events[0], batch, 1);
  });
  HostSession* raw = host.get();
  (void)raw->dispatch(raw->events().press(3u, 0.0f, 0.0f));
  CHECK(host == nullptr && batch_ok);
}

/// `HostSession::dispatch_custom` forwards caller flags (such as `NV_EVENT_FLAG_NO_BUBBLE`)
/// while masking out internal framing bits and preserving `NV_EVENT_FLAG_CUSTOM_NAMED`.
void test_host_session_dispatch_custom_flags() {
  struct Recorded {
    std::string name;
    uint32_t flags = 0u;
    bool bubbles = true;
    std::vector<uint8_t> data;
  };
  struct Spy {
    static std::vector<Recorded>& log() {
      static std::vector<Recorded> entries;
      return entries;
    }
    static const void* get_interface(uint32_t id) {
      static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events, nullptr, nullptr};
      return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
    }
    static NvAppHandle create(uint32_t) { return new Spy(); }
    static void destroy(NvAppHandle h) { delete static_cast<Spy*>(h); }
    static NvBufferSlice render(NvAppHandle, uint64_t) { return NvBufferSlice{nullptr, 0u}; }
    static uint32_t dispatch_events(NvAppHandle, NvEventBatch batch) {
      for (const NvEvent& ev : batch_events(batch)) {
        if (is_runtime_viewport_event(ev)) continue;
        const std::span<const uint8_t> d = event_custom_data(ev, batch);
        log().push_back({std::string(event_custom_name(ev, batch)), ev.flags, event_bubbles(ev),
                         std::vector<uint8_t>(d.begin(), d.end())});
      }
      return 0u;
    }
  };
  Spy::log().clear();
  auto host = HostSession::create(RuntimeSession::default_config());
  CHECK(host != nullptr);
  if (!host) return;
  CHECK(host->attach(&Spy::get_interface));
  const std::array<uint8_t, 2> payload{0xAAu, 0xBBu};
  (void)host->dispatch_custom(5u, "open", payload);
  (void)host->dispatch_custom(5u, "close", {}, NV_EVENT_FLAG_NO_BUBBLE | NV_EVENT_FLAG_UTF8_BYTES);
  CHECK(Spy::log().size() == 2u);
  if (Spy::log().size() == 2u) {
    CHECK(Spy::log()[0].name == "open" && Spy::log()[0].bubbles &&
          Spy::log()[0].flags == NV_EVENT_FLAG_CUSTOM_NAMED &&
          Spy::log()[0].data == (std::vector<uint8_t>{0xAAu, 0xBBu}));
    CHECK(Spy::log()[1].name == "close" && !Spy::log()[1].bubbles &&
          Spy::log()[1].flags == (NV_EVENT_FLAG_NO_BUBBLE | NV_EVENT_FLAG_CUSTOM_NAMED) &&
          Spy::log()[1].data.empty());
  }
}

void test_drag_events_codec_and_zero_alloc() {
  CHECK(infer_mime_from_path("/tmp/notes.TXT") == "text/plain");
  CHECK(infer_mime_from_path("data/config.json") == "application/json");
  CHECK(infer_mime_from_path("photo.png") == "image/png");
  CHECK(infer_mime_from_path("noext") == "application/octet-stream");
  CHECK(effective_drop_effect(NV_DROP_EFFECT_NONE) == NV_DROP_EFFECT_COPY);
  CHECK(effective_drop_effect(NV_DROP_EFFECT_MOVE) == NV_DROP_EFFECT_MOVE);

  CHECK(drag_accepts_external_drop(NV_DRAG_ACCEPT_MASK_FILES, 0u, true, false, false));
  CHECK(!drag_accepts_external_drop(NV_DRAG_ACCEPT_MASK_FILES, 0u, false, true, false));
  CHECK(drag_accepts_external_drop(NV_DRAG_ACCEPT_MASK_TEXT, 0u, false, true, false));
  // Explicit EMPTY accept mask rejects all drops even when drop listeners exist.
  CHECK(!drag_accepts_external_drop(0u, NV_DRAG_DROP_EVENT_SET_DROP, true, true, true));
  CHECK(!drag_accepts_external_drop(0u, 0u, true, true, true));

  const std::filesystem::path dir = std::filesystem::temp_directory_path() / "nv_cxx_drag_events_test";
  std::error_code ec;
  std::filesystem::create_directories(dir, ec);
  const std::filesystem::path f1 = dir / "demo.txt";
  const std::filesystem::path f2 = dir / "meta.json";
  {
    std::ofstream(f1, std::ios::binary) << "hello";
    std::ofstream(f2, std::ios::binary) << "{}";
  }

  const std::vector<std::string> paths{f1.string(), f2.string()};
  const DragPayload file_payload = build_os_file_drop_payload(paths);
  std::vector<uint8_t> encoded;
  CHECK(encode_drag_payload(file_payload, encoded));
  const auto decoded = decode_drag_payload(encoded);
  CHECK(decoded.has_value());
  if (decoded) {
    CHECK(decoded->mime == "text/uri-list");
    CHECK(decoded->uris.size() == 2u && decoded->files.size() == 2u);
    CHECK(decoded->files[0].name == "demo.txt" && decoded->files[0].mime == "text/plain" &&
          decoded->files[0].size_bytes == 5u && decoded->files[0].path == f1.string());
    CHECK(decoded->files[1].name == "meta.json" && decoded->files[1].mime == "application/json" &&
          decoded->files[1].size_bytes == 2u && decoded->files[1].path == f2.string());
  }

  const DragPayload text_payload = build_os_text_drop_payload("hello world");
  std::vector<uint8_t> encoded_text;
  CHECK(encode_drag_payload(text_payload, encoded_text));
  const auto decoded_text = decode_drag_payload(encoded_text);
  CHECK(decoded_text.has_value() && decoded_text->mime == "text/plain" && decoded_text->text == "hello world");

  // Hard bounds and invalid-input rejections.
  DragPayload too_many_files;
  too_many_files.files.resize(NV_DRAG_MAX_FILES + 1u);
  std::vector<uint8_t> bad_out;
  CHECK(!encode_drag_payload(too_many_files, bad_out));

  DragPayload too_large;
  too_large.custom.assign(NV_DRAG_MAX_PAYLOAD_BYTES, 0xABu);
  CHECK(!encode_drag_payload(too_large, bad_out));

  DragPayload bad_utf8;
  bad_utf8.mime = std::string("\xFF", 1u);
  CHECK(!encode_drag_payload(bad_utf8, bad_out));

  CHECK(!decode_drag_payload({}).has_value());
  CHECK(!decode_drag_payload(std::span<const uint8_t>(encoded.data(), encoded.size() - 1u)).has_value());
  std::vector<uint8_t> with_trailing = encoded;
  with_trailing.push_back(0u);
  CHECK(!decode_drag_payload(with_trailing).has_value());

  // Hot drag events forbid payload bytes; Drop/DragEnter carry them cleanly.
  OwnedEvents evs;
  DragEventMeta meta{};
  meta.session_id = 42u;
  meta.source_kind = NV_DRAG_SOURCE_EXTERNAL_OS;
  meta.drop_effect = NV_DROP_EFFECT_COPY;
  meta.allowed_effects = NV_DROP_EFFECT_COPY;
  meta.item_count = 2u;
  CHECK(!push_drag_event(evs, 1u, 7u, 100u, NV_DRAG_DROP_EVENT_DRAG_MOVE, 10.0f, 20.0f, meta, 0u, encoded));
  CHECK(!push_drag_event(evs, 1u, 7u, 100u, NV_DRAG_DROP_EVENT_DRAG_OVER, 10.0f, 20.0f, meta, 0u, encoded));
  CHECK(!push_drag_event(evs, 1u, 7u, 100u, NV_DRAG_DROP_EVENT_DRAG_LEAVE, 10.0f, 20.0f, meta, 0u, encoded));
  CHECK(push_external_drag_event(evs, 1u, 7u, 101u, NV_DRAG_DROP_EVENT_DROP, 12.0f, 34.0f, 42u,
                                 NV_DROP_EFFECT_COPY, paths, "caption text"));
  CHECK(evs.size() == 1u && is_drag_drop_event(evs.events()[0], NV_DRAG_DROP_EVENT_DROP));
  CHECK(evs.events()[0].payload[2] == 42u && evs.events()[0].payload[5] == 2u);
  const auto drop_payload = decode_drag_payload(event_bytes(evs.events()[0], evs.batch()));
  CHECK(drop_payload.has_value() && drop_payload->files.size() == 2u && drop_payload->text == "caption text");

  // `validate_event_record` mirrors Rust `validate_one_event`: rejects hot payloads and > 256 KiB.
  {
    const std::array<uint8_t, 4> small{1u, 2u, 3u, 4u};
    for (NvDragDropEvent hot_kind :
         {NV_DRAG_DROP_EVENT_DRAG_MOVE, NV_DRAG_DROP_EVENT_DRAG_OVER, NV_DRAG_DROP_EVENT_DRAG_LEAVE}) {
      NvEvent bad = make_external_drag_event(1u, 7u, 102u, hot_kind, 1.0f, 2.0f, 42u, NV_DROP_EFFECT_COPY);
      bad.bytes = RawEventBytes{0u, static_cast<uint32_t>(small.size())};
      CHECK(!validate_event_record(bad, small));
      bad.bytes = RawEventBytes{0u, 0u};
      CHECK(validate_event_record(bad, small));
    }
    std::vector<uint8_t> giant(NV_DRAG_MAX_PAYLOAD_BYTES + 1u, 0u);
    NvEvent oversized = make_external_drag_event(1u, 7u, 103u, NV_DRAG_DROP_EVENT_DROP, 1.0f, 2.0f, 42u,
                                                  NV_DROP_EFFECT_COPY);
    oversized.bytes = RawEventBytes{0u, static_cast<uint32_t>(giant.size())};
    CHECK(!validate_event_record(oversized, giant));
    oversized.bytes = RawEventBytes{0u, NV_DRAG_MAX_PAYLOAD_BYTES};
    CHECK(validate_event_record(oversized, giant));
  }

  // Steady-state hot drag loop (DragMove / DragOver / DragLeave) makes 0 C++ heap allocations & 0 arena bytes.
  OwnedEvents hot;
  hot.reserve(4u, 0u);
  CHECK(push_drag_event(hot, 1u, 7u, 1u, NV_DRAG_DROP_EVENT_DRAG_OVER, 1.0f, 2.0f, meta));
  CHECK(allocations([&] {
          for (uint32_t i = 0u; i < 1000u; ++i) {
            hot.clear();
            const bool ok1 = push_drag_event(hot, 1u, 7u, i, NV_DRAG_DROP_EVENT_DRAG_MOVE, float(i), 2.0f, meta);
            const bool ok2 = push_drag_event(hot, 1u, 7u, i, NV_DRAG_DROP_EVENT_DRAG_OVER, float(i), 2.0f, meta);
            const bool ok3 = push_drag_event(hot, 1u, 7u, i, NV_DRAG_DROP_EVENT_DRAG_LEAVE, float(i), 2.0f, meta);
            const NvEvent stack_ev =
                make_external_drag_event(1u, 7u, i, NV_DRAG_DROP_EVENT_DRAG_OVER, float(i), 2.0f, 42u,
                                         NV_DROP_EFFECT_COPY);
            if (!ok1 || !ok2 || !ok3 || !hot.bytes().empty() || stack_ev.bytes.len != 0u) std::abort();
          }
        }) == 0u);

  std::filesystem::remove_all(dir, ec);
}

void test_table_event_and_table_event_text_roundtrip() {
  constexpr uint64_t kModTable = xxh64("nv.test.media");
  const std::array<uint32_t, 6> w0{11u, 22u, 33u, 44u, 55u, 66u};
  const std::array<uint32_t, 6> w1{101u, 202u, 303u, 404u, 505u, 606u};
  const std::array<uint8_t, 3> bin{0x01u, 0xFFu, 0xFEu};

  OwnedEvents evs;
  CHECK(evs.push_table_event(kModTable, 2u, 42u, 1234u, 3u,
                             NV_EVENT_FLAG_MOD_SHIFT | NV_EVENT_FLAG_UTF8_BYTES | NV_EVENT_FLAG_CUSTOM_NAMED,
                             w0, bin));
  CHECK(evs.push_table_event_text(kModTable, 2u, 43u, 1235u, 4u, "status: caf\xC3\xA9 \xF0\x9F\x9A\x80",
                                  NV_EVENT_FLAG_NO_BUBBLE | NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_CUSTOM_NAMED,
                                  w1));
  const std::array<uint32_t, 6> w2{1u, 2u, 3u, 4u, 5u, 6u};
  CHECK(evs.push_table_event_text(kModTable, 2u, 44u, 1236u, 6u, "", NV_EVENT_FLAG_MOD_ALT, w2));
  // Malformed UTF-8 rejected atomically without appending.
  CHECK(!evs.push_table_event_text(kModTable, 2u, 44u, 1236u, 5u, std::string_view("\xFF", 1u)));
  CHECK(evs.size() == 3u);

  const std::vector<uint8_t> wire = evs.to_wire_bytes();
  const std::optional<OwnedEvents> dec = OwnedEvents::decode_wire(wire);
  CHECK(dec.has_value() && dec->size() == 3u);
  if (dec) {
    const NvEventBatch b = dec->batch();
    CHECK(b.events[0].table == kModTable && b.events[0].event == 3u && b.events[0].flags == NV_EVENT_FLAG_MOD_SHIFT);
    for (size_t i = 0u; i < 6u; ++i) CHECK(b.events[0].payload[i] == w0[i]);
    const std::span<const uint8_t> raw = event_bytes(b.events[0], b);
    CHECK(raw.size() == 3u && raw[0] == 0x01u && raw[1] == 0xFFu && raw[2] == 0xFEu);
    CHECK(event_text(b.events[0], b).empty());

    const uint32_t exp_flags = NV_EVENT_FLAG_NO_BUBBLE | NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_UTF8_BYTES;
    CHECK(b.events[1].table == kModTable && b.events[1].event == 4u && b.events[1].flags == exp_flags &&
          !event_bubbles(b.events[1]));
    for (size_t i = 0u; i < 6u; ++i) CHECK(b.events[1].payload[i] == w1[i]);
    CHECK(event_text(b.events[1], b) == "status: caf\xC3\xA9 \xF0\x9F\x9A\x80");

    // Empty-string UTF-8 text: UTF8_BYTES set, bytes.len == 0, event_text == "".
    CHECK(b.events[2].table == kModTable && b.events[2].event == 6u &&
          b.events[2].flags == (NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_UTF8_BYTES) && b.events[2].bytes.len == 0u &&
          event_text(b.events[2], b).empty());
    for (size_t i = 0u; i < 6u; ++i) CHECK(b.events[2].payload[i] == w2[i]);
  }

  // Warm 0-alloc `OwnedEvents::push_table_event` / `push_table_event_text`.
  OwnedEvents warm;
  warm.reserve(4u, 64u);
  CHECK(allocations([&] {
          for (uint32_t i = 0u; i < 100u; ++i) {
            warm.clear();
            if (!warm.push_table_event(kModTable, 2u, 42u, i, 3u, NV_EVENT_FLAG_MOD_SHIFT, w0, bin) ||
                !warm.push_table_event_text(kModTable, 2u, 43u, i, 4u, "warm-utf8", NV_EVENT_FLAG_NO_BUBBLE, w1) ||
                !warm.push_table_event_text(kModTable, 2u, 44u, i, 6u, "", NV_EVENT_FLAG_MOD_ALT, w2)) {
              std::abort();
            }
          }
        }) == 0u);

  // `EventFactory::base` canonicalizes index-0 handles (`0x01000000` -> `0`).
  const EventFactory non_canon_factory{0x01000000u};
  const NvEvent canon_ev = non_canon_factory.base(kModTable, 0x02000000u, 7u);
  CHECK(canon_ev.surface == 0u && canon_ev.node == 0u);

  // `HostSession::dispatch_table_event` & `dispatch_table_event_text` round-trip + invalid UTF-8.
  struct Rec { uint64_t table; uint32_t event; uint32_t flags; std::array<uint32_t, 6> words; std::vector<uint8_t> bytes; std::string text; };
  struct Spy {
    static std::vector<Rec>& log() { static std::vector<Rec> v; return v; }
    static const void* get_interface(uint32_t id) { static const NvSurfaceApi k{&create, &destroy, &render, &disp, nullptr, nullptr}; return id == NV_IFACE_SURFACE ? &k : nullptr; }
    static NvAppHandle create(uint32_t) { return new Spy(); }
    static void destroy(NvAppHandle h) { delete static_cast<Spy*>(h); }
    static NvBufferSlice render(NvAppHandle, uint64_t) { return {nullptr, 0u}; }
    static uint32_t disp(NvAppHandle, NvEventBatch b) {
      for (const NvEvent& e : batch_events(b)) {
        if (is_runtime_viewport_event(e)) continue;
        const auto raw = event_bytes(e, b);
        log().push_back({e.table, e.event, e.flags, {e.payload[0], e.payload[1], e.payload[2], e.payload[3], e.payload[4], e.payload[5]}, {raw.begin(), raw.end()}, std::string(event_text(e, b))});
      }
      return 1u;
    }
  };
  Spy::log().clear();
  auto host = HostSession::create(RuntimeSession::default_config());
  CHECK(host != nullptr && host->attach(&Spy::get_interface));
  if (host) {
    CHECK(host->dispatch_table_event(kModTable, 42u, 3u, NV_EVENT_FLAG_MOD_SHIFT | NV_EVENT_FLAG_UTF8_BYTES, w0, bin));
    CHECK(host->dispatch_table_event_text(kModTable, 43u, 4u, "caf\xC3\xA9", NV_EVENT_FLAG_NO_BUBBLE | NV_EVENT_FLAG_CUSTOM_NAMED, w1));
    CHECK(host->dispatch_table_event_text(kModTable, 44u, 6u, "", NV_EVENT_FLAG_MOD_ALT, w2));
    CHECK(!host->dispatch_table_event_text(kModTable, 45u, 7u, std::string_view("\xFF", 1u)));
    CHECK(Spy::log().size() == 3u);
    if (Spy::log().size() == 3u) {
      CHECK(Spy::log()[0].table == kModTable && Spy::log()[0].event == 3u && Spy::log()[0].flags == NV_EVENT_FLAG_MOD_SHIFT && Spy::log()[0].words == w0 && Spy::log()[0].bytes == (std::vector<uint8_t>{0x01u, 0xFFu, 0xFEu}));
      CHECK(Spy::log()[1].table == kModTable && Spy::log()[1].event == 4u && Spy::log()[1].flags == (NV_EVENT_FLAG_NO_BUBBLE | NV_EVENT_FLAG_UTF8_BYTES) && Spy::log()[1].words == w1 && Spy::log()[1].text == "caf\xC3\xA9");
      CHECK(Spy::log()[2].table == kModTable && Spy::log()[2].event == 6u && Spy::log()[2].flags == (NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_UTF8_BYTES) && Spy::log()[2].words == w2 && Spy::log()[2].bytes.empty() && Spy::log()[2].text.empty());
    }
  }
}

}  // namespace

int main() {
  test_owned_events_builders_and_copy();
  test_nv0v_v2_wire_codec();
  test_raw_pointer_samples();
  test_scrub_samples();
  test_raw_trackpad_samples();
  test_owned_events_reuse_allocates_nothing();
  test_steady_state_pump_allocates_nothing();
  test_dispatch_pointer_raw_allocates_nothing();
  test_dispatch_trackpad_raw_allocates_nothing();
  test_sink_destroying_the_session();
  test_host_session_dispatch_custom_flags();
  test_drag_events_codec_and_zero_alloc();
  test_table_event_and_table_event_text_roundtrip();
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_events_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_events_test: ok\n");
  return 0;
}
