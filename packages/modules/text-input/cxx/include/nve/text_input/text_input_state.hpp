// Shared `nve.text_input` scene-table decoder for desktop C++ leaves (GTK4, Qt Widgets/Quick,
// Windows Win32/D2D). Reads the generated `nve.text_input` table directly from `SceneReader` +
// `TableReader` and `SceneFacts::value_generation_at` without relying on core `NodeData::input`.
#pragma once

#include "nve/text_input/controlled_text.hpp"
#include "nve/text_input/nve_text_input_tables.generated.h"
#include "nve/text_input/text_input_hints.hpp"

#include <nve/host/scene_nodes.hpp>

#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

namespace nve::text_input {

/// Owned snapshot of one node's `nve.text_input` row plus its `SceneFact::ValueGeneration`.
struct TextInputSnapshot {
  uint32_t events = 0u;  // `NVE_TEXT_INPUT_EVENT_SET_*` bits
  std::string value;
  std::string placeholder;
  std::string pattern;
  bool multiline = false;
  bool secure = false;  // raw `secure` flag (use `effective_secure()` for password detection)
  bool read_only = false;
  bool required = false;
  uint8_t input_kind = NVE_INPUT_KIND_TEXT;
  uint8_t input_mode = NVE_INPUT_MODE_TEXT;
  std::optional<uint8_t> autofill;
  uint32_t min_length = 0u;
  uint32_t max_length = 0u;
  uint32_t value_gen = 0u;

  [[nodiscard]] constexpr bool wants(NveTextInputEvent ev) const noexcept {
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
    return effective_input_mode(input_mode, input_kind);
  }

  [[nodiscard]] constexpr bool is_search() const noexcept {
    return input_kind == NVE_INPUT_KIND_SEARCH;
  }

  friend bool operator==(const TextInputSnapshot&, const TextInputSnapshot&) = default;
};

/// Decodes one `nve.text_input` row at `node_index` from `table` into `out`.
/// Returns `false` when `node_index` has no row in `table`.
[[nodiscard]] inline bool read_text_input_snapshot(const host::SceneReader& scene,
                                                   const host::TableReader& table,
                                                   uint32_t node_index,
                                                   TextInputSnapshot& out) {
  const std::optional<uint32_t> row_idx = table.row_of_node(node_index);
  if (!row_idx) return false;
  const host::RowRef r(&table, *row_idx, &NVE_TABLE_TEXT_INPUT_DESC);
  out.events = r.events(NVE_TABLE_TEXT_INPUT_EVENTS_WORD);
  out.value.assign(r.str(NVE_TABLE_TEXT_INPUT_VALUE, scene));
  out.placeholder.assign(r.str(NVE_TABLE_TEXT_INPUT_PLACEHOLDER, scene));
  out.pattern.assign(r.str(NVE_TABLE_TEXT_INPUT_PATTERN, scene));
  out.multiline = r.boolean(NVE_TABLE_TEXT_INPUT_MULTILINE);
  out.secure = r.boolean(NVE_TABLE_TEXT_INPUT_SECURE);
  out.read_only = r.boolean(NVE_TABLE_TEXT_INPUT_READ_ONLY);
  out.required = r.boolean(NVE_TABLE_TEXT_INPUT_REQUIRED);
  out.input_kind = static_cast<uint8_t>(r.bits(NVE_TABLE_TEXT_INPUT_INPUT_KIND));
  out.input_mode = static_cast<uint8_t>(r.bits(NVE_TABLE_TEXT_INPUT_INPUT_MODE));
  const std::optional<uint32_t> af = r.opt_bits(NVE_TABLE_TEXT_INPUT_AUTOFILL);
  out.autofill = af ? std::optional<uint8_t>(static_cast<uint8_t>(*af)) : std::nullopt;
  out.min_length = r.opt_u32(NVE_TABLE_TEXT_INPUT_MIN_LENGTH).value_or(0u);
  out.max_length = r.opt_u32(NVE_TABLE_TEXT_INPUT_MAX_LENGTH).value_or(0u);
  out.value_gen = scene.facts().value_generation_at(node_index);
  return true;
}

/// Computes `NativeViewComponent::subtag` for a node carrying `nve.text_input`:
/// bit 0 = effective multiline (single-line <-> multiline forces native control recreation).
/// When `include_secure` is `true`, bit 1 = effective secure (used by Win32 `ES_PASSWORD`).
[[nodiscard]] inline uint16_t text_input_subtag(const host::SceneReader& scene,
                                                uint32_t node_index,
                                                bool include_secure = false) noexcept {
  const std::optional<host::TableReader> tbl = scene.find_table(host::Key64{NVE_TABLE_TEXT_INPUT_KEY});
  if (!tbl) return 0u;
  const std::optional<uint32_t> row_idx = tbl->row_of_node(node_index);
  if (!row_idx) return 0u;
  const host::RowRef r(&*tbl, *row_idx, &NVE_TABLE_TEXT_INPUT_DESC);
  const bool secure = is_secure_input(r.boolean(NVE_TABLE_TEXT_INPUT_SECURE),
                                      static_cast<uint8_t>(r.bits(NVE_TABLE_TEXT_INPUT_INPUT_KIND)));
  const bool multiline = r.boolean(NVE_TABLE_TEXT_INPUT_MULTILINE) && !secure;
  uint16_t tag = multiline ? 1u : 0u;
  if (include_secure && secure) tag |= 2u;
  return tag;
}

}  // namespace nve::text_input
