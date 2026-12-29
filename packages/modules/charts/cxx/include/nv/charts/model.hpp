// `nv.chart` for C++20 hosts: generated table binding (`ChartTable`), 14-slot `ChartPalette`,
// and zero-copy `std::string_view` visitor & model wrappers over generated
// `<nv/charts/nv_chart_spec.generated.hpp>` (zero hand-written binary decoders).
#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string_view>
#include <vector>

#include <nv/charts/nv_chart_spec.generated.hpp>
#include <nv/host/bound_table.hpp>
#include <nv/host/xxh64.h>
#include <nv/host/xxh64.hpp>

#include "nv_charts_tables.generated.h"

namespace nv::charts {

namespace spec_codec = generated::chart_spec;

/// `<ChartSpec as FlatResource>::KIND` and `<ChartPalette as FlatResource>::KIND`.
inline constexpr host::Key64 kChartSpecKind = host::Key64::of("nv.res.chart_spec");
inline constexpr host::Key64 kChartPaletteKind = host::Key64::of("nv.res.chart_palette");
static_assert(kChartSpecKind.value == spec_codec::kKind);
static_assert(kChartSpecKind.value == NV_TABLE_CHART_SPEC_RESOURCE_KIND);
static_assert(kChartPaletteKind.value == NV_TABLE_CHART_PALETTE_RESOURCE_KIND);

/// Axis targets for `AxisLabelOp` and `ReferenceLineOp`.
inline constexpr uint32_t kAxisX = 0u;
inline constexpr uint32_t kAxisY = 1u;
inline constexpr uint32_t kAxisXTitle = 2u;
inline constexpr uint32_t kAxisYTitle = 3u;
inline constexpr uint32_t kAxisY2 = 4u;
inline constexpr uint32_t kAxisY2Title = 5u;
inline constexpr uint32_t kAxisCenterMetric = 6u;
inline constexpr uint32_t kAxisCenterLabel = 7u;

inline constexpr uint32_t kChartFlagHorizontal = 1u << 0u;
inline constexpr uint32_t kChartFlagShowGrid = 1u << 1u;
inline constexpr uint32_t kChartFlagShowAxes = 1u << 2u;
inline constexpr uint32_t kChartFlagShowLegend = 1u << 3u;
inline constexpr uint32_t kChartFlagHasYMin = 1u << 4u;
inline constexpr uint32_t kChartFlagHasYMax = 1u << 5u;
inline constexpr uint32_t kChartFlagShowBarLabels = 1u << 6u;
inline constexpr uint32_t kChartFlagHasY2Min = 1u << 7u;
inline constexpr uint32_t kChartFlagHasY2Max = 1u << 8u;
inline constexpr uint32_t kChartFlagShowCrosshair = 1u << 9u;
inline constexpr uint32_t kAllChartFlags = (1u << 10u) - 1u;

/// Op-level validation limits matching `packages/modules/charts/src/desc.rs`.
inline constexpr uint32_t kMaxChartSeries = 256u;
inline constexpr uint32_t kMaxTreemapGroups = 256u;
inline constexpr uint32_t kMaxAxisLabels = 4096u;
inline constexpr uint32_t kMaxHeatmapDim = 1024u;
inline constexpr uint32_t kColorSlotCount = 14u;

/// Per-op flag bitmask constants.
inline constexpr uint32_t kSeriesFlagAreaFill = 1u << 0u;
inline constexpr uint32_t kSeriesFlagDashed = 1u << 1u;
inline constexpr uint32_t kSeriesFlagSmooth = 1u << 2u;
inline constexpr uint32_t kSeriesFlagSecondaryAxis = 1u << 3u;
inline constexpr uint32_t kAllSeriesFlags = 0x7Fu;
inline constexpr uint32_t kRefLineFlagDashed = 1u << 0u;
inline constexpr uint32_t kAllRefLineFlags = kRefLineFlagDashed;
inline constexpr uint32_t kTileFlagHatched = 1u << 0u;
inline constexpr uint32_t kAllTileFlags = kTileFlagHatched;

enum class ChartKind : uint8_t {
  Bar = 0u, StackedBar = 1u, Line = 2u, Area = 3u, Sparkline = 4u, Treemap = 5u, Heatmap = 6u,
  Pie = 7u, Donut = 8u, Composed = 9u,
};

enum class AxisScale : uint8_t {
  Linear = 0u,
  Log10 = 1u,
};

enum class AxisFormat : uint8_t {
  Auto = 0u,
  Number = 1u,
  Percent = 2u,
  DurationNs = 3u,
  Bytes = 4u,
};

enum class TreemapWeighting : uint8_t {
  Raw = 0u,
  Sqrt = 1u,
  Equal = 2u,
};

enum class ColorSlot : uint8_t {
  Series0 = 0u,
  Series1 = 1u,
  Series2 = 2u,
  Series3 = 3u,
  Series4 = 4u,
  Series5 = 5u,
  Bg = 6u,
  Surface = 7u,
  Grid = 8u,
  Axis = 9u,
  Text = 10u,
  TextMuted = 11u,
  Focus = 12u,
  Threshold = 13u,
};

[[nodiscard]] constexpr ColorSlot color_slot_from_u32(uint32_t raw) noexcept {
  return raw <= static_cast<uint32_t>(ColorSlot::Threshold) ? static_cast<ColorSlot>(raw) : ColorSlot::Series0;
}

[[nodiscard]] constexpr ColorSlot series_color_slot(size_t index) noexcept {
  return static_cast<ColorSlot>(index % 6u);
}

[[nodiscard]] constexpr uint32_t pack_rgba(uint8_t r, uint8_t g, uint8_t b, uint8_t a = 0xFFu) noexcept {
  return static_cast<uint32_t>(r) | (static_cast<uint32_t>(g) << 8u) | (static_cast<uint32_t>(b) << 16u) |
         (static_cast<uint32_t>(a) << 24u);
}

/// Resolved 14-slot RGBA chart palette (`nv.res.chart_palette`, 56 bytes).
struct ChartPalette {
  static constexpr size_t kWordCount = 14u;
  static constexpr size_t kByteCount = kWordCount * 4u;

