#import "NveAppleSvgPlugin.h"
#import "nve_svg_apple_core.h"

#include <nve/svg/nve_svg_tables.generated.h>
#include <nve/svg/svg.hpp>

#include <cstring>
#include <optional>
#include <unordered_map>
#include <vector>

namespace nve::svg::apple {

static_assert(NVE_APPLE_CG_SVG_MAX_OPS == svg::picture::kMaxSvgOps, "SVG max ops parity");
static_assert(NVE_APPLE_CG_SVG_PAINT_FILL == svg::kPaintFill, "SVG paint fill flag parity");
static_assert(NVE_APPLE_CG_SVG_PAINT_STROKE == svg::kPaintStroke, "SVG paint stroke flag parity");
static_assert(NVE_APPLE_CG_SVG_PAINT_EVEN_ODD == svg::kPaintEvenOdd, "SVG paint even-odd flag parity");
static_assert(NVE_APPLE_CG_SVG_PAINT_FILL_CURRENT_COLOR == svg::kPaintFillCurrentColor,
              "SVG paint fill currentColor flag parity");
static_assert(NVE_APPLE_CG_SVG_PAINT_STROKE_CURRENT_COLOR == svg::kPaintStrokeCurrentColor,
              "SVG paint stroke currentColor flag parity");

bool render_svg_to_cgcontext(CGContextRef ctx, CGRect bounds, std::span<const uint8_t> bytes,
                             std::optional<uint32_t> tint) noexcept {
  if (!svg::validated_header(bytes)) return false;
  return nve_apple_cg_svg_render_bytes(
      ctx, bounds, bytes.data(), bytes.size(), tint.has_value(), tint.value_or(0u));
}

namespace {

struct SvgNodeState {
  uint32_t picture_id = 0u;
  std::optional<uint32_t> tint;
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

class SvgPaintComponent final : public nve::apple::PaintComponent {
 public:
  uint64_t table_key() const noexcept override { return NVE_TABLE_SVG_KEY; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    svg_.bind(scene);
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
      if (!svg_.has(idx)) {
        binder.clear(nid);
        if (nodes_.erase(nid) > 0u && invalidate_node) invalidate_node(nid);
        return;
      }
      const nve::svg::SvgData data = svg_.at(idx);
      binder.set_one(nid, data.picture);
      SvgNodeState &st = nodes_[nid];
      bool changed = false;
      if (st.tint != data.tint) {
        st.tint = data.tint;
        if (!st.bytes.empty()) changed = true;
      }
      if (data.picture == 0u) {
        if (!st.bytes.empty()) { st.bytes.clear(); changed = true; }
        st.picture_id = 0u;
      } else if (force_fetch || st.picture_id != data.picture || st.bytes.empty() ||
                 scene.resource_dirty(data.picture)) {
        NSData *raw = resources ? resources(data.picture, nve::svg::kSvgPictureKind.value) : nil;
        if (assign_bytes(st.bytes, raw)) changed = true;
        st.picture_id = data.picture;
      }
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
    (void)render_svg_to_cgcontext(ctx, bounds, it->second.bytes, it->second.tint);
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
  nve::svg::SvgTable svg_;
  std::unordered_map<uint32_t, SvgNodeState> nodes_;
};

}  // namespace

std::shared_ptr<nve::apple::PaintComponent> make_svg_paint_component() {
  return std::make_shared<SvgPaintComponent>();
}

}  // namespace nve::svg::apple
