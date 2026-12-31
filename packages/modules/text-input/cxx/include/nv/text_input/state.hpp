// Shared `nv.text_input` scene-table decoder for desktop C++ leaves (GTK4, Qt Widgets/Quick,
// Windows Win32/D2D). Reads the generated `nv.text_input` table directly from `SceneReader` +
// `TableReader`, including `nv.res.text_input_spans` resource resolution and caching.
#pragma once

#include "nv/text_input/controlled.hpp"
#include "nv/text_input/conversation.hpp"
#include "nv/text_input/hints.hpp"
#include "nv/text_input/nv_text_input_selection_policy.generated.h"
#include "nv/text_input/nv_text_input_tables.generated.h"
#include "nv/text_input/spans.hpp"

#include <nv/host/component_registry.hpp>
#include <nv/host/scene_nodes.hpp>

#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace nv::text_input {

/// Resource kind `Key64` for `nv.res.text_input_spans` (single-sourced from generated table header).
inline constexpr host::Key64 kTextInputSpansKind{NV_TABLE_TEXT_INPUT_SPANS_RESOURCE_KIND};

/// Resource kind `Key64` for `nv.res.conversation_context` (single-sourced from generated table header).
inline constexpr host::Key64 kTextInputConversationContextKind{NV_TABLE_TEXT_INPUT_CONVERSATION_CONTEXT_RESOURCE_KIND};

/// Encodes canonical `spans` into wire bytes for `nv.res.text_input_spans` with exact `xxh64_words`
/// header hash matching Rust `TextInputSpans::write_words`.
[[nodiscard]] inline std::vector<uint8_t> encode_text_input_spans(std::span<const TextInputSpan> spans) {
  std::vector<uint32_t> words;
  words.reserve(kSpansHeaderWords + spans.size() * kSpanEntryWords);
  words.push_back(static_cast<uint32_t>(spans.size()));
  words.push_back(0u);
  words.push_back(0u);
  host::Xxh64Hasher hasher(kTextInputSpansKind.value);
  for (const TextInputSpan& s : spans) {
    const uint32_t style_word = static_cast<uint32_t>(s.font_weight) | (static_cast<uint32_t>(s.flags) << 16u);
    words.push_back(s.start_byte);
    words.push_back(s.end_byte);
    words.push_back(s.color_rgba);
    words.push_back(s.background_rgba);
    words.push_back(style_word);
    hasher.update_u32(s.start_byte);
    hasher.update_u32(s.end_byte);
    hasher.update_u32(s.color_rgba);
    hasher.update_u32(s.background_rgba);
    hasher.update_u32(style_word);
  }
  const uint64_t hash = hasher.digest();
  words[1u] = static_cast<uint32_t>(hash & 0xFFFFFFFFu);
  words[2u] = static_cast<uint32_t>(hash >> 32u);
  std::vector<uint8_t> bytes(words.size() * sizeof(uint32_t));
  std::memcpy(bytes.data(), words.data(), bytes.size());
  return bytes;
}

/// Owned snapshot of one node's `nv.text_input` row.
struct TextInputSnapshot {
  uint32_t events = 0u;  // `NV_TEXT_INPUT_EVENT_SET_*` bits
  std::string value;
  std::string placeholder;
  std::string pattern;
  bool multiline = false;
  bool secure = false;  // raw `secure` flag (use `effective_secure()` for password detection)
  bool read_only = false;
  bool required = false;
  bool blur_on_submit = false;
  uint8_t input_kind = NV_INPUT_KIND_TEXT;
  uint8_t input_mode = NV_INPUT_MODE_TEXT;
  std::optional<uint8_t> autofill;
  uint32_t min_length = 0u;
  uint32_t max_length = 0u;
  uint32_t value_gen = 0u;
  uint32_t spans_res = 0u;        // `nv.res.text_input_spans` resource ID (`0` = none)
  uint32_t selection_start = 0u;  // programmatic selection anchor (UTF-8 byte offset)
  uint32_t selection_end = 0u;    // programmatic selection focus / active caret (UTF-8 byte offset)
  uint32_t selection_gen = 0u;    // `0` = host-owned; bump to apply `(selection_start, selection_end)`
  uint32_t rect_query_start = NV_TEXT_INPUT_RECT_QUERY_LIVE;  // explicit rect query start byte (or LIVE)
  uint32_t rect_query_end = NV_TEXT_INPUT_RECT_QUERY_LIVE;    // explicit rect query end byte (or LIVE)
  uint32_t rect_query_gen = 0u;                               // `0` = idle; bump to answer one rect query
  uint32_t conversation_context_res = 0u;  // `nv.res.conversation_context` resource ID (`0` = none)
  std::optional<uint32_t> placeholder_color_rgba;  // `std::nullopt` = platform default / muted text ink

