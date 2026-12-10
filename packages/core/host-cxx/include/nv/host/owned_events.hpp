// NV host runtime: uniform 64-byte `NvEvent` batch ownership (`OwnedEvents`), builders,
// zero-copy field accessors, ingress validation, and `NV0V` v2 binary wire codec.
//
// Mirrors Rust `nativeview_abi::event::{NvEvent, NvEventBatch, EventBatchBuf, ValidatedEvents, wire}`:
// - `NvEvent` is pointer-free (64 B): every variable-length string/byte payload lives inside the
//   companion byte arena (`NvEventBatch::bytes[offset..offset + len]`), or inline in
//   `payload[2..6]` for W3C keys `<= 16 B`.
// - `OwnedEvents` stores 64-byte-aligned `NvEvent` records plus one flat byte arena so Rust
//   `ValidatedEvents::try_from_raw` takes its zero-copy `Aligned` fast path and steady-state
//   reuses (`clear()` + `assign()` / `push_*()`) make zero heap allocations.
#pragma once

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <limits>
#include <new>
#include <optional>
#include <span>
#include <string_view>
#include <type_traits>
#include <utility>
#include <vector>

#include "../generated/nv_abi.generated.h"
#include "api.h"
#include "utf8.h"

namespace nv::host {

inline constexpr uint32_t kEventWireMagic = 0x5630564Eu;  // "NV0V" little-endian
inline constexpr uint16_t kEventWireVersion = 2u;
inline constexpr size_t kEventWireHeaderSize = 14u;  // magic[4] + version:u16 + count:u32 + bytes_len:u32

inline constexpr uint32_t kEventInternalFramingMask =
    NV_EVENT_FLAG_UTF8_BYTES | NV_EVENT_FLAG_INLINE_KEY_UTF8 | NV_EVENT_FLAG_CUSTOM_NAMED |
    NV_EVENT_FLAG_KEY_SPLIT_BYTES;

/// Stateless C++20 allocator guaranteeing `Align`-byte alignment for Rust FFI slabs (`align(64)`).
template <class T, size_t Align>
struct AlignedAllocator {
  using value_type = T;
  using is_always_equal = std::true_type;

  template <class U>
  struct rebind {
    using other = AlignedAllocator<U, Align>;
  };

  constexpr AlignedAllocator() noexcept = default;
  template <class U>
  constexpr AlignedAllocator(const AlignedAllocator<U, Align>&) noexcept {}

  [[nodiscard]] T* allocate(size_t n) {
    if (n > std::numeric_limits<size_t>::max() / sizeof(T)) throw std::bad_array_new_length();
    const size_t bytes = n * sizeof(T);
    return static_cast<T*>(::operator new(bytes != 0u ? bytes : Align, std::align_val_t{Align}));
  }

  void deallocate(T* p, size_t) noexcept { ::operator delete(p, std::align_val_t{Align}); }

