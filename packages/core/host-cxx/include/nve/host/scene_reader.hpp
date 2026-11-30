// NVE host runtime: validated zero-copy `SceneReader` over a borrowed `NveSceneView` (the one
// scene ABI every host reads, published by `libnve_runtime` straight from `NodeStore` slabs).
//
// `open()` validates `NVE_RUNTIME_SCHEMA_HASH`, every borrowed slab pointer/count pair, UTF-8
// `text_slab`, every published `NveTableView`, and the scene facts (generated `SceneFacts`) once;
// afterwards reads are O(1) bounds checks that never re-validate.
#pragma once

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string_view>

#include "../generated/nve_runtime_abi.generated.h"
#include "../generated/nve_scene_facts.generated.hpp"
#include "table_reader.hpp"
#include "top_layer_policy.hpp"
#include "utf8.h"
#include "xxh64.hpp"

namespace nve::host {

enum class SceneError : uint8_t {
  None = 0,
  NullView,        ///< view pointer is null
  SchemaMismatch,  ///< `schema_hash` differs from the generated `NVE_RUNTIME_SCHEMA_HASH`
  NullSlab,        ///< a slab pointer is null while its count is non-zero
  MisalignedSlab,  ///< a non-empty slab pointer violates its element type alignment
  InvalidUtf8,     ///< `text_slab` is not well-formed UTF-8
  InvalidTable,    ///< a published `NveTableView` is malformed, its slot >= 128 or repeated
  InvalidIndex,    ///< a `dirty_indices` / `moved_indices` entry is >= `node_capacity`
  UnsortedScrollOffsets,  ///< `scroll_offsets` node ids are not strictly ascending
  UnsortedDirtyResources,  ///< `dirty_resources` ids are not strictly ascending
  InvalidParagraph,        ///< paragraph mapping, span, or run partition/font-family slice is malformed
  InvalidCommand,          ///< a table command payload span exceeds `command_bytes_len`
  InvalidOverlay,          ///< an `NveOverlayItem` entry has an invalid or repeated node id, non-finite rect, layer, flags, or pad
  InvalidSceneFact,        ///< the `facts` table is rejected by `SceneFacts::resolve` (`fact_error()` says why)
  InvalidTopLayerState,    ///< an overlay item is not hoisted, or the close target / topmost modal is no open overlay
};

/// Validated zero-copy reader over a borrowed `NveSceneView`.
class SceneReader {
 public:
  SceneReader() noexcept = default;

  /// Validates `view` once; `error` (optional) receives the reason on failure.
  [[nodiscard]] static std::optional<SceneReader> open(
      const NveSceneView* view,
      Key64 expected_schema = Key64{NVE_RUNTIME_SCHEMA_HASH},
      SceneError* error = nullptr) noexcept {
    SceneFacts facts;
    const SceneError e = validate(view, expected_schema, facts);
    if (error != nullptr) *error = e;
    if (e != SceneError::None) return std::nullopt;
    return SceneReader(*view, facts);
  }

  [[nodiscard]] uint64_t frame_id() const noexcept { return frame_id_; }
  /// Bumped by every runtime scene reset; ids and caches from another epoch are stale.
  [[nodiscard]] uint32_t scene_epoch() const noexcept { return scene_epoch_; }
  [[nodiscard]] uint32_t node_capacity() const noexcept { return static_cast<uint32_t>(rows_.size()); }
  [[nodiscard]] std::span<const NveNodeRow> rows() const noexcept { return rows_; }
  [[nodiscard]] std::span<const NveLayoutRect> rects() const noexcept { return rects_; }
  /// Live nodes whose content (row, tables, children) changed or that were created.
  [[nodiscard]] std::span<const uint32_t> dirty_indices() const noexcept { return dirty_; }
  /// Live nodes, disjoint from `dirty_indices`, whose box relative to their parent's rect (origin,
  /// width, height) changed. A moved node's descendants are not listed (their local boxes held).
  [[nodiscard]] std::span<const uint32_t> moved_indices() const noexcept { return moved_; }
  [[nodiscard]] std::span<const uint32_t> removed_ids() const noexcept { return removed_; }
  [[nodiscard]] std::span<const uint32_t> children_slab() const noexcept { return children_; }
  [[nodiscard]] std::string_view text_slab() const noexcept { return text_; }
  [[nodiscard]] uint32_t table_count() const noexcept { return static_cast<uint32_t>(tables_.size()); }
  /// Visual scroll shifts sorted by `node_id`; subtract from descendants' (pre-scroll) rects.
  [[nodiscard]] std::span<const NveScrollOffset> scroll_offsets() const noexcept { return scroll_; }
  /// Live resource ids (re)defined on this frame, strictly ascending: drop host caches keyed by them.
  [[nodiscard]] std::span<const uint32_t> dirty_resources() const noexcept { return dirty_resources_; }
  /// Whether resource `id` was (re)defined on this frame (O(log n); ascending order checked on open).
  [[nodiscard]] bool resource_dirty(uint32_t id) const noexcept {
    return std::binary_search(dirty_resources_.begin(), dirty_resources_.end(), id);
  }