  [[nodiscard]] constexpr bool wants(NvTextInputEvent ev) const noexcept {
    return (events & event_set_bit(ev)) != 0u;
  }

  [[nodiscard]] constexpr bool effective_secure() const noexcept {
    return is_secure_input(secure, input_kind);
  }

  /// Effective multiline flag: secure/password fields are always single-line on desktop OSes.
  [[nodiscard]] constexpr bool effective_multiline() const noexcept {
    return multiline && !effective_secure();
  }

  [[nodiscard]] constexpr uint8_t effective_mode() const noexcept {
    return static_cast<uint8_t>(effective_input_mode(input_mode, input_kind));
  }

  [[nodiscard]] constexpr bool is_search() const noexcept {
    return input_kind == NV_INPUT_KIND_SEARCH;
  }

  friend bool operator==(const TextInputSnapshot&, const TextInputSnapshot&) = default;
};

/// Decodes one `nv.text_input` row at `node_index` from `table` into `out`.
/// Returns `false` when `node_index` has no row in `table`.
[[nodiscard]] inline bool read_text_input_snapshot(const host::SceneReader& scene,
                                                   const host::TableReader& table,
                                                   uint32_t node_index,
                                                   TextInputSnapshot& out) {
  const std::optional<uint32_t> row_idx = table.row_of_node(node_index);
  if (!row_idx) return false;
  const host::RowRef r(&table, *row_idx, &NV_TABLE_TEXT_INPUT_DESC);
  out.events = r.events(NV_TABLE_TEXT_INPUT_EVENTS_WORD);
  out.value.assign(r.str(NV_TABLE_TEXT_INPUT_VALUE, scene));
  out.placeholder.assign(r.str(NV_TABLE_TEXT_INPUT_PLACEHOLDER, scene));
  out.pattern.assign(r.str(NV_TABLE_TEXT_INPUT_PATTERN, scene));
  out.multiline = r.boolean(NV_TABLE_TEXT_INPUT_MULTILINE);
  out.secure = r.boolean(NV_TABLE_TEXT_INPUT_SECURE);
  out.read_only = r.boolean(NV_TABLE_TEXT_INPUT_READ_ONLY);
  out.required = r.boolean(NV_TABLE_TEXT_INPUT_REQUIRED);
  out.blur_on_submit = r.boolean(NV_TABLE_TEXT_INPUT_BLUR_ON_SUBMIT);
  out.input_kind = static_cast<uint8_t>(r.bits(NV_TABLE_TEXT_INPUT_INPUT_KIND));
  out.input_mode = static_cast<uint8_t>(r.bits(NV_TABLE_TEXT_INPUT_INPUT_MODE));
  const std::optional<uint32_t> af = r.opt_bits(NV_TABLE_TEXT_INPUT_AUTOFILL);
  out.autofill = af ? std::optional<uint8_t>(static_cast<uint8_t>(*af)) : std::nullopt;
  out.min_length = r.opt_u32(NV_TABLE_TEXT_INPUT_MIN_LENGTH).value_or(0u);
  out.max_length = r.opt_u32(NV_TABLE_TEXT_INPUT_MAX_LENGTH).value_or(0u);
  out.value_gen = r.bits(NV_TABLE_TEXT_INPUT_VALUE_GEN);
  out.spans_res = r.bits(NV_TABLE_TEXT_INPUT_SPANS);
  out.selection_start = r.bits(NV_TABLE_TEXT_INPUT_SELECTION_START);
  out.selection_end = r.bits(NV_TABLE_TEXT_INPUT_SELECTION_END);
  out.selection_gen = r.bits(NV_TABLE_TEXT_INPUT_SELECTION_GEN);
  out.rect_query_start = r.bits(NV_TABLE_TEXT_INPUT_RECT_QUERY_START);
  out.rect_query_end = r.bits(NV_TABLE_TEXT_INPUT_RECT_QUERY_END);
  out.rect_query_gen = r.bits(NV_TABLE_TEXT_INPUT_RECT_QUERY_GEN);
  out.conversation_context_res = r.bits(NV_TABLE_TEXT_INPUT_CONVERSATION_CONTEXT);
  out.placeholder_color_rgba = r.opt_u32(NV_TABLE_TEXT_INPUT_PLACEHOLDER_COLOR);
  return true;
}