  uint32_t bg = pack_rgba(0x09u, 0x09u, 0x0Bu);
  uint32_t surface = pack_rgba(0x18u, 0x18u, 0x1Bu);
  uint32_t grid = pack_rgba(0xFAu, 0xFAu, 0xFAu, 0x24u);
  uint32_t axis = pack_rgba(0x52u, 0x52u, 0x5Bu);
  uint32_t text = pack_rgba(0xF4u, 0xF4u, 0xF5u);
  uint32_t text_muted = pack_rgba(0xA1u, 0xA1u, 0xAAu);
  uint32_t focus = pack_rgba(0x38u, 0xBDu, 0xF8u);
  uint32_t threshold = pack_rgba(0xF5u, 0x9Eu, 0x0Bu);
  std::array<uint32_t, 6u> series{
      pack_rgba(0x38u, 0xBDu, 0xF8u), pack_rgba(0x34u, 0xD3u, 0x99u), pack_rgba(0xFBu, 0xBFu, 0x24u),
      pack_rgba(0xA7u, 0x8Bu, 0xFAu), pack_rgba(0xFBu, 0x71u, 0x85u), pack_rgba(0x94u, 0xA3u, 0xB8u),
  };

  [[nodiscard]] constexpr uint32_t color(ColorSlot slot) const noexcept {
    switch (slot) {
      case ColorSlot::Series0: return series[0];
      case ColorSlot::Series1: return series[1];
      case ColorSlot::Series2: return series[2];
      case ColorSlot::Series3: return series[3];
      case ColorSlot::Series4: return series[4];
      case ColorSlot::Series5: return series[5];
      case ColorSlot::Bg: return bg;
      case ColorSlot::Surface: return surface;
      case ColorSlot::Grid: return grid;
      case ColorSlot::Axis: return axis;
      case ColorSlot::Text: return text;
      case ColorSlot::TextMuted: return text_muted;
      case ColorSlot::Focus: return focus;
      case ColorSlot::Threshold: return threshold;
    }
    return series[0];
  }

