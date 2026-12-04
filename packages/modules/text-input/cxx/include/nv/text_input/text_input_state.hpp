// Shared `nv.text_input` scene-table decoder for desktop C++ leaves (GTK4, Qt Widgets/Quick,
// Windows Win32/D2D). Reads the generated `nv.text_input` table directly from `SceneReader` +
// `TableReader`.
#pragma once

#include "nv/text_input/controlled_text.hpp"
#include "nv/text_input/nv_text_input_tables.generated.h"
#include "nv/text_input/text_input_hints.hpp"

#include <nv/host/scene_nodes.hpp>

#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

namespace nv::text_input {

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
  uint8_t input_kind = NV_INPUT_KIND_TEXT;
  uint8_t input_mode = NV_INPUT_MODE_TEXT;
  std::optional<uint8_t> autofill;
  uint32_t min_length = 0u;
  uint32_t max_length = 0u;
  uint32_t value_gen = 0u;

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
  out.input_kind = static_cast<uint8_t>(r.bits(NV_TABLE_TEXT_INPUT_INPUT_KIND));
  out.input_mode = static_cast<uint8_t>(r.bits(NV_TABLE_TEXT_INPUT_INPUT_MODE));
  const std::optional<uint32_t> af = r.opt_bits(NV_TABLE_TEXT_INPUT_AUTOFILL);
  out.autofill = af ? std::optional<uint8_t>(static_cast<uint8_t>(*af)) : std::nullopt;
  out.min_length = r.opt_u32(NV_TABLE_TEXT_INPUT_MIN_LENGTH).value_or(0u);
  out.max_length = r.opt_u32(NV_TABLE_TEXT_INPUT_MAX_LENGTH).value_or(0u);
  out.value_gen = r.bits(NV_TABLE_TEXT_INPUT_VALUE_GEN);
  return true;
}

/// Computes `NativeViewComponent::subtag` for a node carrying `nv.text_input`:
/// bit 0 = effective multiline (single-line <-> multiline forces native control recreation).
/// When `include_secure` is `true`, bit 1 = effective secure (used by Win32 `ES_PASSWORD`).
[[nodiscard]] inline uint16_t text_input_subtag(const host::SceneReader& scene,
                                                uint32_t node_index,
                                                bool include_secure = false) noexcept {
  const std::optional<host::TableReader> tbl = scene.find_table(host::Key64{NV_TABLE_TEXT_INPUT_KEY});
  if (!tbl) return 0u;
  const std::optional<uint32_t> row_idx = tbl->row_of_node(node_index);
  if (!row_idx) return 0u;
  const host::RowRef r(&*tbl, *row_idx, &NV_TABLE_TEXT_INPUT_DESC);
  const bool secure = is_secure_input(r.boolean(NV_TABLE_TEXT_INPUT_SECURE),
                                      static_cast<uint8_t>(r.bits(NV_TABLE_TEXT_INPUT_INPUT_KIND)));
  const bool multiline = r.boolean(NV_TABLE_TEXT_INPUT_MULTILINE) && !secure;
  uint16_t tag = multiline ? 1u : 0u;
  if (include_secure && secure) tag |= 2u;
  return tag;
}

/// Finds a `std::unique_ptr`-valued entry by key and returns its raw pointer, or `nullptr`.
template <typename Map>
[[nodiscard]] inline auto find_unique_ptr(Map& map, const typename Map::key_type& key) noexcept
    -> decltype(map.begin()->second.get()) {
  const auto it = map.find(key);
  return it != map.end() ? it->second.get() : nullptr;
}

}  // namespace nv::text_input