/// Resolves & decodes `nv.res.text_input_spans` for `snap` via `host::ResourceLookup`.
/// Strictly suppresses styled spans (returning `std::nullopt`) when `spans_res == 0` or
/// `snap.effective_secure()` is true.
[[nodiscard]] inline std::optional<DecodedTextInputSpans> resolve_text_input_spans(
    const TextInputSnapshot& snap, host::ResourceLookup resources) {
  if (snap.spans_res == 0u || snap.effective_secure()) return std::nullopt;
  const std::span<const uint8_t> bytes = resources.get(snap.spans_res, kTextInputSpansKind);
  if (bytes.empty()) return std::nullopt;
  return decode_text_input_spans(bytes);
}

/// Resolves & decodes `nv.res.conversation_context` for `snap` via `host::ResourceLookup`.
/// Strictly suppresses conversation context (returning `std::nullopt`) when
/// `conversation_context_res == 0` or `snap.effective_secure()` is true.
[[nodiscard]] inline std::optional<DecodedConversationContext> resolve_conversation_context(
    const TextInputSnapshot& snap, host::ResourceLookup resources) {
  if (snap.conversation_context_res == 0u || snap.effective_secure()) return std::nullopt;
  const std::span<const uint8_t> bytes =
      resources.get(snap.conversation_context_res, kTextInputConversationContextKind);
  if (bytes.empty()) return std::nullopt;
  return decode_conversation_context(bytes);
}

/// Resolves & decodes `nv.res.conversation_context` for `snap` from any scene guard exposing
/// `.resource(uint32_t)`, strictly suppressing password fields.
template <class Guard>
[[nodiscard]] inline std::optional<DecodedConversationContext> resolve_conversation_context(
    const TextInputSnapshot& snap, const Guard* guard) {
  if (guard == nullptr || snap.conversation_context_res == 0u || snap.effective_secure()) return std::nullopt;
  const std::span<const uint8_t> bytes =
      host::scene_resource_bytes(guard, snap.conversation_context_res, kTextInputConversationContextKind);
  if (bytes.empty()) return std::nullopt;
  return decode_conversation_context(bytes);
}

/// Resolves & decodes `nv.res.text_input_spans` for `snap` from any scene guard exposing
/// `.resource(uint32_t)` (e.g. `host::RuntimeSceneGuard`), strictly suppressing password fields.
template <class Guard>
[[nodiscard]] inline std::optional<DecodedTextInputSpans> resolve_text_input_spans(
    const TextInputSnapshot& snap, const Guard* guard) {
  if (guard == nullptr || snap.spans_res == 0u || snap.effective_secure()) return std::nullopt;
  const std::span<const uint8_t> bytes = host::scene_resource_bytes(guard, snap.spans_res, kTextInputSpansKind);
  if (bytes.empty()) return std::nullopt;
  return decode_text_input_spans(bytes);
}