  /// Visual shift of scroll container `node_id` (`{0, 0}` when not scrolled; O(log n)).
  [[nodiscard]] NveScrollOffset scroll_offset(uint32_t node_id) const noexcept {
    const auto it = std::lower_bound(scroll_.begin(), scroll_.end(), node_id,
                                     [](const NveScrollOffset& s, uint32_t id) { return s.node_id < id; });
    return it != scroll_.end() && it->node_id == node_id ? *it : NveScrollOffset{node_id, 0.0f, 0.0f};
  }

  [[nodiscard]] const NveNodeRow* row(uint32_t index) const noexcept {
    return index < rows_.size() ? &rows_[index] : nullptr;
  }

  [[nodiscard]] const NveLayoutRect* rect(uint32_t index) const noexcept {
    return index < rects_.size() ? &rects_[index] : nullptr;
  }

  [[nodiscard]] bool is_live(uint32_t index) const noexcept {
    return index < rows_.size() && (rows_[index].flags & NVE_NODE_ROW_FLAG_LIVE) != 0u;
  }

  /// Raw `NodeId` (`generation << 24 | index`) of live slot `index`, or `0` if free/out of range.
  [[nodiscard]] uint32_t node_id(uint32_t index) const noexcept {
    if (!is_live(index) || index > 0x00FFFFFFu) return 0u;
    return (static_cast<uint32_t>(rows_[index].generation) << 24u) | index;
  }

  /// `true` when live slot `index` is an inline run/container inside a paragraph root (generates
  /// zero layout boxes and zero native box views).
  [[nodiscard]] bool is_inline(uint32_t index) const noexcept {
    return is_live(index) && (rows_[index].flags & NVE_NODE_ROW_FLAG_INLINE) != 0u;
  }

  [[nodiscard]] std::span<const uint32_t> node_to_paragraph() const noexcept { return node_to_para_; }
  [[nodiscard]] std::span<const NveParagraphSpan> paragraphs() const noexcept { return paragraphs_; }
  [[nodiscard]] std::span<const NveTextRun> paragraph_runs() const noexcept { return paragraph_runs_; }
  [[nodiscard]] std::string_view paragraph_text() const noexcept { return paragraph_text_; }
  [[nodiscard]] std::span<const NveTableCommand> commands() const noexcept { return commands_; }
  [[nodiscard]] std::span<const uint8_t> command_bytes() const noexcept { return command_bytes_; }

  /// Borrowed payload bytes for `cmd` (validated at `open()`).
  [[nodiscard]] std::span<const uint8_t> command_payload(const NveTableCommand& cmd) const noexcept {
    if (cmd.payload_off > command_bytes_.size() || cmd.payload_len > command_bytes_.size() - cmd.payload_off) {
      return {};
    }
    return command_bytes_.subspan(cmd.payload_off, cmd.payload_len);
  }

  /// Compact paragraph span for live paragraph root `index` (`nullptr` when dead, unmapped, or
  /// owner-mismatched).
  [[nodiscard]] const NveParagraphSpan* paragraph_of(uint32_t index) const noexcept {
    if (paragraphs_.empty() || !is_live(index) || index >= node_to_para_.size()) return nullptr;
    const uint32_t slot = node_to_para_[index];
    if (slot == NVE_PARAGRAPH_NONE || slot >= paragraphs_.size()) return nullptr;
    const NveParagraphSpan& span = paragraphs_[slot];
    if (span.owner_node_id != node_id(index)) return nullptr;
    return &span;
  }

  /// Contiguous UTF-8 text of `span` (borrowed from `text_slab` for 1-run fast path or
  /// `paragraph_text` for multi-run paragraphs).
  [[nodiscard]] std::string_view paragraph_text_of(const NveParagraphSpan& span) const noexcept {
    const std::string_view slab =
        (span.flags & NVE_PARAGRAPH_FLAG_STORE_TEXT_SLAB) != 0u ? text_ : paragraph_text_;
    if (span.text_off > slab.size() || span.text_len > slab.size() - span.text_off) return {};
    return slab.substr(span.text_off, span.text_len);
  }

