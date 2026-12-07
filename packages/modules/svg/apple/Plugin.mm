#import <nv/svg/apple/plugin.h>
#import "nv/svg/apple/core.h"

#include <nv/svg/nv_svg_tables.generated.h>
#include <nv/svg/svg.hpp>

#include <cmath>
#include <optional>
#include <unordered_map>
#include <vector>

namespace nv::svg::apple {

bool render_svg_to_cgcontext(CGContextRef ctx, CGRect bounds, std::span<const uint8_t> bytes,
                             std::optional<uint32_t> tint, CGFloat corner_radius, bool mirror_horizontal) noexcept {
  if (!svg::validated_header(bytes)) return false;
  if (ctx != nullptr && std::isfinite(corner_radius) && corner_radius > 0.0 &&
      bounds.size.width > 0.0 && bounds.size.height > 0.0) {
    const CGFloat r = std::fmin(corner_radius, std::fmin(bounds.size.width * 0.5, bounds.size.height * 0.5));
    if (r > 0.0) {
      CGPathRef clipPath = CGPathCreateWithRoundedRect(bounds, r, r, nullptr);
      if (clipPath != nullptr) {
        CGContextSaveGState(ctx);
        CGContextAddPath(ctx, clipPath);
        CGContextClip(ctx);
        CGPathRelease(clipPath);
        const bool ok = nv_apple_cg_svg_render_bytes(
            ctx, bounds, bytes.data(), bytes.size(), tint.has_value(), tint.value_or(0u), mirror_horizontal);
        CGContextRestoreGState(ctx);
        return ok;
      }
    }
  }
  return nv_apple_cg_svg_render_bytes(
      ctx, bounds, bytes.data(), bytes.size(), tint.has_value(), tint.value_or(0u), mirror_horizontal);
}

namespace {

struct SvgNodeState {
  uint32_t picture_id = 0u;
  std::optional<uint32_t> tint;
  bool has_current_color = false;
  bool mirror = false;
  std::vector<uint8_t> bytes;
};

class SvgPaintComponent final : public nv::apple::PaintComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_SVG_KEY; }
  bool watches_typography() const noexcept override { return true; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    svg_.bind(scene);
  }

  void prune_inactive(const nv::host::SceneReader &scene) noexcept override {
    nv::host::prune_inactive_primary_nodes(scene, svg_.table(), nodes_);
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
    const uint8_t my_slot = static_cast<uint8_t>(table.slot());
    if (full) prune_inactive(scene);
    for (const uint32_t nid : detached_owners) nodes_.erase(nid);

    auto sync_node = [&](uint32_t nid, bool force_fetch) {
      const uint32_t idx = nv::host::node_index(nid);
      const NvNodeRow *node_row = scene.row(idx);
      if (node_row == nullptr || node_row->primary_slot != my_slot || !svg_.has(idx)) {
        binder.clear(nid);
        if (nodes_.erase(nid) > 0u && invalidate_node) invalidate_node(nid);
        return;
      }
      const nv::svg::SvgData data = svg_.at(idx);
      binder.set_one(nid, data.picture);
      SvgNodeState &st = nodes_[nid];
      bool changed = false;
      if (data.picture == 0u) {
        if (!st.bytes.empty()) { st.bytes.clear(); changed = true; }
        st.has_current_color = false;
        st.picture_id = 0u;
      } else if (force_fetch || st.picture_id != data.picture || st.bytes.empty() ||
                 scene.resource_dirty(data.picture)) {
        NSData *raw = resources ? resources(data.picture, nv::svg::kSvgPictureKind.value) : nil;
        if (nv::apple::assign_nsdata_bytes(st.bytes, raw)) {
          const auto vr = nv::svg::picture::validate(st.bytes);
          st.has_current_color =
              vr.ok() &&
              ((vr.seen_flags & (nv::svg::picture::kPaintFillCurrentColor | nv::svg::picture::kPaintStrokeCurrentColor)) != 0u);
          changed = true;
        }
        st.picture_id = data.picture;
      }
      const std::optional<uint32_t> next_tint =
          st.has_current_color
              ? (data.tint ? data.tint : std::optional<uint32_t>(nv::host::resolve_inherited_text_color(scene, tables, idx)))
              : std::nullopt;
      if (st.tint != next_tint) {
        st.tint = next_tint;
        if (!st.bytes.empty()) changed = true;
      }
      const bool next_mirror = data.mirror_directional && scene.is_rtl(idx);
      if (st.mirror != next_mirror) {
        st.mirror = next_mirror;
        if (!st.bytes.empty()) changed = true;
      }
      if (changed && invalidate_node) invalidate_node(nid);
    };

    nv::apple::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_node);
  }

  void paint(const nv::apple::PaintContext &paint) const noexcept override {
    if (paint.phase != nv::apple::PaintPhase::BeforeBorders) return;
    const auto it = nodes_.find(paint.node_id);
    if (it == nodes_.end() || it->second.bytes.empty()) return;
    (void)render_svg_to_cgcontext(paint.ctx, paint.bounds, it->second.bytes, it->second.tint,
                                  paint.corner_radius, it->second.mirror);
  }

  void clear() noexcept override { nodes_.clear(); }

  bool has_payload(uint32_t node_id) const noexcept override {
    return payload_byte_length(node_id) > 0u;
  }

  size_t payload_byte_length(uint32_t node_id) const noexcept override {
    return nv::apple::payload_byte_length_for(nodes_, node_id);
  }

 private:
  nv::svg::SvgTable svg_;
  std::unordered_map<uint32_t, SvgNodeState> nodes_;
};

}  // namespace

std::shared_ptr<nv::apple::PaintComponent> make_svg_paint_component() {
  return std::make_shared<SvgPaintComponent>();
}

}  // namespace nv::svg::apple