/// Shared per-node `nv.res.text_input_spans` resource-binding and decode cache for C++ leaves.
/// Subscribes `ResourceBinder` to `spans_res` during `prepare_batch`, strictly suppresses spans on
/// secure/password inputs, and skips re-decoding when `(spans_res, dirty)` is unchanged.
class TextInputSpansCache {
 public:
  struct Entry {
    uint32_t resource_id = 0u;
    std::optional<DecodedTextInputSpans> decoded;
  };

  void prepare_batch(const host::SceneReader& scene, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      binder.clear(nid);
      entries_.erase(nid);
    };
    const auto is_live_owner = [&](uint32_t nid) noexcept {
      const uint32_t idx = host::node_index(nid);
      return scene.is_live(idx) && scene.node_id(idx) == nid && table.row_of_node(idx).has_value();
    };
    for (const uint32_t nid : detached_owners) drop_owner(nid);
    if (full && !entries_.empty()) {
      std::vector<uint32_t> stale;
      for (const auto& [nid, _] : entries_) {
        if (!is_live_owner(nid)) stale.push_back(nid);
      }
      for (const uint32_t nid : stale) drop_owner(nid);
    }
    const auto sync_owner = [&](uint32_t nid, bool force_reread) {
      const uint32_t idx = host::node_index(nid);
      const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!row) {
        drop_owner(nid);
        return;
      }
      const host::RowRef r(&table, *row, &NV_TABLE_TEXT_INPUT_DESC);
      const bool secure = is_secure_input(r.boolean(NV_TABLE_TEXT_INPUT_SECURE),
                                          static_cast<uint8_t>(r.bits(NV_TABLE_TEXT_INPUT_INPUT_KIND)));
      const uint32_t res_id = secure ? 0u : r.bits(NV_TABLE_TEXT_INPUT_SPANS);
      if (res_id == 0u) {
        drop_owner(nid);
        return;
      }
      binder.set_one(nid, res_id);
      auto [it, inserted] = entries_.try_emplace(nid);
      Entry& e = it->second;
      if (!inserted && !force_reread && e.resource_id == res_id) return;
      e.resource_id = res_id;
      const std::span<const uint8_t> bytes = resources.get(res_id, kTextInputSpansKind);
      e.decoded = bytes.empty() ? std::nullopt : decode_text_input_spans(bytes);
    };
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] const DecodedTextInputSpans* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return (it != entries_.end() && it->second.decoded.has_value()) ? &*it->second.decoded : nullptr;
  }

  void erase(uint32_t node_id) noexcept { entries_.erase(node_id); }
  void clear() noexcept { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, Entry> entries_;
};

/// Computes `NativeViewComponent::subtag` for a node carrying `nv.text_input`:
/// bit 0 = effective multiline (single-line <-> multiline forces native control recreation).
[[nodiscard]] inline uint16_t text_input_subtag(const host::SceneReader& scene, uint32_t node_index) noexcept {
  const std::optional<host::TableReader> tbl = scene.find_table(host::Key64{NV_TABLE_TEXT_INPUT_KEY});
  if (!tbl) return 0u;
  const std::optional<uint32_t> row_idx = tbl->row_of_node(node_index);
  if (!row_idx) return 0u;
  const host::RowRef r(&*tbl, *row_idx, &NV_TABLE_TEXT_INPUT_DESC);
  const bool secure = is_secure_input(r.boolean(NV_TABLE_TEXT_INPUT_SECURE),
                                      static_cast<uint8_t>(r.bits(NV_TABLE_TEXT_INPUT_INPUT_KIND)));
  return (r.boolean(NV_TABLE_TEXT_INPUT_MULTILINE) && !secure) ? 1u : 0u;
}

/// Finds a `std::unique_ptr`-valued entry by key and returns its raw pointer, or `nullptr`.
template <typename Map>
[[nodiscard]] inline auto find_unique_ptr(Map& map, const typename Map::key_type& key) noexcept
    -> decltype(map.begin()->second.get()) {
  const auto it = map.find(key);
  return it != map.end() ? it->second.get() : nullptr;
}

}  // namespace nv::text_input