  friend constexpr bool operator==(const ChartPalette&, const ChartPalette&) noexcept = default;
};

inline constexpr ChartPalette kDefaultDarkPalette{};
inline constexpr ChartPalette kDefaultLightPalette{
    pack_rgba(0xFFu, 0xFFu, 0xFFu),
    pack_rgba(0xF4u, 0xF4u, 0xF5u),
    pack_rgba(0x18u, 0x18u, 0x1Bu, 0x1Eu),
    pack_rgba(0x71u, 0x71u, 0x7Au),
    pack_rgba(0x18u, 0x18u, 0x1Bu),
    pack_rgba(0x52u, 0x52u, 0x5Bu),
    pack_rgba(0x02u, 0x84u, 0xC7u),
    pack_rgba(0xB4u, 0x53u, 0x09u),
    {
        pack_rgba(0x02u, 0x84u, 0xC7u),
        pack_rgba(0x05u, 0x96u, 0x69u),
        pack_rgba(0xB4u, 0x53u, 0x09u),
        pack_rgba(0x7Cu, 0x3Au, 0xEDu),
        pack_rgba(0xE1u, 0x1Du, 0x48u),
        pack_rgba(0x47u, 0x55u, 0x69u),
    },
};

/// Decodes a 56-byte `nv.res.chart_palette` resource in canonical wire order.
[[nodiscard]] inline std::optional<ChartPalette> decode_palette(std::span<const uint8_t> bytes) noexcept {
  if (bytes.size() != ChartPalette::kByteCount) return std::nullopt;
  const auto word = [&](size_t idx) noexcept { return nv_load_u32_le(bytes.data() + idx * 4u); };
  ChartPalette pal{};
  pal.bg = word(0u);
  pal.surface = word(1u);
  pal.grid = word(2u);
  pal.axis = word(3u);
  pal.text = word(4u);
  pal.text_muted = word(5u);
  pal.focus = word(6u);
  pal.threshold = word(7u);
  for (size_t i = 0u; i < 6u; ++i) pal.series[i] = word(8u + i);
  return pal;
}

/// Identifies one selectable chart element: `(group_idx, item_idx)` for treemaps or `(row, col)`
/// for heatmaps.
struct ChartSelection {
  uint16_t group_idx = 0u;
  uint16_t item_idx = 0u;
  friend constexpr bool operator==(const ChartSelection&, const ChartSelection&) noexcept = default;
};

/// Combines optional `selected_group` and `selected_item` row fields into a `ChartSelection` when
/// both are present and within `uint16_t` range.
[[nodiscard]] constexpr std::optional<ChartSelection> decode_chart_selection_opt(
    std::optional<uint32_t> group_idx, std::optional<uint32_t> item_idx) noexcept {
  if (!group_idx || !item_idx || *group_idx > UINT16_MAX || *item_idx > UINT16_MAX) {
    return std::nullopt;
  }
  return ChartSelection{static_cast<uint16_t>(*group_idx), static_cast<uint16_t>(*item_idx)};
}

/// Decoded `nv.chart` sparse row (`title` and `aria_label` borrow from the scene text slab).
struct ChartRowData {
  uint32_t spec = 0u;
  uint32_t palette = 0u;
  std::string_view title{};
  std::string_view aria_label{};
  std::optional<ChartSelection> selected;
  std::optional<ChartSelection> hovered;
  friend bool operator==(const ChartRowData&, const ChartRowData&) = default;
};

/// `nv.chart` bound to one acquired scene (absent until an app publishes a chart node).
class ChartTable {
 public:
  void bind(const host::SceneReader& scene) noexcept {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_CHART_DESC);
  }
  [[nodiscard]] bool has(uint32_t index) const noexcept { return table_.has(index); }
  [[nodiscard]] ChartRowData at(uint32_t index) const noexcept {
    const host::RowRef r = table_.at(index);
    if (!r.present() || scene_ == nullptr) return ChartRowData{};
    return ChartRowData{
        r.bits(NV_TABLE_CHART_SPEC),
        r.bits(NV_TABLE_CHART_PALETTE),
        r.str(NV_TABLE_CHART_TITLE, *scene_),
        r.str(NV_TABLE_CHART_ARIA_LABEL, *scene_),
        decode_chart_selection_opt(r.opt_u32(NV_TABLE_CHART_SELECTED_GROUP),
                                   r.opt_u32(NV_TABLE_CHART_SELECTED_ITEM)),
        decode_chart_selection_opt(r.opt_u32(NV_TABLE_CHART_HOVERED_GROUP),
                                   r.opt_u32(NV_TABLE_CHART_HOVERED_ITEM)),
    };
  }

