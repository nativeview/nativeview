// NV host runtime: uniform 64-byte `NvEvent` batch ownership (`OwnedEvents`), builders, ingress
// validation, and `NV0V` v2 binary wire codec (zero-copy field accessors: `event_view.hpp`).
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
#include "event_view.hpp"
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

/// `payload[3]`: `buttons | type << 16 | isPrimary << 24`.
[[nodiscard]] constexpr uint32_t pointer_word3(uint16_t buttons, uint8_t pointer_type, bool is_primary) noexcept {
  return static_cast<uint32_t>(buttons) | (static_cast<uint32_t>(pointer_type) << NV_POINTER_TYPE_SHIFT) |
         (is_primary ? NV_POINTER_PRIMARY_BIT : 0u);
}
/// Flags only the pointer builders set (norm, raw, extension record, scrub).
inline constexpr uint32_t kPointerBuilderBits =
    NV_EVENT_FLAG_TARGET_LOCAL_NORM | NV_EVENT_FLAG_RAW_POINTER | NV_EVENT_FLAG_POINTER_EXT | NV_EVENT_FLAG_SCRUB;
/// Modifier flags a trackpad sample keeps (Rust `EventFlags::MOD_MASK`).
inline constexpr uint32_t kModifierFlags = NV_EVENT_FLAG_MOD_META | NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_MOD_SHIFT |
                                           NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_MOD_REPEAT;

