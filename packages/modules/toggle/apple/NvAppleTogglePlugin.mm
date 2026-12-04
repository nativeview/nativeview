#import "NvAppleTogglePlugin.h"

#include <nv/host/bound_table.hpp>
#include <nv/toggle/nv_toggle_tables.generated.h>

#include <algorithm>
#include <cmath>
#include <optional>
#include <unordered_map>

namespace nv::toggle::apple {

namespace {

inline void set_rgba_fill(CGContextRef ctx, uint32_t rgba) noexcept {
  CGContextSetRGBFillColor(
      ctx,
      static_cast<CGFloat>(rgba & 0xFFu) / 255.0,
      static_cast<CGFloat>((rgba >> 8u) & 0xFFu) / 255.0,
      static_cast<CGFloat>((rgba >> 16u) & 0xFFu) / 255.0,
      static_cast<CGFloat>((rgba >> 24u) & 0xFFu) / 255.0);
}

bool has_visual_children(const nv::host::SceneReader &scene, uint32_t node_index) noexcept {
  const NvNodeRow *row = scene.row(node_index);
  if (row == nullptr || row->child_len == 0u) return false;
  const auto kids = scene.children(row->child_off, row->child_len);
  if (!kids) return false;
  for (const uint32_t raw_child : *kids) {
    const uint32_t cidx = nv::host::node_index(raw_child);
    if (!scene.is_live(cidx) || scene.node_id(cidx) != raw_child) continue;
    if (nv::host::is_display_none(scene, cidx)) continue;
    return true;
  }
  return false;
}

struct ToggleNodeState {
  bool checked = false;
  bool disabled = false;
  std::optional<uint32_t> tint;
  bool has_visual_children = false;
  bool operator==(const ToggleNodeState &) const noexcept = default;
};

class TogglePaintComponent final : public nv::apple::PaintComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_TOGGLE_KEY; }
  bool invalidates_on_children() const noexcept override { return true; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_TOGGLE_DESC);
  }

  void prune_inactive(const nv::host::SceneReader &scene) noexcept override {
    nv::host::prune_inactive_primary_nodes(scene, table_, nodes_);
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
    (void)binder;
    (void)resources;
    const uint8_t my_slot = static_cast<uint8_t>(table.slot());
    if (full) prune_inactive(scene);
    for (const uint32_t nid : detached_owners) nodes_.erase(nid);

    auto sync_node = [&](uint32_t nid, bool) {
      const uint32_t idx = nv::host::node_index(nid);
      const NvNodeRow *node_row = scene.row(idx);
      if (node_row == nullptr || node_row->primary_slot != my_slot || !table_.has(idx)) {
        if (nodes_.erase(nid) > 0u && invalidate_node) invalidate_node(nid);
        return;
      }
      const nv::host::RowRef row = table_.at(idx);
      ToggleNodeState next{};
      next.checked = row.boolean(NV_TABLE_TOGGLE_CHECKED);
      next.disabled = row.boolean(NV_TABLE_TOGGLE_DISABLED);
      if (const auto c = row.opt_color(NV_TABLE_TOGGLE_TINT)) next.tint = c->packed;
      next.has_visual_children = has_visual_children(scene, idx);

      auto [it, inserted] = nodes_.emplace(nid, next);
      if (inserted || !(it->second == next)) {
        it->second = next;
        if (invalidate_node) invalidate_node(nid);
      }
    };

    nv::apple::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_node);
  }

  void paint(const nv::apple::PaintContext &paint) const noexcept override {
    if (paint.phase != nv::apple::PaintPhase::BeforeBorders) return;
    const auto it = nodes_.find(paint.node_id);
    if (it == nodes_.end() || it->second.has_visual_children) return;
    (void)render_toggle_to_cgcontext(
        paint.ctx, paint.bounds, it->second.checked, it->second.disabled, it->second.tint, paint.corner_radius);
  }

  void clear() noexcept override { nodes_.clear(); }

  bool has_payload(uint32_t node_id) const noexcept override {
    const auto it = nodes_.find(node_id);
    return it != nodes_.end() && !it->second.has_visual_children;
  }

  size_t payload_byte_length(uint32_t node_id) const noexcept override {
    return has_payload(node_id) ? sizeof(ToggleNodeState) : 0u;
  }

 private:
  nv::host::BoundTable table_;
  std::unordered_map<uint32_t, ToggleNodeState> nodes_;
};

}  // namespace