 private:
  const host::SceneReader* scene_ = nullptr;
  host::BoundTable table_;
};

namespace detail {
struct OpValidator {
  bool valid = true;

  void on_header(const spec_codec::Header&) noexcept {}

  void on_axis_label(const spec_codec::AxisLabelOp& op) noexcept {
    if (op.axis > kAxisCenterLabel || op.idx >= kMaxAxisLabels) valid = false;
  }

  void on_series_meta(const spec_codec::SeriesMetaOp& op) noexcept {
    if (op.series_idx >= kMaxChartSeries || op.color_slot >= kColorSlotCount ||
        (op.flags & ~kAllSeriesFlags) != 0u || ((op.flags >> 4u) & 0x7u) > 4u) {
      valid = false;
    }
  }

  void on_data_point(const spec_codec::DataPointOp& op) noexcept {
    if (op.series_idx >= kMaxChartSeries) valid = false;
  }

  void on_reference_line(const spec_codec::ReferenceLineOp& op) noexcept {
    if ((op.axis != kAxisX && op.axis != kAxisY && op.axis != kAxisY2) || op.color_slot >= kColorSlotCount ||
        (op.flags & ~kAllRefLineFlags) != 0u) {
      valid = false;
    }
  }

  void on_treemap_group(const spec_codec::TreemapGroupOp& op) noexcept {
    if (op.group_idx >= kMaxTreemapGroups || op.color_slot >= kColorSlotCount || op.flags != 0u) {
      valid = false;
    }
  }

  void on_treemap_tile(const spec_codec::TreemapTileOp& op) noexcept {
    if (op.group_idx >= kMaxTreemapGroups || op.color_slot >= kColorSlotCount ||
        (op.flags & ~kAllTileFlags) != 0u) {
      valid = false;
    }
  }

  void on_heatmap_cell(const spec_codec::HeatmapCellOp& op) noexcept {
    if (op.row >= kMaxHeatmapDim || op.col >= kMaxHeatmapDim || op.color_slot >= kColorSlotCount ||
        op.flags != 0u) {
      valid = false;
    }
  }
  void on_secondary_axis(const spec_codec::SecondaryAxisOp& op) noexcept {
    if (op.y2_scale > static_cast<uint32_t>(AxisScale::Log10) || op.y2_format > static_cast<uint32_t>(AxisFormat::Bytes)) valid = false;
  }
  void on_pie_config(const spec_codec::PieConfigOp& op) noexcept {
    if (op.inner_radius_ratio > 0.95f || op.padding_angle > 45.0f) valid = false;
  }
  void on_point_color(const spec_codec::PointColorOp& op) noexcept {
    if (op.series_idx >= kMaxChartSeries || op.color_slot >= kColorSlotCount) valid = false;
  }
};
}  // namespace detail