  template <class U, size_t A>
  friend constexpr bool operator==(const AlignedAllocator&, const AlignedAllocator<U, A>&) noexcept {
    return Align == A;
  }
};

// --- Zero-copy `NvEvent` / `NvEventBatch` helpers ---------------------------------------------

[[nodiscard]] constexpr float event_payload_f32(const NvEvent& ev, size_t idx) noexcept {
  return idx < 6u ? std::bit_cast<float>(ev.payload[idx]) : 0.0f;
}
[[nodiscard]] constexpr uint64_t event_payload_u64(const NvEvent& ev, size_t idx) noexcept {
  return idx + 1u < 6u ? uint64_t{ev.payload[idx]} | (uint64_t{ev.payload[idx + 1u]} << 32u) : 0u;
}
[[nodiscard]] constexpr int64_t event_payload_i64(const NvEvent& ev, size_t idx) noexcept {
  return static_cast<int64_t>(event_payload_u64(ev, idx));
}
[[nodiscard]] constexpr double event_payload_f64(const NvEvent& ev, size_t idx) noexcept {
  return std::bit_cast<double>(event_payload_u64(ev, idx));
}

[[nodiscard]] constexpr bool is_interaction_event(const NvEvent& ev, NvInteractionEvent kind) noexcept {
  return ev.table == NV_TABLE_INTERACTION && ev.event == static_cast<uint32_t>(kind);
}
[[nodiscard]] constexpr bool is_scroll_event(const NvEvent& ev, NvScrollEvent kind) noexcept {
  return ev.table == NV_TABLE_SCROLL && ev.event == static_cast<uint32_t>(kind);
}
[[nodiscard]] constexpr bool is_layout_event(const NvEvent& ev, NvLayoutEvent kind) noexcept {
  return ev.table == NV_TABLE_LAYOUT && ev.event == static_cast<uint32_t>(kind);
}
[[nodiscard]] constexpr bool is_custom_event(const NvEvent& ev) noexcept {
  return ev.table == NV_TABLE_CUSTOM && (ev.flags & NV_EVENT_FLAG_CUSTOM_NAMED) != 0u;
}
[[nodiscard]] constexpr bool event_bubbles(const NvEvent& ev) noexcept {
  return (ev.flags & NV_EVENT_FLAG_NO_BUBBLE) == 0u;
}
/// Maps a W3C `PointerEvent.button` index (`0..=4`) to its `PointerEvent.buttons` bitmask bit.
[[nodiscard]] constexpr uint16_t w3c_button_bit(uint8_t button) noexcept {
  switch (button) {
    case 0u: return 1u;
    case 2u: return 2u;
    case 1u: return 4u;
    case 3u: return 8u;
    case 4u: return 16u;
    default: return 0u;
  }
}
/// Bitmask of currently pressed pointer buttons packed into `payload[3]` low 16 bits.
[[nodiscard]] constexpr uint16_t event_pointer_buttons(const NvEvent& ev) noexcept {
  return static_cast<uint16_t>(ev.payload[3] & 0xFFFFu);
}
/// Pointer device kind (`0 = mouse`, `1 = pen`, `2 = touch`) packed into `payload[3]` bits 16..=23.
[[nodiscard]] constexpr uint8_t event_pointer_type(const NvEvent& ev) noexcept {
  return static_cast<uint8_t>((ev.payload[3] >> NV_POINTER_TYPE_SHIFT) & 0xFFu);
}
/// W3C `isPrimary` (`payload[3]` bit 24).
[[nodiscard]] constexpr bool event_pointer_is_primary(const NvEvent& ev) noexcept {
  return (ev.payload[3] & NV_POINTER_PRIMARY_BIT) != 0u;
}
/// An untargeted host sample the core resolves (`RAW_POINTER`).
[[nodiscard]] constexpr bool event_is_raw_pointer(const NvEvent& ev) noexcept {
  return (ev.flags & NV_EVENT_FLAG_RAW_POINTER) != 0u;
}
/// `payload[3]`: `buttons | type << 16 | isPrimary << 24`.
[[nodiscard]] constexpr uint32_t pointer_word3(uint16_t buttons, uint8_t pointer_type, bool is_primary) noexcept {
  return static_cast<uint32_t>(buttons) | (static_cast<uint32_t>(pointer_type) << NV_POINTER_TYPE_SHIFT) |
         (is_primary ? NV_POINTER_PRIMARY_BIT : 0u);
}
/// Flags only the pointer builders set (norm, raw, extension record).
inline constexpr uint32_t kPointerBuilderBits =
    NV_EVENT_FLAG_TARGET_LOCAL_NORM | NV_EVENT_FLAG_RAW_POINTER | NV_EVENT_FLAG_POINTER_EXT;
/// Modifier flags a trackpad sample keeps (Rust `EventFlags::MOD_MASK`).
inline constexpr uint32_t kModifierFlags = NV_EVENT_FLAG_MOD_META | NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_MOD_SHIFT |
                                           NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_MOD_REPEAT;

[[nodiscard]] inline std::span<const NvEvent> batch_events(NvEventBatch batch) noexcept {
  return batch.events != nullptr && batch.event_count != 0u
             ? std::span<const NvEvent>(batch.events, batch.event_count)
             : std::span<const NvEvent>();
}

[[nodiscard]] inline std::span<const uint8_t> batch_bytes(NvEventBatch batch) noexcept {
  return batch.bytes != nullptr && batch.bytes_len != 0u
             ? std::span<const uint8_t>(batch.bytes, batch.bytes_len)
             : std::span<const uint8_t>();
}

/// Bounds-checked companion byte slice of `ev` inside `batch` (empty if absent or out of bounds).
[[nodiscard]] inline std::span<const uint8_t> event_bytes(const NvEvent& ev, NvEventBatch batch) noexcept {
  if (ev.bytes.len == 0u || batch.bytes == nullptr) return {};
  if (ev.bytes.offset > batch.bytes_len || ev.bytes.len > batch.bytes_len - ev.bytes.offset) return {};
  return {batch.bytes + ev.bytes.offset, ev.bytes.len};
}

/// The `NvPointerExt` record of a `POINTER_EXT` pointer event.
[[nodiscard]] inline std::optional<NvPointerExt> event_pointer_ext(const NvEvent& ev, NvEventBatch batch) noexcept {
  const std::span<const uint8_t> b = event_bytes(ev, batch);
  if ((ev.flags & NV_EVENT_FLAG_POINTER_EXT) == 0u || b.size() < NV_POINTER_EXT_SIZE) return std::nullopt;
  NvPointerExt rec{};
  std::memcpy(&rec, b.data(), NV_POINTER_EXT_SIZE);
  return rec;
}

/// Canonicalizes a generational handle (`SurfaceId` / `NodeId`): index 0 with any generation -> 0.
[[nodiscard]] constexpr uint32_t canonical_event_handle(uint32_t raw) noexcept {
  return (raw & 0x00FFFFFFu) == 0u ? 0u : raw;
}

/// UTF-8 text payload (`NV_EVENT_FLAG_UTF8_BYTES`); mirrors `ValidatedEvent::text`.
[[nodiscard]] inline std::string_view event_text(const NvEvent& ev, NvEventBatch batch) noexcept {
  constexpr uint32_t kNonTextMask =
      NV_EVENT_FLAG_INLINE_KEY_UTF8 | NV_EVENT_FLAG_KEY_SPLIT_BYTES | NV_EVENT_FLAG_CUSTOM_NAMED;
  if ((ev.flags & NV_EVENT_FLAG_UTF8_BYTES) == 0u || (ev.flags & kNonTextMask) != 0u) return {};
  const std::span<const uint8_t> b = event_bytes(ev, batch);
  return b.empty() ? std::string_view() : std::string_view(reinterpret_cast<const char*>(b.data()), b.size());
}

/// W3C key string (`<= 16 B` inline fast path in `ev.payload[2..6]`, or `KEY_SPLIT_BYTES` arena).
/// Borrows `ev` (for inline keys) or `batch.bytes` (for split keys).
[[nodiscard]] inline std::string_view event_key(const NvEvent& ev, NvEventBatch batch) noexcept {
  if ((ev.flags & NV_EVENT_FLAG_INLINE_KEY_UTF8) != 0u) {
    const uint32_t klen = ev.payload[1];
    if (klen == 0u || klen > NV_EVENT_INLINE_KEY_CAP) return {};
    return std::string_view(reinterpret_cast<const char*>(&ev.payload[2]), klen);
  }
  if ((ev.flags & NV_EVENT_FLAG_KEY_SPLIT_BYTES) != 0u) {
    const std::span<const uint8_t> b = event_bytes(ev, batch);
    const uint32_t klen = ev.payload[1];
    if (klen == 0u || klen > b.size()) return {};
    return std::string_view(reinterpret_cast<const char*>(b.data()), klen);
  }
  return {};
}

/// Physical key code string (`code` in `bytes` or suffix of `KEY_SPLIT_BYTES`).
[[nodiscard]] inline std::string_view event_code(const NvEvent& ev, NvEventBatch batch) noexcept {
  if ((ev.flags & NV_EVENT_FLAG_INLINE_KEY_UTF8) != 0u && (ev.flags & NV_EVENT_FLAG_UTF8_BYTES) != 0u) {
    const std::span<const uint8_t> b = event_bytes(ev, batch);
    return b.empty() ? std::string_view() : std::string_view(reinterpret_cast<const char*>(b.data()), b.size());
  }
  if ((ev.flags & NV_EVENT_FLAG_KEY_SPLIT_BYTES) != 0u) {
    const std::span<const uint8_t> b = event_bytes(ev, batch);
    const uint32_t klen = ev.payload[1];
    if (klen > b.size()) return {};
    const size_t clen = b.size() - klen;
    return clen != 0u ? std::string_view(reinterpret_cast<const char*>(b.data() + klen), clen) : std::string_view();
  }
  return {};
}

/// Custom event name (`NV_TABLE_CUSTOM` + `NV_EVENT_FLAG_CUSTOM_NAMED`).
[[nodiscard]] inline std::string_view event_custom_name(const NvEvent& ev, NvEventBatch batch) noexcept {
  if ((ev.flags & NV_EVENT_FLAG_CUSTOM_NAMED) == 0u) return {};
  const std::span<const uint8_t> b = event_bytes(ev, batch);
  const uint32_t nlen = ev.payload[0];
  if (nlen == 0u || nlen > b.size()) return {};
  return std::string_view(reinterpret_cast<const char*>(b.data()), nlen);
}

/// Custom event raw payload bytes following the name prefix.
[[nodiscard]] inline std::span<const uint8_t> event_custom_data(const NvEvent& ev, NvEventBatch batch) noexcept {
  const std::span<const uint8_t> b = event_bytes(ev, batch);
  if ((ev.flags & NV_EVENT_FLAG_CUSTOM_NAMED) == 0u) return b;
  const uint32_t nlen = ev.payload[0];
  if (nlen > b.size()) return {};
  return b.subspan(nlen);
}

/// Validates one 64-byte event record against `arena` (exact mirror of Rust `validate_one_event`).
[[nodiscard]] inline bool validate_event_record(const NvEvent& ev, std::span<const uint8_t> arena) noexcept {
  if (ev.bytes.offset > arena.size() || ev.bytes.len > arena.size() - ev.bytes.offset) return false;
  const std::span<const uint8_t> slice =
      ev.bytes.len != 0u ? arena.subspan(ev.bytes.offset, ev.bytes.len) : std::span<const uint8_t>();
  const bool has_utf8 = (ev.flags & NV_EVENT_FLAG_UTF8_BYTES) != 0u;
  const bool has_inline = (ev.flags & NV_EVENT_FLAG_INLINE_KEY_UTF8) != 0u;
  const bool has_split = (ev.flags & NV_EVENT_FLAG_KEY_SPLIT_BYTES) != 0u;
  const bool has_custom = (ev.flags & NV_EVENT_FLAG_CUSTOM_NAMED) != 0u;
  if ((has_inline && has_split) || (has_custom && (has_inline || has_split))) return false;
  if (has_utf8 && !slice.empty() && nv_utf8_valid(slice.data(), slice.size()) == 0) return false;
  if (has_inline) {
    const uint32_t klen = ev.payload[1];
    if (klen > NV_EVENT_INLINE_KEY_CAP) return false;
    if (klen != 0u && nv_utf8_valid(reinterpret_cast<const uint8_t*>(&ev.payload[2]), klen) == 0) return false;
  }
  if (has_split) {
    const uint32_t klen = ev.payload[1];
    if (klen > slice.size()) return false;
    if (has_utf8) {
      if (klen < slice.size() && (slice[klen] & 0xC0u) == 0x80u) return false;  // not a UTF-8 char boundary
    } else {
      if ((klen != 0u && nv_utf8_valid(slice.data(), klen) == 0) ||
          (klen < slice.size() && nv_utf8_valid(slice.data() + klen, slice.size() - klen) == 0)) {
        return false;
      }
    }
  }
  if (has_custom) {
    const uint32_t nlen = ev.payload[0];
    if (nlen > slice.size()) return false;
    if (nlen != 0u && nv_utf8_valid(slice.data(), nlen) == 0) return false;
  }
  if (ev.table == NV_TABLE_DRAG_DROP) {
    if (slice.size() > NV_DRAG_MAX_PAYLOAD_BYTES) return false;
    if (!slice.empty() &&
        (ev.event == static_cast<uint32_t>(NV_DRAG_DROP_EVENT_DRAG_MOVE) ||
         ev.event == static_cast<uint32_t>(NV_DRAG_DROP_EVENT_DRAG_OVER) ||
         ev.event == static_cast<uint32_t>(NV_DRAG_DROP_EVENT_DRAG_LEAVE))) {
      return false;
    }
  }
  return true;
}

/// Validates an entire FFI `NvEventBatch` in a single linear pass.
[[nodiscard]] inline bool validate_event_batch(NvEventBatch batch) noexcept {
  if (batch.event_count != 0u && batch.events == nullptr) return false;
  if (batch.bytes_len != 0u && batch.bytes == nullptr) return false;
  const std::span<const uint8_t> arena = batch_bytes(batch);
  for (uint32_t i = 0u; i < batch.event_count; ++i) {
    if (!validate_event_record(batch.events[i], arena)) return false;
  }
  return true;
}

/// Packs up to `NV_EVENT_INLINE_KEY_CAP` (16) UTF-8 key bytes into `payload[2..6]` with length
/// in `payload[1]` (exact mirror of Rust `NvEvent::pack_inline_key`).
[[nodiscard]] inline bool pack_inline_key(uint32_t (&payload)[6], std::string_view key) noexcept {
  if (key.size() > NV_EVENT_INLINE_KEY_CAP) return false;
  uint8_t buf[NV_EVENT_INLINE_KEY_CAP]{};
  if (!key.empty()) std::memcpy(buf, key.data(), key.size());
  payload[1] = static_cast<uint32_t>(key.size());
  payload[2] = nv_load_u32_le(buf + 0u);
  payload[3] = nv_load_u32_le(buf + 4u);
  payload[4] = nv_load_u32_le(buf + 8u);
  payload[5] = nv_load_u32_le(buf + 12u);
  return true;
}

/// Reusable owned batch of 64-byte-aligned `NvEvent` records + flat byte arena.
///
/// Steady-state `assign` / `push_*` after `clear` make zero heap allocations. Moving transfers
/// both buffers with no pointer rebasing.
class OwnedEvents {
 public:
  OwnedEvents() noexcept = default;
  OwnedEvents(const OwnedEvents&) = delete;
  OwnedEvents& operator=(const OwnedEvents&) = delete;
  OwnedEvents(OwnedEvents&&) noexcept = default;
  OwnedEvents& operator=(OwnedEvents&&) noexcept = default;