  /// Styled runs slice of `span`.
  [[nodiscard]] std::span<const NveTextRun> paragraph_runs_of(const NveParagraphSpan& span) const noexcept {
    if (span.run_off > paragraph_runs_.size() || span.run_len > paragraph_runs_.size() - span.run_off) return {};
    return paragraph_runs_.subspan(span.run_off, span.run_len);
  }

  /// Zero-copy `NveTextParagraphView` for paragraph root `index` (`std::nullopt` when not one).
  [[nodiscard]] std::optional<NveTextParagraphView> paragraph_view(uint32_t index) const noexcept {
    const NveParagraphSpan* span = paragraph_of(index);
    if (span == nullptr) return std::nullopt;
    const std::string_view txt = paragraph_text_of(*span);
    const std::span<const NveTextRun> runs = paragraph_runs_of(*span);
    if (txt.empty() && !runs.empty()) return std::nullopt;
    return NveTextParagraphView{
        span->max_lines,
        static_cast<uint32_t>(runs.size()),
        span->text_align,
        span->white_space,
        span->word_break,
        span->overflow_wrap,
        span->base_direction,
        span->flags,
        0u,
        NveStrSlice{txt.empty() ? nullptr : reinterpret_cast<const uint8_t*>(txt.data()), txt.size()},
        NveStrSlice{text_.empty() ? nullptr : reinterpret_cast<const uint8_t*>(text_.data()), text_.size()},
        runs.empty() ? nullptr : runs.data(),
    };
  }

  [[nodiscard]] bool has_table(uint32_t index, uint8_t slot) const noexcept {
    if (index >= rows_.size() || slot >= 128u) return false;
    const size_t word = static_cast<size_t>(slot) >> 5u;
    const uint32_t bit = static_cast<uint32_t>(slot) & 31u;
    return (rows_[index].table_set[word] & (uint32_t{1} << bit)) != 0u;
  }

  /// `text_slab[offset .. offset + len)`; `nullopt` when out of range or not on UTF-8 boundaries.
  [[nodiscard]] std::optional<std::string_view> text(uint32_t offset, uint32_t len) const noexcept {
    if (offset > text_.size() || len > text_.size() - offset) return std::nullopt;
    if (!is_boundary(offset) || !is_boundary(static_cast<size_t>(offset) + len)) return std::nullopt;
    return text_.substr(offset, len);
  }

  /// `children_slab[offset .. offset + count)`; `nullopt` when out of range.
  [[nodiscard]] std::optional<std::span<const uint32_t>> children(uint32_t offset, uint32_t count) const noexcept {
    if (offset > children_.size() || count > children_.size() - offset) return std::nullopt;
    return children_.subspan(offset, count);
  }

  /// Convenience child-ID slice for node `index` (empty when out of range or invalid span).
  [[nodiscard]] std::optional<std::span<const uint32_t>> node_children(uint32_t index) const noexcept {
    if (index >= rows_.size()) return std::nullopt;
    return children(rows_[index].child_off, rows_[index].child_len);
  }

  /// Visits `(index, row, rect)` for every dirty node index in O(dirty) (in range: checked on open).
  template <class Fn>
  void for_each_dirty(Fn&& visit) const {
    for (const uint32_t index : dirty_) visit(index, rows_[index], rects_[index]);
  }

  [[nodiscard]] std::optional<TableReader> table(uint32_t index) const noexcept {
    if (index >= tables_.size()) return std::nullopt;
    return TableReader::from_view(tables_[index]);
  }

  /// Published table with `key`, if any (O(tables)).
  [[nodiscard]] std::optional<TableReader> find_table(Key64 key) const noexcept {
    for (const NveTableView& t : tables_) {
      if (Key64::from_halves(t.key_lo, t.key_hi) == key) return TableReader::from_view(t);
    }
    return std::nullopt;
  }

  /// Open top-layer overlays in back-to-front paint/hit-test order (`NveSceneView::overlays`).
  [[nodiscard]] std::span<const NveOverlayItem> overlays() const noexcept { return overlays_; }

  /// The shared top-layer policy over `overlays()` (`find`, topmost modal / close-request target,
  /// pointer-down light-dismiss).
  [[nodiscard]] TopLayerPolicy top_layer() const noexcept {
    return TopLayerPolicy(overlays_, TopLayerFacts::of(facts_));
  }