/// Validates `bytes` with a fast XXH64 `content_hash` pre-check, generated
/// `nv::generated::chart_spec::validate`, header enum/flag ranges, and full per-op field
/// validation (exact 1-to-1 parity with Rust `nativeview_charts::flat::ChartSpec::validate`).
[[nodiscard]] inline std::optional<spec_codec::Header> validate_spec(std::span<const uint8_t> bytes) noexcept {
  if (bytes.size() < spec_codec::kHeaderSize || (bytes.size() & 3u) != 0u) return std::nullopt;
  const uint64_t expected_hash =
      static_cast<uint64_t>(nv_load_u32_le(bytes.data() + 4u)) |
      (static_cast<uint64_t>(nv_load_u32_le(bytes.data() + 8u)) << 32u);
  if (host::xxh64(bytes.subspan(12u), 0u) != expected_hash) return std::nullopt;

  if (!spec_codec::validate(bytes).ok()) return std::nullopt;
  spec_codec::Header h{};
  if (spec_codec::decode_header(bytes, h) != spec_codec::Error::Ok) return std::nullopt;
  if (h.kind > static_cast<uint32_t>(ChartKind::Composed)) return std::nullopt;
  if ((h.flags & ~kAllChartFlags) != 0u) return std::nullopt;
  if (h.y_scale > static_cast<uint32_t>(AxisScale::Log10)) return std::nullopt;
  if (h.y_format > static_cast<uint32_t>(AxisFormat::Bytes)) return std::nullopt;
  if (h.weighting > static_cast<uint32_t>(TreemapWeighting::Equal)) return std::nullopt;

  detail::OpValidator op_check{};
  (void)spec_codec::stream_validated(bytes, op_check);
  if (!op_check.valid) return std::nullopt;
  return h;
}

/// Zero-allocation streaming visitor: validates `bytes` then streams every op with zero-copy
/// `std::string_view` slices directly into `visitor`. Returns `false` (calling zero visitor hooks)
/// for any malformed or hash-spoofed buffer.
template <typename Visitor>
[[nodiscard]] inline bool stream_spec(std::span<const uint8_t> bytes, Visitor&& visitor) {
  if (!validate_spec(bytes).has_value()) return false;
  (void)spec_codec::stream_validated(bytes, visitor);
  return true;
}

/// Zero-copy borrowed chart spec model whose `std::string_view` labels point directly into the
/// caller's validated `nv.res.chart_spec` byte buffer (zero string allocations).
struct ChartPointView {
  float x = 0.0f;
  float y = 0.0f;
  std::string_view label{};
  std::optional<ColorSlot> color_slot = std::nullopt;
};

struct ChartSeriesView {
  std::string_view name{};
  ColorSlot color_slot = ColorSlot::Series0;
  bool area_fill = false;
  bool dashed = false;
  bool smooth = false;
  bool secondary_axis = false;
  uint8_t series_kind = 0u;
  std::vector<ChartPointView> points;

  [[nodiscard]] bool is_bar_in_composed() const noexcept {
    return series_kind == 1u || series_kind == 2u;
  }
  [[nodiscard]] bool is_stacked_bar_in_composed() const noexcept {
    return series_kind == 2u;
  }
};

struct ChartReferenceLineView {
  uint32_t axis = kAxisY;
  float value = 0.0f;
  ColorSlot color_slot = ColorSlot::Threshold;
  bool dashed = false;
  std::string_view label{};
};

struct ChartTreemapTileView {
  std::string_view label{};
  std::string_view detail{};
  float weight = 0.0f;
  ColorSlot color_slot = ColorSlot::Series0;
  bool hatched = false;
};

struct ChartTreemapGroupView {
  std::string_view label{};
  ColorSlot color_slot = ColorSlot::Series0;
  std::vector<ChartTreemapTileView> items;
};

struct ChartHeatmapCellView {
  uint32_t row = 0u;
  uint32_t col = 0u;
  float value = 0.0f;
  ColorSlot color_slot = ColorSlot::Series0;
  std::string_view label{};
};

struct ChartSpecModelView {
  uint64_t content_hash = 0u;
  ChartKind kind = ChartKind::Bar;
  bool horizontal = false;
  bool show_grid = false;
  bool show_axes = false;
  bool show_legend = false;
  bool show_crosshair = false;
  AxisScale y_scale = AxisScale::Linear;
  AxisFormat y_format = AxisFormat::Auto;
  TreemapWeighting weighting = TreemapWeighting::Sqrt;
  std::optional<float> y_min;
  std::optional<float> y_max;
  AxisScale y2_scale = AxisScale::Linear;
  AxisFormat y2_format = AxisFormat::Auto;
  std::optional<float> y2_min;
  std::optional<float> y2_max;
  bool has_pie_config = false;
  float inner_radius_ratio = 0.0f;
  float padding_angle = 0.0f;
  std::string_view center_metric{};
  std::string_view center_label{};
  std::string_view x_title{};
  std::string_view y_title{};
  std::string_view y2_title{};
  std::vector<std::string_view> x_labels;
  std::vector<std::string_view> y_labels;
  std::vector<ChartSeriesView> series;
  std::vector<ChartReferenceLineView> reference_lines;
  std::vector<ChartTreemapGroupView> treemap_groups;
  std::vector<ChartHeatmapCellView> heatmap_cells;