  void swap(OwnedEvents& other) noexcept {
    events_.swap(other.events_);
    bytes_.swap(other.bytes_);
  }

  /// Replaces contents with an owned copy of `batch`. Null pointers with non-zero counts copy as
  /// empty; any out-of-bounds event byte span is zeroed so reads stay memory-safe.
  void assign(NvEventBatch batch) {
    clear();
    if (batch.events == nullptr || batch.event_count == 0u) return;
    const uint32_t blen = batch.bytes != nullptr ? batch.bytes_len : 0u;
    events_.assign(batch.events, batch.events + batch.event_count);
    if (blen != 0u) bytes_.assign(batch.bytes, batch.bytes + blen);
    for (NvEvent& ev : events_) {
      ev.surface = canonical_event_handle(ev.surface);
      ev.node = canonical_event_handle(ev.node);
      if (ev.bytes.offset > blen || ev.bytes.len > blen - ev.bytes.offset) {
        ev.bytes = RawEventBytes{0u, 0u};
        ev.flags &= ~kEventInternalFramingMask;
      }
    }
  }

  /// Empties the batch while keeping both slabs' capacities.
  void clear() noexcept {
    events_.clear();
    bytes_.clear();
  }

  void reserve(size_t event_cap, size_t byte_cap) {
    events_.reserve(event_cap);
    bytes_.reserve(byte_cap);
  }