  /// The frame's validated scene facts (`close_target()`, `topmost_modal()`, ...).
  [[nodiscard]] const SceneFacts& facts() const noexcept { return facts_; }

  /// O(1) `NVE_BOX_KIND_*` of node slot `index` (the `box_kinds` fact): its own effective display
  /// under the runtime's cascade (`show_on`, `@media`, `@container`, state rules, closed overlay,
  /// hidden input), never the raw `nve.layout.display` base row. Per node, not inherited: hiding a
  /// `NONE` node's native view hides its subtree. Out-of-range slots read `BOX`.
  [[nodiscard]] uint8_t box_kind(uint32_t index) const noexcept { return facts_.box_kinds_at(index); }

  /// O(1) top-layer state of packed `NodeId` (`NVE_TOP_LAYER_STATE_*`, the `top_layer_states`
  /// fact): `HOISTED` for an effectively-open top-layer root, `HIDDEN` for a closed overlay root
  /// (keep its subtree alive but hidden), `NONE` otherwise and for stale / out-of-range ids.
  /// Hosts never walk ancestors.
  [[nodiscard]] uint8_t top_layer_state(uint32_t node_id) const noexcept {
    const uint32_t idx = node_index(node_id);
    if (idx >= rows_.size() || rows_[idx].generation != node_generation(node_id)) return NVE_TOP_LAYER_STATE_NONE;
    return facts_.top_layer_states_at(idx);
  }

 private:
  SceneReader(const NveSceneView& v, const SceneFacts& facts) noexcept
      : frame_id_(v.frame_id),
        scene_epoch_(v.scene_epoch),
        rows_(span_of(v.rows, v.node_capacity)),
        rects_(span_of(v.rects, v.node_capacity)),
        text_(v.text_slab_len > 0u
                  ? std::string_view(reinterpret_cast<const char*>(v.text_slab), v.text_slab_len)
                  : std::string_view()),
        children_(span_of(v.children_slab, v.children_slab_len)),
        dirty_(span_of(v.dirty_indices, v.dirty_count)),
        moved_(span_of(v.moved_indices, v.moved_count)),
        removed_(span_of(v.removed_ids, v.removed_count)),
        tables_(span_of(v.tables, v.table_count)),
        scroll_(span_of(v.scroll_offsets, v.scroll_count)),
        dirty_resources_(span_of(v.dirty_resources, v.dirty_resource_count)),
        node_to_para_(v.node_to_paragraph != nullptr ? span_of(v.node_to_paragraph, v.node_capacity)
                                                     : std::span<const uint32_t>()),
        paragraphs_(span_of(v.paragraphs, v.paragraph_count)),
        paragraph_runs_(span_of(v.paragraph_runs, v.paragraph_run_count)),
        paragraph_text_(v.paragraph_text_len > 0u
                            ? std::string_view(reinterpret_cast<const char*>(v.paragraph_text), v.paragraph_text_len)
                            : std::string_view()),
        commands_(span_of(v.commands, v.command_count)),
        command_bytes_(span_of(v.command_bytes, v.command_bytes_len)),
        overlays_(span_of(v.overlays, v.overlay_count)),
        facts_(facts) {}

  template <class T>
  static std::span<const T> span_of(const T* p, uint32_t count) noexcept {
    return count > 0u ? std::span<const T>(p, static_cast<size_t>(count)) : std::span<const T>();
  }

  template <class T>
  static SceneError check_slab(const T* p, uint32_t count) noexcept {
    if (count == 0u) return SceneError::None;
    if (p == nullptr || !count_fits_host(count, sizeof(T))) return SceneError::NullSlab;
    if ((reinterpret_cast<uintptr_t>(p) % alignof(T)) != 0u) return SceneError::MisalignedSlab;
    return SceneError::None;
  }

