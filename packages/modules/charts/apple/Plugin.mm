#import <nv/charts/apple/plugin.h>
#import "Renderer.h"

#include <array>
#include <cstring>
#include <optional>
#include <unordered_map>
#include <vector>

namespace nv::charts::apple {

namespace {

struct ChartNodeState {
  uint32_t spec_id = 0u;
  uint32_t palette_id = 0u;
  std::vector<uint8_t> spec_bytes;
  std::vector<uint8_t> palette_bytes;
  std::optional<ChartSpecModelView> decoded;  // Borrows `std::string_view`s from `spec_bytes`; reset BEFORE mutating!
  ChartPalette palette = kDefaultDarkPalette;
  std::optional<ChartSelection> selected;
  std::optional<ChartSelection> hovered;

  ChartNodeState() = default;
  ChartNodeState(const ChartNodeState &) = delete;
  ChartNodeState &operator=(const ChartNodeState &) = delete;
};

[[nodiscard]] bool update_chart_spec(ChartNodeState &st, NSData *_Nullable data) {
  const uint8_t *src = data != nil && data.length > 0u ? static_cast<const uint8_t *>(data.bytes) : nullptr;
  const size_t len = data != nil ? data.length : 0u;
  if (len == st.spec_bytes.size() && (len == 0u || std::memcmp(src, st.spec_bytes.data(), len) == 0)) return false;
  st.decoded.reset();  // Clear borrowed `string_view`s BEFORE mutating `spec_bytes`.
  if (len == 0u) st.spec_bytes.clear();
  else st.spec_bytes.assign(src, src + len);
  if (!st.spec_bytes.empty()) st.decoded = decode_spec_view(st.spec_bytes);
  return true;
}

class ChartsPaintComponent final : public nv::apple::PaintComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_CHART_KEY; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    chart_.bind(scene);
    raw_table_.bind(scene, NV_TABLE_CHART_DESC);
  }

  void prune_inactive(const nv::host::SceneReader &scene) noexcept override {
    nv::host::prune_inactive_primary_nodes(scene, raw_table_, nodes_);
  }

  void prepare_batch(const nv::host::SceneReader &scene,
                     const nv::host::SceneTables &tables,
                     const nv::host::TableReader &table,
                     std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners,
                     nv::host::ResourceBinder &binder,
                     NvAppleResourceProvider _Nullable resources,
                     NvAppleInvalidateNode _Nullable invalidate_node,
                     bool full) override {
    (void)tables;
    const uint8_t my_slot = static_cast<uint8_t>(table.slot());
    if (full) prune_inactive(scene);
    for (const uint32_t nid : detached_owners) nodes_.erase(nid);

    auto sync_node = [&](uint32_t nid, bool force_fetch) {
      const uint32_t idx = nv::host::node_index(nid);
      const NvNodeRow *node_row = scene.row(idx);
      if (node_row == nullptr || node_row->primary_slot != my_slot || !chart_.has(idx)) {
        binder.clear(nid);
        if (nodes_.erase(nid) > 0u && invalidate_node) invalidate_node(nid);
        return;
      }
      const ChartRowData data = chart_.at(idx);
      std::array<uint32_t, 2u> bound_ids{};
      size_t bound_count = 0u;
      if (data.spec != 0u) bound_ids[bound_count++] = data.spec;
      if (data.palette != 0u && data.palette != data.spec) bound_ids[bound_count++] = data.palette;
      if (bound_count == 0u) binder.clear(nid);
      else binder.set(nid, std::span<const uint32_t>(bound_ids.data(), bound_count));

      ChartNodeState &st = nodes_[nid];
      bool changed = false;

      if (data.spec == 0u) {
        st.decoded.reset();
        if (!st.spec_bytes.empty()) { st.spec_bytes.clear(); changed = true; }
        st.spec_id = 0u;
      } else if (force_fetch || st.spec_id != data.spec || st.spec_bytes.empty() || scene.resource_dirty(data.spec)) {
        NSData *raw = resources ? resources(data.spec, kChartSpecKind.value) : nil;
        if (update_chart_spec(st, raw)) changed = true;
        if (st.decoded.has_value()) scratch_.reserve_for(*st.decoded);
        st.spec_id = data.spec;
      }

      if (data.palette == 0u) {
        if (!st.palette_bytes.empty() || !(st.palette == kDefaultDarkPalette)) {
          st.palette_bytes.clear();
          st.palette = kDefaultDarkPalette;
          changed = true;
        }
        st.palette_id = 0u;
      } else if (force_fetch || st.palette_id != data.palette || st.palette_bytes.empty() ||
                 scene.resource_dirty(data.palette)) {
        NSData *raw = resources ? resources(data.palette, kChartPaletteKind.value) : nil;
        if (nv::apple::assign_nsdata_bytes(st.palette_bytes, raw)) {
          st.palette = decode_palette(st.palette_bytes).value_or(kDefaultDarkPalette);
          changed = true;
        }
        st.palette_id = data.palette;
      }

      if (st.selected != data.selected || st.hovered != data.hovered) {
        st.selected = data.selected;
        st.hovered = data.hovered;
        changed = true;
      }

      if (changed && invalidate_node) invalidate_node(nid);
    };

    nv::apple::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_node);
  }

  void paint(const nv::apple::PaintContext &paint) const noexcept override {
    if (paint.phase != nv::apple::PaintPhase::BeforeBorders) return;
    const auto it = nodes_.find(paint.node_id);
    if (it == nodes_.end() || !it->second.decoded.has_value()) return;
    (void)render_chart_model(paint.ctx, paint.bounds, *it->second.decoded, it->second.palette,
                             scratch_, paint.corner_radius, it->second.selected, it->second.hovered);
  }

  void clear() noexcept override { nodes_.clear(); }

  bool has_payload(uint32_t node_id) const noexcept override {
    const auto it = nodes_.find(node_id);
    return it != nodes_.end() && it->second.decoded.has_value();
  }

  size_t payload_byte_length(uint32_t node_id) const noexcept override {
    const auto it = nodes_.find(node_id);
    return (it != nodes_.end() && it->second.decoded.has_value()) ? it->second.spec_bytes.size() : 0u;
  }

 private:
  ChartTable chart_;
  nv::host::BoundTable raw_table_;
  std::unordered_map<uint32_t, ChartNodeState> nodes_;
  mutable ChartRenderScratch scratch_;
};

}  // namespace

bool render_chart_to_cgcontext(CGContextRef ctx, CGRect bounds, std::span<const uint8_t> spec_bytes,
                               const ChartPalette &palette, CGFloat corner_radius,
                               std::optional<ChartSelection> selected,
                               std::optional<ChartSelection> hovered) noexcept {
  if (ctx == nullptr) return false;
  try {
    const auto decoded = decode_spec_view(spec_bytes);
    if (!decoded.has_value()) return false;
    ChartRenderScratch scratch;
    scratch.reserve_for(*decoded);
    return render_chart_model(ctx, bounds, *decoded, palette, scratch, corner_radius, selected, hovered);
  } catch (...) {
    return false;
  }
}

std::shared_ptr<nv::apple::PaintComponent> make_charts_paint_component() {
  return std::make_shared<ChartsPaintComponent>();
}

}  // namespace nv::charts::apple