  [[nodiscard]] std::span<const NvEvent> events() const noexcept { return events_; }
  [[nodiscard]] std::span<const uint8_t> bytes() const noexcept { return bytes_; }
  [[nodiscard]] bool empty() const noexcept { return events_.empty(); }
  [[nodiscard]] size_t size() const noexcept { return events_.size(); }

  /// Borrowed FFI view (64-byte-aligned `events` pointer; valid until the next mutation).
  [[nodiscard]] NvEventBatch batch() const noexcept {
    return NvEventBatch{
        events_.empty() ? nullptr : events_.data(),
        bytes_.empty() ? nullptr : bytes_.data(),
        static_cast<uint32_t>(events_.size()),
        static_cast<uint32_t>(bytes_.size()),
    };
  }

  /// Appends a raw event and its arena slice (rejecting overflow past 32-bit wire limits).
  bool push_raw(NvEvent ev, std::span<const uint8_t> data = {}) {
    if (events_.size() >= std::numeric_limits<uint32_t>::max()) return false;
    RawEventBytes span{0u, 0u};
    if (!append_bytes(data, &span)) return false;
    ev.surface = canonical_event_handle(ev.surface);
    ev.node = canonical_event_handle(ev.node);
    ev.bytes = span;
    events_.push_back(ev);
    return true;
  }