  static SceneError validate(const NveSceneView* v, Key64 expected_schema, SceneFacts& facts) noexcept {
    if (v == nullptr) return SceneError::NullView;
    if (v->schema_hash != expected_schema.value) return SceneError::SchemaMismatch;
    if (const SceneError e = check_slab(v->rows, v->node_capacity); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->rects, v->node_capacity); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->text_slab, v->text_slab_len); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->children_slab, v->children_slab_len); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->dirty_indices, v->dirty_count); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->moved_indices, v->moved_count); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->removed_ids, v->removed_count); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->tables, v->table_count); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->scroll_offsets, v->scroll_count); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->dirty_resources, v->dirty_resource_count); e != SceneError::None) return e;
    if (v->paragraph_count > 0u || v->node_to_paragraph != nullptr) {
      if (const SceneError e = check_slab(v->node_to_paragraph, v->node_capacity); e != SceneError::None) return e;
    }
    if (const SceneError e = check_slab(v->paragraphs, v->paragraph_count); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->paragraph_runs, v->paragraph_run_count); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->paragraph_text, v->paragraph_text_len); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->commands, v->command_count); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->command_bytes, v->command_bytes_len); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->overlays, v->overlay_count); e != SceneError::None) return e;
    if (const SceneError e = check_slab(v->facts, v->fact_count); e != SceneError::None) return e;
    if (v->text_slab_len > 0u && nve_utf8_valid(v->text_slab, v->text_slab_len) == 0) {
      return SceneError::InvalidUtf8;
    }
    if (v->paragraph_text_len > 0u && nve_utf8_valid(v->paragraph_text, v->paragraph_text_len) == 0) {
      return SceneError::InvalidUtf8;
    }
    // Slots index the 128-bit `table_set` of every row: in range and published once.
    uint32_t seen[4]{};  // never `slots`: Qt defines it as a macro
    for (uint32_t i = 0u; i < v->table_count; ++i) {
      const uint32_t slot = v->tables[i].slot;
      if (slot >= 128u || (seen[slot >> 5u] & (uint32_t{1} << (slot & 31u))) != 0u) return SceneError::InvalidTable;
      seen[slot >> 5u] |= uint32_t{1} << (slot & 31u);
      if (!TableReader::from_view(v->tables[i])) return SceneError::InvalidTable;
    }
    const auto in_range = [cap = v->node_capacity](const uint32_t* p, uint32_t n) noexcept {
      return std::all_of(p, p + n, [cap](uint32_t index) { return index < cap; });
    };
    if ((v->dirty_count > 0u && !in_range(v->dirty_indices, v->dirty_count)) ||
        (v->moved_count > 0u && !in_range(v->moved_indices, v->moved_count))) {
      return SceneError::InvalidIndex;
    }
    // `scroll_offset()` and `resource_dirty()` binary-search: ids must be strictly ascending.
    for (uint32_t i = 1u; i < v->scroll_count; ++i) {
      if (v->scroll_offsets[i - 1u].node_id >= v->scroll_offsets[i].node_id) {
        return SceneError::UnsortedScrollOffsets;
      }
    }
    for (uint32_t i = 1u; i < v->dirty_resource_count; ++i) {
      if (v->dirty_resources[i - 1u] >= v->dirty_resources[i]) return SceneError::UnsortedDirtyResources;
    }
    // Seal paragraph slabs at ingress: every mapping, span slice, run partition, UTF-8 boundary,
    // and font-family slice is validated once so hot reads never re-validate.
    if (v->paragraph_count > 0u || v->node_to_paragraph != nullptr) {
      for (uint32_t i = 0u; i < v->node_capacity; ++i) {
        const uint32_t slot = v->node_to_paragraph[i];
        if (slot != NVE_PARAGRAPH_NONE && slot >= v->paragraph_count) return SceneError::InvalidParagraph;
      }
    }
    for (uint32_t p = 0u; p < v->paragraph_count; ++p) {
      const NveParagraphSpan& span = v->paragraphs[p];
      const bool use_store = (span.flags & NVE_PARAGRAPH_FLAG_STORE_TEXT_SLAB) != 0u;
      const uint8_t* slab = use_store ? v->text_slab : v->paragraph_text;
      const uint32_t slab_len = use_store ? v->text_slab_len : v->paragraph_text_len;
      if (span.text_off > slab_len || span.text_len > slab_len - span.text_off) return SceneError::InvalidParagraph;
      const size_t span_end = static_cast<size_t>(span.text_off) + span.text_len;
      if (!is_utf8_boundary(slab, slab_len, span.text_off) || !is_utf8_boundary(slab, slab_len, span_end)) {
        return SceneError::InvalidParagraph;
      }
      if (span.run_off > v->paragraph_run_count || span.run_len > v->paragraph_run_count - span.run_off) {
        return SceneError::InvalidParagraph;
      }
      if (span.text_len == 0u && span.run_len > 0u) return SceneError::InvalidParagraph;
      uint32_t cursor = 0u;
      for (uint32_t k = 0u; k < span.run_len; ++k) {
        const NveTextRun& r = v->paragraph_runs[span.run_off + k];
        if (r.text_off != cursor || r.text_len > span.text_len - cursor) return SceneError::InvalidParagraph;
        cursor += r.text_len;
        if (!is_utf8_boundary(slab, slab_len, static_cast<size_t>(span.text_off) + cursor)) {
          return SceneError::InvalidParagraph;
        }
        if (r.font_family_off > v->text_slab_len || r.font_family_len > v->text_slab_len - r.font_family_off) {
          return SceneError::InvalidParagraph;
        }
        if (!is_utf8_boundary(v->text_slab, v->text_slab_len, r.font_family_off) ||
            !is_utf8_boundary(v->text_slab, v->text_slab_len,
                              static_cast<size_t>(r.font_family_off) + r.font_family_len)) {
          return SceneError::InvalidParagraph;
        }
      }
      if (cursor != span.text_len) return SceneError::InvalidParagraph;
    }
    for (uint32_t i = 0u; i < v->command_count; ++i) {
      const NveTableCommand& c = v->commands[i];
      if (c.payload_off > v->command_bytes_len || c.payload_len > v->command_bytes_len - c.payload_off) {
        return SceneError::InvalidCommand;
      }
    }
    const auto is_live_id = [v](uint32_t id) noexcept {
      const uint32_t idx = node_index(id);
      if (idx == 0u || idx >= v->node_capacity) return false;
      const NveNodeRow& row = v->rows[idx];
      return (row.flags & NVE_NODE_ROW_FLAG_LIVE) != 0u && row.generation == node_generation(id);
    };
    if (SceneFacts::resolve(*v, is_live_id, facts) != SceneFactError::None) return SceneError::InvalidSceneFact;
    for (uint32_t i = 0u; i < v->overlay_count; ++i) {
      const NveOverlayItem& ov = v->overlays[i];
      const uint32_t idx = node_index(ov.node_id);
      if (!is_live_id(ov.node_id)) return SceneError::InvalidOverlay;
      if (ov.anchor_node_id != 0u && !is_live_id(ov.anchor_node_id)) return SceneError::InvalidOverlay;
      if (!std::isfinite(ov.x) || !std::isfinite(ov.y) || !std::isfinite(ov.width) || !std::isfinite(ov.height) ||
          ov.width < 0.0f || ov.height < 0.0f) {
        return SceneError::InvalidOverlay;
      }
      if (ov.layer > NVE_OVERLAY_LAYER_MAX || ov._pad != 0u || (ov.flags & ~NVE_OVERLAY_FLAG_MASK) != 0u) {
        return SceneError::InvalidOverlay;
      }
      if (facts.top_layer_states_at(idx) != NVE_TOP_LAYER_STATE_HOISTED) return SceneError::InvalidTopLayerState;
    }
    if (!overlay_ids_unique(span_of(v->overlays, v->overlay_count))) return SceneError::InvalidOverlay;
    // The close target and the topmost modal are open overlays (live ids are checked by resolve).
    for (const uint32_t root : {facts.close_target(), facts.topmost_modal()}) {
      if (root != 0u && facts.top_layer_states_at(node_index(root)) != NVE_TOP_LAYER_STATE_HOISTED) {
        return SceneError::InvalidTopLayerState;
      }
    }
    return SceneError::None;
  }

  static bool is_utf8_boundary(const uint8_t* data, uint32_t len, size_t at) noexcept {
    return at == len || (data[at] & 0xC0u) != 0x80u;
  }

  [[nodiscard]] bool is_boundary(size_t at) const noexcept {
    return at == text_.size() || (static_cast<uint8_t>(text_[at]) & 0xC0u) != 0x80u;
  }

  uint64_t frame_id_ = 0u;
  uint32_t scene_epoch_ = 0u;
  std::span<const NveNodeRow> rows_;
  std::span<const NveLayoutRect> rects_;
  std::string_view text_;
  std::span<const uint32_t> children_;
  std::span<const uint32_t> dirty_;
  std::span<const uint32_t> moved_;
  std::span<const uint32_t> removed_;
  std::span<const NveTableView> tables_;
  std::span<const NveScrollOffset> scroll_;
  std::span<const uint32_t> dirty_resources_;
  std::span<const uint32_t> node_to_para_;
  std::span<const NveParagraphSpan> paragraphs_;
  std::span<const NveTextRun> paragraph_runs_;
  std::string_view paragraph_text_;
  std::span<const NveTableCommand> commands_;
  std::span<const uint8_t> command_bytes_;
  std::span<const NveOverlayItem> overlays_;
  SceneFacts facts_;
};

}  // namespace nve::host