bool render_toggle_to_cgcontext(CGContextRef ctx, CGRect bounds, bool checked, bool disabled,
                                std::optional<uint32_t> tint, CGFloat corner_radius) noexcept {
  if (ctx == nullptr) return false;
  const CGFloat w = bounds.size.width;
  const CGFloat h = bounds.size.height;
  if (!std::isfinite(w) || !std::isfinite(h) || w <= 0.0 || h <= 0.0) return false;

  const CGFloat track_h = std::fmin(h, w / 1.5);
  const CGFloat track_w = std::fmin(track_h * 1.8, w);
  if (track_h <= 0.0 || track_w <= 0.0) return false;

  CGContextSaveGState(ctx);
  if (std::isfinite(corner_radius) && corner_radius > 0.0) {
    const CGFloat cr = std::fmin(corner_radius, std::fmin(w * 0.5, h * 0.5));
    if (cr > 0.0) {
      CGPathRef clip = CGPathCreateWithRoundedRect(bounds, cr, cr, nullptr);
      if (clip != nullptr) {
        CGContextAddPath(ctx, clip);
        CGContextClip(ctx);
        CGPathRelease(clip);
      }
    }
  }

  const CGFloat ox = bounds.origin.x + (w - track_w) * 0.5;
  const CGFloat oy = bounds.origin.y + (h - track_h) * 0.5;
  const CGFloat radius = track_h * 0.5;

  uint32_t track_rgba = 0u;
  if (checked) {
    const uint32_t base = tint.value_or(0xFFFF7A00u);
    const uint8_t a = static_cast<uint8_t>((base >> 24u) & 0xFFu);
    const uint8_t eff_a = disabled ? static_cast<uint8_t>(a / 2u) : a;
    track_rgba = (base & 0x00FFFFFFu) | (static_cast<uint32_t>(eff_a) << 24u);
  } else {
    track_rgba = disabled ? 0x30938E8Eu : 0x60938E8Eu;
  }

  const CGRect track_rect = CGRectMake(ox, oy, track_w, track_h);
  CGPathRef track_path = CGPathCreateWithRoundedRect(track_rect, radius, radius, nullptr);
  if (track_path != nullptr) {
    set_rgba_fill(ctx, track_rgba);
    CGContextAddPath(ctx, track_path);
    CGContextFillPath(ctx);
    CGPathRelease(track_path);
  }

  const CGFloat inset = std::fmin(std::clamp(track_h * 0.1, 1.5, 3.0), track_h * 0.4);
  const CGFloat thumb_r = std::fmax(track_h * 0.5 - inset, 1.0);
  const CGFloat thumb_cx = checked ? (ox + track_w - inset - thumb_r) : (ox + inset + thumb_r);
  const CGFloat thumb_cy = oy + track_h * 0.5;
  const CGRect thumb_rect = CGRectMake(thumb_cx - thumb_r, thumb_cy - thumb_r, thumb_r * 2.0, thumb_r * 2.0);
  set_rgba_fill(ctx, disabled ? 0xB4FFFFFFu : 0xFFFFFFFFu);
  CGContextFillEllipseInRect(ctx, thumb_rect);

  CGContextRestoreGState(ctx);
  return true;
}

std::shared_ptr<nv::apple::PaintComponent> make_toggle_paint_component() {
  return std::make_shared<TogglePaintComponent>();
}

}  // namespace nv::toggle::apple