  bool push_press(uint32_t surface, uint32_t node, uint64_t ts, float x, float y) {
    return push_interaction(surface, node, ts, NV_INTERACTION_EVENT_PRESS, 0u,
                            {std::bit_cast<uint32_t>(x), std::bit_cast<uint32_t>(y), 0u, 0u, 0u, 0u});
  }

  bool push_context_menu(uint32_t surface, uint32_t node, uint64_t ts, float x, float y) {
    return push_interaction(surface, node, ts, NV_INTERACTION_EVENT_CONTEXT_MENU, 0u,
                            {std::bit_cast<uint32_t>(x), std::bit_cast<uint32_t>(y), 0u, 0u, 0u, 0u});
  }

  bool push_focus(uint32_t surface, uint32_t node, uint64_t ts) {
    return push_interaction(surface, node, ts, NV_INTERACTION_EVENT_FOCUS, 0u, {});
  }

  bool push_blur(uint32_t surface, uint32_t node, uint64_t ts) {
    return push_interaction(surface, node, ts, NV_INTERACTION_EVENT_BLUR, 0u, {});
  }

  /// A targeted pointer event; `is_primary` is W3C `isPrimary`.
  bool push_pointer(uint32_t surface, uint32_t node, uint64_t ts, NvInteractionEvent kind, float x, float y,
                    uint32_t pointer_id = 0u, uint32_t flags = 0u, uint16_t buttons = 0u, uint8_t pointer_type = 0u,
                    bool is_primary = false) {
    return push_interaction(surface, node, ts, kind, flags & ~(kEventInternalFramingMask | kPointerBuilderBits),
                            {std::bit_cast<uint32_t>(x), std::bit_cast<uint32_t>(y), pointer_id,
                             pointer_word3(buttons, pointer_type, is_primary), 0u, 0u});
  }

  /// An untargeted OS pointer sample (`RAW_POINTER`, Rust `push_pointer_raw` /
  /// `try_push_pointer_raw_ext`) the core resolves against the laid-out scene: hit test, W3C
  /// capture, `isPrimary`, `:hover` / `:active`. `ext` adds the `NvPointerExt` record followed by
  /// `coalesced` (its `coalesced_count` is set from them), every value clamped into the range
  /// ingress accepts (non-finite: 0), as the TS / Dart / Swift / Java writers do.
  bool push_pointer_raw(uint32_t surface, uint64_t ts, NvInteractionEvent kind, float x, float y,
                        uint32_t pointer_id, uint32_t flags = 0u, uint16_t buttons = 0u, uint8_t pointer_type = 0u,
                        const NvPointerExt* ext = nullptr, std::span<const NvPointerSample> coalesced = {}) {
    static_assert(std::endian::native == std::endian::little, "NvPointerExt bytes are little-endian");
    static_assert(sizeof(NvPointerExt) == NV_POINTER_EXT_SIZE && sizeof(NvPointerSample) == NV_POINTER_SAMPLE_SIZE);
    NvEvent ev = make_base(NV_TABLE_INTERACTION, surface, 0u, ts, static_cast<uint32_t>(kind));
    ev.flags = (flags & ~(kEventInternalFramingMask | kPointerBuilderBits)) | NV_EVENT_FLAG_RAW_POINTER;
    const uint32_t payload[6] = {std::bit_cast<uint32_t>(x), std::bit_cast<uint32_t>(y), pointer_id,
                                 pointer_word3(buttons, pointer_type, false), 0u, 0u};
    std::memcpy(ev.payload, payload, sizeof(payload));
    if (ext == nullptr) return push_raw(ev);
    if (coalesced.size() > NV_POINTER_MAX_COALESCED) return false;
    // Only the written prefix is read (no 1.5 KiB zero-fill per sample).
    std::array<uint8_t, NV_POINTER_EXT_SIZE + NV_POINTER_MAX_COALESCED * NV_POINTER_SAMPLE_SIZE> bytes;
    const auto fit = [](float v, float lo, float hi) noexcept { return std::isfinite(v) ? std::clamp(v, lo, hi) : 0.0f; };
    constexpr float kMax = std::numeric_limits<float>::max();
    NvPointerExt rec{fit(ext->pressure, 0.0f, 1.0f),  fit(ext->tangential_pressure, -1.0f, 1.0f),
                     fit(ext->tilt_x, -90.0f, 90.0f), fit(ext->tilt_y, -90.0f, 90.0f),
                     fit(ext->twist, 0.0f, 359.0f),   fit(ext->width, 0.0f, kMax),
                     fit(ext->height, 0.0f, kMax),    static_cast<uint32_t>(coalesced.size())};
    std::memcpy(bytes.data(), &rec, NV_POINTER_EXT_SIZE);
    for (size_t i = 0; i < coalesced.size(); ++i) {
      NvPointerSample s = coalesced[i];
      s.pressure = fit(s.pressure, 0.0f, 1.0f);
      std::memcpy(bytes.data() + NV_POINTER_EXT_SIZE + i * NV_POINTER_SAMPLE_SIZE, &s, NV_POINTER_SAMPLE_SIZE);
    }
    ev.flags |= NV_EVENT_FLAG_POINTER_EXT;
    return push_raw(ev, std::span<const uint8_t>(bytes.data(), NV_POINTER_EXT_SIZE + coalesced.size_bytes()));
  }