  [[nodiscard]] bool has_secondary_y_axis() const noexcept {
    for (const auto& s : series) if (s.secondary_axis) return true;
    for (const auto& r : reference_lines) if (r.axis == kAxisY2) return true;
    return !y2_title.empty() || y2_min.has_value() || y2_max.has_value();
  }
};

[[nodiscard]] inline size_t category_count(const ChartSpecModelView& spec) noexcept {
  size_t n = spec.x_labels.size();
  for (const auto& s : spec.series) n = std::max(n, s.points.size());
  return n;
}

namespace detail {
struct ModelViewCollector {
  ChartSpecModelView out;
  uint32_t header_flags = 0u;

  static void set_indexed(std::vector<std::string_view>& vec, uint32_t idx, std::string_view v) {
    if (idx >= kMaxAxisLabels) return;
    if (vec.size() <= idx) vec.resize(static_cast<size_t>(idx) + 1u);
    vec[idx] = v;
  }

  void ensure_series(uint32_t idx) {
    while (out.series.size() <= idx) {
      ChartSeriesView s{};
      s.color_slot = series_color_slot(out.series.size());
      out.series.push_back(std::move(s));
    }
  }

  void ensure_group(uint32_t idx) {
    while (out.treemap_groups.size() <= idx) {
      ChartTreemapGroupView g{};
      g.color_slot = series_color_slot(out.treemap_groups.size());
      out.treemap_groups.push_back(std::move(g));
    }
  }

  void on_header(const spec_codec::Header& h) noexcept {
    header_flags = h.flags;
    out.content_hash =
        static_cast<uint64_t>(h.content_hash_lo) | (static_cast<uint64_t>(h.content_hash_hi) << 32u);
    out.kind = static_cast<ChartKind>(h.kind);
    out.horizontal = (h.flags & kChartFlagHorizontal) != 0u;
    out.show_grid = (h.flags & kChartFlagShowGrid) != 0u;
    out.show_axes = (h.flags & kChartFlagShowAxes) != 0u;
    out.show_legend = (h.flags & kChartFlagShowLegend) != 0u;
    out.show_crosshair = (h.flags & (1u << 9u)) != 0u;
    out.y_scale = static_cast<AxisScale>(h.y_scale);
    out.y_format = static_cast<AxisFormat>(h.y_format);
    out.weighting = static_cast<TreemapWeighting>(h.weighting);
    if ((h.flags & kChartFlagHasYMin) != 0u) out.y_min = h.y_min;
    if ((h.flags & kChartFlagHasYMax) != 0u) out.y_max = h.y_max;
  }

  void on_axis_label(const spec_codec::AxisLabelOp& op) {
    switch (op.axis) {
      case kAxisX: set_indexed(out.x_labels, op.idx, op.label); break;
      case kAxisY: set_indexed(out.y_labels, op.idx, op.label); break;
      case kAxisXTitle: out.x_title = op.label; break;
      case kAxisYTitle: out.y_title = op.label; break;
      case kAxisY2Title: out.y2_title = op.label; break;
      case kAxisCenterMetric: out.center_metric = op.label; break;
      case kAxisCenterLabel: out.center_label = op.label; break;
      default: break;
    }
  }

