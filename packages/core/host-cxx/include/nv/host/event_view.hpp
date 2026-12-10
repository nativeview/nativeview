// NV host runtime: zero-copy field accessors of one 64-byte `NvEvent` and its `NvEventBatch` byte
// arena (mirrors Rust `nativeview_abi::ValidatedEvent`). Owned batches, builders, ingress validation
// and the wire codec live in `owned_events.hpp`.
#pragma once

#include <bit>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <optional>
#include <span>
#include <string_view>

#include "../generated/nv_abi.generated.h"

namespace nv::host {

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

}  // namespace nv::host