  /// An untargeted OS trackpad sample (`RAW_POINTER`, Rust `try_push_trackpad_raw`): `Magnify` (`delta`: scale
  /// `> 0`) or `Rotate` (clockwise radians) at `(x, y)`, modifiers only; `false` if ingress would reject it.
  bool push_trackpad_raw(uint32_t surface, uint64_t ts, NvInteractionEvent kind, float x, float y, float delta,
                         NvTrackpadPhase phase, uint32_t flags = 0u) {
    const bool magnify = kind == NV_INTERACTION_EVENT_MAGNIFY, ok = std::isfinite(x) && std::isfinite(y) && std::isfinite(delta);
    if (!ok || (!magnify && kind != NV_INTERACTION_EVENT_ROTATE) || (magnify && delta <= 0.0f) || phase > NV_TRACKPAD_PHASE_CANCELLED) return false;
    return push_interaction(surface, 0u, ts, kind, (flags & kModifierFlags) | NV_EVENT_FLAG_RAW_POINTER,
                            {std::bit_cast<uint32_t>(x), std::bit_cast<uint32_t>(y), std::bit_cast<uint32_t>(delta),
                             static_cast<uint32_t>(phase), 0u, 0u});
  }

  bool push_wheel(uint32_t surface, uint32_t node, uint64_t ts, float dx, float dy, uint32_t flags = 0u) {
    return push_interaction(surface, node, ts, NV_INTERACTION_EVENT_WHEEL, flags & ~kEventInternalFramingMask,
                            {std::bit_cast<uint32_t>(dx), std::bit_cast<uint32_t>(dy), 0u, 0u, 0u, 0u});
  }

  /// Appends a keyboard event (`KeyDown` / `KeyUp`), rejecting non-UTF-8 `key` or `code`.
  bool push_key(uint32_t surface, uint32_t node, uint64_t ts, NvInteractionEvent kind, std::string_view key,
                std::string_view code = {}, uint32_t flags = 0u, uint32_t key_code = 0u) {
    if (!utf8_ok(key) || !utf8_ok(code)) return false;
    NvEvent ev = make_base(NV_TABLE_INTERACTION, surface, node, ts, static_cast<uint32_t>(kind));
    ev.payload[0] = key_code;
    const uint32_t base_flags = flags & ~kEventInternalFramingMask;
    if (pack_inline_key(ev.payload, key)) {
      ev.flags = base_flags | NV_EVENT_FLAG_INLINE_KEY_UTF8 | (code.empty() ? 0u : NV_EVENT_FLAG_UTF8_BYTES);
      return push_raw(ev, str_bytes(code));
    }
    if (events_.size() >= std::numeric_limits<uint32_t>::max()) return false;
    if (key.size() > std::numeric_limits<uint32_t>::max()) return false;
    RawEventBytes span{0u, 0u};
    if (!append_pair(str_bytes(key), str_bytes(code), &span)) return false;
    ev.flags = base_flags | NV_EVENT_FLAG_KEY_SPLIT_BYTES | NV_EVENT_FLAG_UTF8_BYTES;
    ev.payload[1] = static_cast<uint32_t>(key.size());
    ev.bytes = span;
    events_.push_back(ev);
    return true;
  }