/// One borrowed file or image entry to serialize into an `NV_INTERACTION_EVENT_PASTE` event.
struct PasteFileSpan {
  std::string_view name;
  std::string_view mime;
  std::span<const uint8_t> bytes;
};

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
  if (ev.table == NV_TABLE_INTERACTION && ev.event == static_cast<uint32_t>(NV_INTERACTION_EVENT_PASTE)) {
    if ((ev.flags & (kEventInternalFramingMask | kPointerBuilderBits)) != 0u) return false;
    if (ev.payload[4] != 0u || ev.payload[5] != 0u || ev.payload[1] > NV_PASTE_MAX_FILES ||
        slice.size() > NV_PASTE_MAX_PAYLOAD_BYTES) {
      return false;
    }
    const uint32_t pf = ev.payload[0], fc = ev.payload[1], tl = ev.payload[2], hl = ev.payload[3];
    if ((pf & ~(NV_PASTE_FLAG_HAS_TEXT | NV_PASTE_FLAG_HAS_HTML | NV_PASTE_FLAG_HAS_FILES | NV_PASTE_FLAG_TRUNCATED)) != 0u) return false;
    if ((tl > 0u && (pf & NV_PASTE_FLAG_HAS_TEXT) == 0u) || (hl > 0u && (pf & NV_PASTE_FLAG_HAS_HTML) == 0u) ||
        ((fc > 0u) != ((pf & NV_PASTE_FLAG_HAS_FILES) != 0u))) return false;
    if (tl == 0u && hl == 0u && fc == 0u) return slice.empty();
    if (slice.size() < NV_PASTE_HEADER_BYTES || nv_load_u32_le(slice.data()) != NV_PASTE_WIRE_MAGIC ||
        nv_load_u32_le(slice.data() + 4u) != tl || nv_load_u32_le(slice.data() + 8u) != hl ||
        nv_load_u32_le(slice.data() + 12u) != fc) return false;
    size_t pos = NV_PASTE_HEADER_BYTES;
    if (tl > slice.size() - pos || (tl != 0u && nv_utf8_valid(slice.data() + pos, tl) == 0)) return false;
    pos += tl;
    if (hl > slice.size() - pos || (hl != 0u && nv_utf8_valid(slice.data() + pos, hl) == 0)) return false;
    pos += hl;
    for (uint32_t i = 0u; i < fc; ++i) {
      if (slice.size() - pos < NV_PASTE_FILE_HEADER_BYTES) return false;
      const uint32_t nl = nv_load_u32_le(slice.data() + pos), ml = nv_load_u32_le(slice.data() + pos + 4u),
                     dl = nv_load_u32_le(slice.data() + pos + 8u);
      pos += NV_PASTE_FILE_HEADER_BYTES;
      if (nl > slice.size() - pos || (nl != 0u && nv_utf8_valid(slice.data() + pos, nl) == 0)) return false;
      pos += nl;
      if (ml > slice.size() - pos || (ml != 0u && nv_utf8_valid(slice.data() + pos, ml) == 0)) return false;
      pos += ml;
      if (dl > slice.size() - pos) return false;
      pos += dl;
    }
    return pos == slice.size();
  }
  if (ev.table == NV_TABLE_LAYOUT && ev.event == static_cast<uint32_t>(NV_LAYOUT_EVENT_VISIBILITY)) {
    if (!slice.empty() || (ev.flags & (kEventInternalFramingMask | kPointerBuilderBits)) != 0u ||
        (ev.payload[0] & ~(NV_VISIBILITY_FLAG_VISIBLE | NV_VISIBILITY_FLAG_INITIAL)) != 0u ||
        ev.payload[4] != 0u || ev.payload[5] != 0u) return false;
    const float r = std::bit_cast<float>(ev.payload[1]), w = std::bit_cast<float>(ev.payload[2]),
                h = std::bit_cast<float>(ev.payload[3]);
    return std::isfinite(r) && r >= 0.0f && r <= 1.0f && std::isfinite(w) && w >= 0.0f && std::isfinite(h) && h >= 0.0f;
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

  /// A press-drag-release scrub sample (`NV_EVENT_FLAG_SCRUB`, Rust `push_pointer_scrub`) of the
  /// contact that opened a menu: `POINTER_DOWN` starts where it rests, `POINTER_MOVE` highlights,
  /// `POINTER_UP` activates, `POINTER_CANCEL` ends. The host-tested target is `node`, or the
  /// host-owned row `host_row` (nonzero token) when `node` is 0; both 0 = over nothing.
  bool push_pointer_scrub(uint32_t surface, uint64_t ts, NvInteractionEvent kind, float x, float y,
                          uint32_t pointer_id, uint8_t pointer_type, uint32_t node, uint32_t host_row = 0u) {
    return push_interaction(surface, node, ts, kind, NV_EVENT_FLAG_SCRUB,
                            {std::bit_cast<uint32_t>(x), std::bit_cast<uint32_t>(y), pointer_id,
                             pointer_word3(0u, pointer_type, true), node == 0u ? host_row : 0u, 0u});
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
  /// `phase` is a raw `NV_TRACKPAD_PHASE_*` word, so an out-of-range value is refused instead of being
  /// forged into an `NvTrackpadPhase` (undefined behavior).
  bool push_trackpad_raw(uint32_t surface, uint64_t ts, NvInteractionEvent kind, float x, float y, float delta,
                         uint32_t phase, uint32_t flags = 0u) {
    const bool magnify = kind == NV_INTERACTION_EVENT_MAGNIFY, ok = std::isfinite(x) && std::isfinite(y) && std::isfinite(delta);
    const bool phase_ok = phase <= static_cast<uint32_t>(NV_TRACKPAD_PHASE_CANCELLED);
    if (!ok || !phase_ok || (!magnify && kind != NV_INTERACTION_EVENT_ROTATE) || (magnify && delta <= 0.0f)) return false;
    return push_interaction(surface, 0u, ts, kind, (flags & kModifierFlags) | NV_EVENT_FLAG_RAW_POINTER,
                            {std::bit_cast<uint32_t>(x), std::bit_cast<uint32_t>(y), std::bit_cast<uint32_t>(delta),
                             phase, 0u, 0u});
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

  /// Appends an `NV_INTERACTION_EVENT_PASTE` event directly into the arena (bounded by
  /// `NV_PASTE_MAX_FILES` / `NV_PASTE_MAX_PAYLOAD_BYTES`, setting `NV_PASTE_FLAG_TRUNCATED` on overflow).
  bool push_paste(uint32_t surface, uint32_t node, uint64_t ts, std::optional<std::string_view> text,
                  std::optional<std::string_view> html = std::nullopt, std::span<const PasteFileSpan> files = {},
                  bool truncated = false, uint32_t flags = 0u) {
    if (events_.size() >= std::numeric_limits<uint32_t>::max()) return false;
    if ((text && !utf8_ok(*text)) || (html && !utf8_ok(*html))) return false;
    const size_t tlen = text ? text->size() : 0u, hlen = html ? html->size() : 0u;
    size_t total = NV_PASTE_HEADER_BYTES + tlen + hlen;
    if (total > NV_PASTE_MAX_PAYLOAD_BYTES) return false;
    size_t kept_files = 0u;
    for (const PasteFileSpan& f : files) {
      if (kept_files >= NV_PASTE_MAX_FILES) { truncated = true; break; }
      if (!utf8_ok(f.name) || !utf8_ok(f.mime)) return false;
      const uint64_t need = uint64_t{NV_PASTE_FILE_HEADER_BYTES} + f.name.size() + f.mime.size() + f.bytes.size();
      if (need > NV_PASTE_MAX_PAYLOAD_BYTES - total) { truncated = true; break; }
      total += static_cast<size_t>(need);
      ++kept_files;
    }
    uint32_t pflags = (text ? NV_PASTE_FLAG_HAS_TEXT : 0u) | (html ? NV_PASTE_FLAG_HAS_HTML : 0u) |
                      (kept_files > 0u ? NV_PASTE_FLAG_HAS_FILES : 0u) | (truncated ? NV_PASTE_FLAG_TRUNCATED : 0u);
    NvEvent ev = make_base(NV_TABLE_INTERACTION, surface, node, ts, static_cast<uint32_t>(NV_INTERACTION_EVENT_PASTE));
    ev.flags = flags & ~(kEventInternalFramingMask | kPointerBuilderBits);
    ev.payload[0] = pflags;
    ev.payload[1] = static_cast<uint32_t>(kept_files);
    ev.payload[2] = static_cast<uint32_t>(tlen);
    ev.payload[3] = static_cast<uint32_t>(hlen);
    if (tlen == 0u && hlen == 0u && kept_files == 0u) return push_raw(ev);
    const uint64_t max32 = std::numeric_limits<uint32_t>::max();
    if (bytes_.size() > max32 || total > max32 - bytes_.size()) return false;
    const size_t off = bytes_.size();
    bytes_.resize(off + total);
    uint8_t* p = bytes_.data() + off;
    nv_store_u32_le(p + 0u, NV_PASTE_WIRE_MAGIC);
    nv_store_u32_le(p + 4u, static_cast<uint32_t>(tlen));
    nv_store_u32_le(p + 8u, static_cast<uint32_t>(hlen));
    nv_store_u32_le(p + 12u, static_cast<uint32_t>(kept_files));
    p += NV_PASTE_HEADER_BYTES;
    if (tlen != 0u) { std::memcpy(p, text->data(), tlen); p += tlen; }
    if (hlen != 0u) { std::memcpy(p, html->data(), hlen); p += hlen; }
    for (size_t i = 0u; i < kept_files; ++i) {
      const PasteFileSpan& f = files[i];
      nv_store_u32_le(p + 0u, static_cast<uint32_t>(f.name.size()));
      nv_store_u32_le(p + 4u, static_cast<uint32_t>(f.mime.size()));
      nv_store_u32_le(p + 8u, static_cast<uint32_t>(f.bytes.size()));
      p += NV_PASTE_FILE_HEADER_BYTES;
      if (!f.name.empty()) { std::memcpy(p, f.name.data(), f.name.size()); p += f.name.size(); }
      if (!f.mime.empty()) { std::memcpy(p, f.mime.data(), f.mime.size()); p += f.mime.size(); }
      if (!f.bytes.empty()) { std::memcpy(p, f.bytes.data(), f.bytes.size()); p += f.bytes.size(); }
    }
    ev.bytes = RawEventBytes{static_cast<uint32_t>(off), static_cast<uint32_t>(total)};
    events_.push_back(ev);
    return true;
  }

  bool push_scroll(uint32_t surface, uint32_t node, uint64_t ts, float x, float y, float content_w, float content_h) {
    return push_scroll_kind(surface, node, ts, NV_SCROLL_EVENT_SCROLL, x, y, content_w, content_h);
  }

  bool push_scroll_snap(uint32_t surface, uint32_t node, uint64_t ts, float x, float y, float content_w,
                        float content_h, uint32_t item_index_plus_one = 0u) {
    return push_scroll_kind(surface, node, ts, NV_SCROLL_EVENT_SNAP, x, y, content_w, content_h, item_index_plus_one);
  }

  bool push_scroll_prepare(uint32_t surface, uint32_t node, uint64_t ts, float x, float y, float width, float height) {
    return push_scroll_kind(surface, node, ts, NV_SCROLL_EVENT_PREPARE, x, y, width, height);
  }

  bool push_layout(uint32_t surface, uint32_t node, uint64_t ts, float x, float y, float width, float height) {
    NvEvent ev = make_base(NV_TABLE_LAYOUT, surface, node, ts, NV_LAYOUT_EVENT_LAYOUT);
    ev.payload[0] = std::bit_cast<uint32_t>(x);
    ev.payload[1] = std::bit_cast<uint32_t>(y);
    ev.payload[2] = std::bit_cast<uint32_t>(width);
    ev.payload[3] = std::bit_cast<uint32_t>(height);
    return push_raw(ev);
  }

  bool push_resize(uint32_t surface, uint32_t node, uint64_t ts, float width, float height) {
    NvEvent ev = make_base(NV_TABLE_LAYOUT, surface, node, ts, NV_LAYOUT_EVENT_RESIZE);
    ev.payload[0] = std::bit_cast<uint32_t>(0.0f);
    ev.payload[1] = std::bit_cast<uint32_t>(0.0f);
    ev.payload[2] = std::bit_cast<uint32_t>(width);
    ev.payload[3] = std::bit_cast<uint32_t>(height);
    return push_raw(ev);
  }

  bool push_visibility(uint32_t surface, uint32_t node, uint64_t ts, bool visible, float ratio,
                       float visible_width, float visible_height, bool initial = false) {
    NvEvent ev = make_base(NV_TABLE_LAYOUT, surface, node, ts, NV_LAYOUT_EVENT_VISIBILITY);
    ev.payload[0] = (visible ? NV_VISIBILITY_FLAG_VISIBLE : 0u) | (initial ? NV_VISIBILITY_FLAG_INITIAL : 0u);
    ev.payload[1] = std::bit_cast<uint32_t>(std::isfinite(ratio) ? std::clamp(ratio, 0.0f, 1.0f) : 0.0f);
    ev.payload[2] = std::bit_cast<uint32_t>(std::isfinite(visible_width) && visible_width > 0.0f ? visible_width : 0.0f);
    ev.payload[3] = std::bit_cast<uint32_t>(std::isfinite(visible_height) && visible_height > 0.0f ? visible_height : 0.0f);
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
                        float content_w, float content_h, uint32_t word4 = 0u) {
    NvEvent ev = make_base(NV_TABLE_SCROLL, surface, node, ts, static_cast<uint32_t>(kind));
    ev.payload[0] = std::bit_cast<uint32_t>(x);
    ev.payload[1] = std::bit_cast<uint32_t>(y);
    ev.payload[2] = std::bit_cast<uint32_t>(content_w);
    ev.payload[3] = std::bit_cast<uint32_t>(content_h);
    ev.payload[4] = word4;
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