  void on_series_meta(const spec_codec::SeriesMetaOp& op) {
    if (op.series_idx >= kMaxChartSeries) return;
    ensure_series(op.series_idx);
    ChartSeriesView& s = out.series[op.series_idx];
    s.name = op.name;
    s.color_slot = color_slot_from_u32(op.color_slot);
    s.area_fill = (op.flags & kSeriesFlagAreaFill) != 0u;
    s.dashed = (op.flags & kSeriesFlagDashed) != 0u;
    s.smooth = (op.flags & kSeriesFlagSmooth) != 0u;
    s.secondary_axis = (op.flags & kSeriesFlagSecondaryAxis) != 0u;
    s.series_kind = static_cast<uint8_t>((op.flags >> 4u) & 0x7u);
  }

  void on_data_point(const spec_codec::DataPointOp& op) {
    if (op.series_idx >= kMaxChartSeries) return;
    ensure_series(op.series_idx);
    out.series[op.series_idx].points.push_back(ChartPointView{op.x, op.y, op.label, std::nullopt});
  }

  void on_reference_line(const spec_codec::ReferenceLineOp& op) {
    out.reference_lines.push_back(ChartReferenceLineView{
        op.axis,
        op.value,
        color_slot_from_u32(op.color_slot),
        (op.flags & kRefLineFlagDashed) != 0u,
        op.label,
    });
  }

  void on_treemap_group(const spec_codec::TreemapGroupOp& op) {
    if (op.group_idx >= kMaxTreemapGroups) return;
    ensure_group(op.group_idx);
    out.treemap_groups[op.group_idx].label = op.label;
    out.treemap_groups[op.group_idx].color_slot = color_slot_from_u32(op.color_slot);
  }

  void on_treemap_tile(const spec_codec::TreemapTileOp& op) {
    if (op.group_idx >= kMaxTreemapGroups) return;
    ensure_group(op.group_idx);
    out.treemap_groups[op.group_idx].items.push_back(ChartTreemapTileView{
        op.label,
        op.detail,
        op.weight,
        color_slot_from_u32(op.color_slot),
        (op.flags & kTileFlagHatched) != 0u,
    });
  }

  void on_heatmap_cell(const spec_codec::HeatmapCellOp& op) {
    out.heatmap_cells.push_back(ChartHeatmapCellView{op.row, op.col, op.value, color_slot_from_u32(op.color_slot), op.label});
  }
  void on_secondary_axis(const spec_codec::SecondaryAxisOp& op) noexcept {
    out.y2_scale = static_cast<AxisScale>(op.y2_scale);
    out.y2_format = static_cast<AxisFormat>(op.y2_format);
    if ((header_flags & kChartFlagHasY2Min) != 0u && std::isfinite(op.y2_min)) out.y2_min = op.y2_min;
    if ((header_flags & kChartFlagHasY2Max) != 0u && std::isfinite(op.y2_max)) out.y2_max = op.y2_max;
  }
  void on_pie_config(const spec_codec::PieConfigOp& op) noexcept {
    out.has_pie_config = true;
    out.inner_radius_ratio = op.inner_radius_ratio;
    out.padding_angle = op.padding_angle;
  }
  void on_point_color(const spec_codec::PointColorOp& op) noexcept {
    if (op.series_idx < out.series.size() && op.point_idx < out.series[op.series_idx].points.size()) {
      out.series[op.series_idx].points[op.point_idx].color_slot = color_slot_from_u32(op.color_slot);
    }
  }
};
}  // namespace detail

/// Decodes a validated `nv.res.chart_spec` buffer into a zero-copy borrowed `ChartSpecModelView`.
/// All `std::string_view` fields point directly inside `bytes`.
[[nodiscard]] inline std::optional<ChartSpecModelView> decode_spec_view(std::span<const uint8_t> bytes) {
  detail::ModelViewCollector collector{};
  if (!stream_spec(bytes, collector)) return std::nullopt;
  return std::move(collector.out);
}

/// Decodes `spec_bytes` and invokes `fn(const ChartSpecModelView&)`, swallowing exceptions to `false`.
template <class Fn>
[[nodiscard]] inline bool with_decoded_spec(std::span<const uint8_t> spec_bytes, Fn&& fn) noexcept {
  try {
    const std::optional<ChartSpecModelView> spec = decode_spec_view(spec_bytes);
    return spec.has_value() && fn(*spec);
  } catch (...) {
    return false;
  }
}

}  // namespace nv::charts