  bool push_scroll(uint32_t surface, uint32_t node, uint64_t ts, float x, float y, float content_w, float content_h) {
    return push_scroll_kind(surface, node, ts, NV_SCROLL_EVENT_SCROLL, x, y, content_w, content_h);
  }

  bool push_scroll_snap(uint32_t surface, uint32_t node, uint64_t ts, float x, float y, float content_w,
                        float content_h) {
    return push_scroll_kind(surface, node, ts, NV_SCROLL_EVENT_SNAP, x, y, content_w, content_h);
  }

  bool push_layout(uint32_t surface, uint32_t node, uint64_t ts, float x, float y, float width, float height) {
    NvEvent ev = make_base(NV_TABLE_LAYOUT, surface, node, ts, NV_LAYOUT_EVENT_LAYOUT);
    ev.payload[0] = std::bit_cast<uint32_t>(x);
    ev.payload[1] = std::bit_cast<uint32_t>(y);
    ev.payload[2] = std::bit_cast<uint32_t>(width);
    ev.payload[3] = std::bit_cast<uint32_t>(height);
    return push_raw(ev);
  }

  /// Appends an `nv.custom` named event (`name` + raw binary `data`), rejecting non-UTF-8 `name`.
  bool push_custom(uint32_t surface, uint32_t node, uint64_t ts, std::string_view name,
                   std::span<const uint8_t> data = {}, uint32_t flags = 0u) {
    if (!utf8_ok(name) || events_.size() >= std::numeric_limits<uint32_t>::max()) return false;
    if (name.size() > std::numeric_limits<uint32_t>::max()) return false;
    RawEventBytes span{0u, 0u};
    if (!append_pair(str_bytes(name), data, &span)) return false;
    NvEvent ev = make_base(NV_TABLE_CUSTOM, surface, node, ts, 0u);
    ev.flags = (flags & ~kEventInternalFramingMask) | NV_EVENT_FLAG_CUSTOM_NAMED;
    ev.payload[0] = static_cast<uint32_t>(name.size());
    ev.bytes = span;
    events_.push_back(ev);
    return true;
  }

  /// Appends an arbitrary module/table event (`table`, `event_id`, caller `flags`, 6 inline
  /// `words`, and optional raw binary `data`), stripping internal framing bits from `flags`.
  bool push_table_event(uint64_t table, uint32_t surface, uint32_t node, uint64_t ts, uint32_t event_id,
                        uint32_t flags = 0u, std::array<uint32_t, 6> words = {},
                        std::span<const uint8_t> data = {}) {
    NvEvent ev = make_base(table, surface, node, ts, event_id);
    ev.flags = flags & ~kEventInternalFramingMask;
    for (size_t i = 0u; i < 6u; ++i) ev.payload[i] = words[i];
    return push_raw(ev, data);
  }

  /// Appends an arbitrary module/table event carrying validated UTF-8 `text` (`UTF8_BYTES` set),
  /// rejecting malformed UTF-8 before touching the slabs.
  bool push_table_event_text(uint64_t table, uint32_t surface, uint32_t node, uint64_t ts, uint32_t event_id,
                             std::string_view text, uint32_t flags = 0u, std::array<uint32_t, 6> words = {}) {
    if (!utf8_ok(text)) return false;
    NvEvent ev = make_base(table, surface, node, ts, event_id);
    ev.flags = (flags & ~kEventInternalFramingMask) | NV_EVENT_FLAG_UTF8_BYTES;
    for (size_t i = 0u; i < 6u; ++i) ev.payload[i] = words[i];
    return push_raw(ev, str_bytes(text));
  }

  /// Appends this batch as a little-endian `NV0V` v2 wire frame into `out`.
  void encode_wire(std::vector<uint8_t>& out) const {
    const size_t ev_bytes = events_.size() * NV_EVENT_SIZE;
    const size_t start = out.size();
    out.resize(start + kEventWireHeaderSize + ev_bytes + bytes_.size());
    uint8_t* p = out.data() + start;
    nv_store_u32_le(p + 0u, kEventWireMagic);
    nv_store_u16_le(p + 4u, kEventWireVersion);
    nv_store_u32_le(p + 6u, static_cast<uint32_t>(events_.size()));
    nv_store_u32_le(p + 10u, static_cast<uint32_t>(bytes_.size()));
    if (ev_bytes != 0u) std::memcpy(p + kEventWireHeaderSize, events_.data(), ev_bytes);
    if (!bytes_.empty()) std::memcpy(p + kEventWireHeaderSize + ev_bytes, bytes_.data(), bytes_.size());
  }

  [[nodiscard]] std::vector<uint8_t> to_wire_bytes() const {
    std::vector<uint8_t> out;
    encode_wire(out);
    return out;
  }

