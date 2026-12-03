#import "NveAppleCanvasPlugin.h"
#import "nve_canvas_apple_core.h"

#include <nve/canvas/canvas.hpp>
#include <nve/canvas/nve_canvas_tables.generated.h>

#include <cstring>
#include <unordered_map>
#include <vector>

namespace nve::canvas::apple {

static_assert(NVE_APPLE_CG_DRAW_LIST_MAX_OPS == kMaxDrawOps, "DrawList max ops parity");
static_assert(NVE_APPLE_CG_DRAW_LIST_MAX_POLYLINE_POINTS == kMaxPolylinePoints, "DrawList max polyline parity");
static_assert(NVE_APPLE_CG_DRAW_LIST_MAX_CLIP_DEPTH == kMaxClipDepth, "DrawList max clip depth parity");

DrawListDecodeResult render_draw_list_to_cgcontext(
    CGContextRef ctx,
    CGRect bounds,
    std::span<const uint8_t> bytes) noexcept {
  if (bytes.empty()) return DrawListDecodeResult{DrawListError::Ok, 0u, 0u};
  const DrawListDecodeResult check = validate_draw_list(bytes);
  if (!check.ok()) return check;
  (void)nve_apple_cg_draw_list_render_bytes(ctx, bounds, 0.0, bytes.data(), bytes.size());
  return check;
}

namespace {

struct CanvasNodeState {
  uint32_t draw_list_id = 0u;
  uint32_t generation = 0u;
  std::vector<uint8_t> bytes;
};

bool assign_bytes(std::vector<uint8_t> &dst, NSData *data) {
  const uint8_t *src = data != nil && data.length > 0u ? static_cast<const uint8_t *>(data.bytes) : nullptr;
  const size_t len = data != nil ? data.length : 0u;
  if (len == dst.size() && (len == 0u || std::memcmp(src, dst.data(), len) == 0)) return false;
  if (len == 0u) dst.clear();
  else dst.assign(src, src + len);
  return true;
}

class CanvasPaintComponent final : public nve::apple::PaintComponent {
 public:
  uint64_t table_key() const noexcept override { return NVE_TABLE_CANVAS_KEY; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    canvas_.bind(scene);
  }

  void prepare_batch(const nve::host::SceneReader &scene,
                     const nve::host::SceneTables &tables,
                     const nve::host::TableReader &table,
                     std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners,
                     nve::host::ResourceBinder &binder,
                     NveAppleResourceProvider _Nullable resources,
                     NveAppleInvalidateNode _Nullable invalidate_node) override {
    (void)tables;
    (void)table;
    for (const uint32_t nid : detached_owners) nodes_.erase(nid);

    auto sync_node = [&](uint32_t nid, bool force_fetch) {
      const uint32_t idx = nve::host::node_index(nid);
      if (!canvas_.has(idx)) {
        binder.clear(nid);
        if (nodes_.erase(nid) > 0u && invalidate_node) invalidate_node(nid);
        return;
      }
      const nve::canvas::CanvasData data = canvas_.at(idx);
      binder.set_one(nid, data.draw_list);
      CanvasNodeState &st = nodes_[nid];
      bool changed = false;
      if (data.draw_list == 0u) {
        if (!st.bytes.empty()) { st.bytes.clear(); changed = true; }
        st.draw_list_id = 0u;
      } else if (force_fetch || st.draw_list_id != data.draw_list || st.generation != data.generation ||
                 st.bytes.empty() || scene.resource_dirty(data.draw_list)) {
        NSData *raw = resources ? resources(data.draw_list, nve::canvas::kDrawListKind.value) : nil;
        if (assign_bytes(st.bytes, raw)) changed = true;
        st.draw_list_id = data.draw_list;
      }
      st.generation = data.generation;
      if (changed && invalidate_node) invalidate_node(nid);
    };

    for (const uint32_t nid : dirty_owners) sync_node(nid, false);
    for (const uint32_t nid : resource_dirty_owners) sync_node(nid, true);
  }

  void paint(uint32_t node_id, CGContextRef _Nullable ctx, CGRect bounds,
             nve::apple::PaintPhase phase) const noexcept override {
    if (phase != nve::apple::PaintPhase::BeforeBorders) return;
    const auto it = nodes_.find(node_id);
    if (it == nodes_.end() || it->second.bytes.empty()) return;
    (void)render_draw_list_to_cgcontext(ctx, bounds, it->second.bytes);
  }

  void clear() noexcept override { nodes_.clear(); }

  bool has_payload(uint32_t node_id) const noexcept override {
    const auto it = nodes_.find(node_id);
    return it != nodes_.end() && !it->second.bytes.empty();
  }

  size_t payload_byte_length(uint32_t node_id) const noexcept override {
    const auto it = nodes_.find(node_id);
    return it != nodes_.end() ? it->second.bytes.size() : 0u;
  }

 private:
  nve::canvas::CanvasTable canvas_;
  std::unordered_map<uint32_t, CanvasNodeState> nodes_;
};

}  // namespace

std::shared_ptr<nve::apple::PaintComponent> make_canvas_paint_component() {
  return std::make_shared<CanvasPaintComponent>();
}

}  // namespace nve::canvas::apple