  /// Decodes and validates an `NV0V` v2 wire frame (exact mirror of Rust `EventBatchBuf::decode_wire`).
  [[nodiscard]] static std::optional<OwnedEvents> decode_wire(std::span<const uint8_t> raw) {
    if (raw.size() < kEventWireHeaderSize) return std::nullopt;
    if (nv_load_u32_le(raw.data() + 0u) != kEventWireMagic) return std::nullopt;
    if (nv_load_u16_le(raw.data() + 4u) != kEventWireVersion) return std::nullopt;
    const uint32_t count = nv_load_u32_le(raw.data() + 6u);
    const uint32_t blen = nv_load_u32_le(raw.data() + 10u);
    const uint64_t ev_bytes = uint64_t{count} * NV_EVENT_SIZE;
    const uint64_t expected = kEventWireHeaderSize + ev_bytes + uint64_t{blen};
    if (expected != raw.size()) return std::nullopt;
    const std::span<const uint8_t> arena = raw.subspan(static_cast<size_t>(kEventWireHeaderSize + ev_bytes), blen);
    OwnedEvents out;
    out.events_.resize(count);
    for (uint32_t i = 0u; i < count; ++i) {
      std::memcpy(&out.events_[i], raw.data() + kEventWireHeaderSize + size_t{i} * NV_EVENT_SIZE, NV_EVENT_SIZE);
      out.events_[i].surface = canonical_event_handle(out.events_[i].surface);
      out.events_[i].node = canonical_event_handle(out.events_[i].node);
      if (!validate_event_record(out.events_[i], arena)) return std::nullopt;
    }
    if (blen != 0u) out.bytes_.assign(arena.begin(), arena.end());
    return out;
  }

 private:
  [[nodiscard]] static bool utf8_ok(std::string_view s) noexcept {
    return s.empty() || nv_utf8_valid(reinterpret_cast<const uint8_t*>(s.data()), s.size()) != 0;
  }

  [[nodiscard]] static std::span<const uint8_t> str_bytes(std::string_view s) noexcept {
    return s.empty() ? std::span<const uint8_t>()
                     : std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(s.data()), s.size());
  }

  [[nodiscard]] static NvEvent make_base(uint64_t table, uint32_t surface, uint32_t node, uint64_t ts,
                                          uint32_t event_id) noexcept {
    NvEvent ev{};
    ev.timestamp = ts;
    ev.table = table;
    ev.surface = canonical_event_handle(surface);
    ev.node = canonical_event_handle(node);
    ev.event = event_id;
    return ev;
  }

  bool push_interaction(uint32_t surface, uint32_t node, uint64_t ts, NvInteractionEvent kind, uint32_t flags,
                        const uint32_t (&payload)[6]) {
    NvEvent ev = make_base(NV_TABLE_INTERACTION, surface, node, ts, static_cast<uint32_t>(kind));
    ev.flags = flags;
    for (size_t i = 0u; i < 6u; ++i) ev.payload[i] = payload[i];
    return push_raw(ev);
  }

  bool push_scroll_kind(uint32_t surface, uint32_t node, uint64_t ts, NvScrollEvent kind, float x, float y,
                        float content_w, float content_h) {
    NvEvent ev = make_base(NV_TABLE_SCROLL, surface, node, ts, static_cast<uint32_t>(kind));
    ev.payload[0] = std::bit_cast<uint32_t>(x);
    ev.payload[1] = std::bit_cast<uint32_t>(y);
    ev.payload[2] = std::bit_cast<uint32_t>(content_w);
    ev.payload[3] = std::bit_cast<uint32_t>(content_h);
    return push_raw(ev);
  }

  bool append_bytes(std::span<const uint8_t> data, RawEventBytes* out) {
    if (data.empty()) {
      *out = RawEventBytes{0u, 0u};
      return true;
    }
    const uint64_t max32 = std::numeric_limits<uint32_t>::max();
    if (bytes_.size() > max32 || data.size() > max32 - bytes_.size()) return false;
    const auto off = static_cast<uint32_t>(bytes_.size());
    bytes_.insert(bytes_.end(), data.begin(), data.end());
    *out = RawEventBytes{off, static_cast<uint32_t>(data.size())};
    return true;
  }

  bool append_pair(std::span<const uint8_t> first, std::span<const uint8_t> second, RawEventBytes* out) {
    const uint64_t max32 = std::numeric_limits<uint32_t>::max();
    if (first.size() > max32 || second.size() > max32 - first.size()) return false;
    const uint64_t total = first.size() + second.size();
    if (total == 0u) {
      *out = RawEventBytes{0u, 0u};
      return true;
    }
    if (bytes_.size() > max32 || total > max32 - bytes_.size()) return false;
    const auto off = static_cast<uint32_t>(bytes_.size());
    if (!first.empty()) bytes_.insert(bytes_.end(), first.begin(), first.end());
    if (!second.empty()) bytes_.insert(bytes_.end(), second.begin(), second.end());
    *out = RawEventBytes{off, static_cast<uint32_t>(total)};
    return true;
  }

  std::vector<NvEvent, AlignedAllocator<NvEvent, NV_EVENT_ALIGN>> events_;
  std::vector<uint8_t> bytes_;
};

static_assert(std::is_nothrow_move_constructible_v<OwnedEvents> && std::is_nothrow_move_assignable_v<OwnedEvents>,
              "HostSession::pump hands batches around by move");

}  // namespace nv::host
