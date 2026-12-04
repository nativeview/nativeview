#import "NveAppleProgressPlugin.h"

#include <nve/host/bound_table.hpp>
#include <nve/progress/nve_progress_tables.generated.h>

#include <algorithm>
#include <cmath>
#include <ctime>
#include <optional>
#include <unordered_map>

namespace nve::progress::apple {

namespace {

struct ProgressNodeState {
  float value = 0.0f;
  float total = 1.0f;
  bool indeterminate = false;
  bool counts_down = false;
  int64_t timer_start_s = 0;
  int64_t timer_end_s = 0;
  std::optional<uint32_t> tint;
  uint32_t fallback_rgba = 0xFF000000u;

  bool operator==(const ProgressNodeState &o) const noexcept {
    return std::memcmp(&value, &o.value, sizeof(float)) == 0 &&
           std::memcmp(&total, &o.total, sizeof(float)) == 0 &&
           indeterminate == o.indeterminate && counts_down == o.counts_down &&
           timer_start_s == o.timer_start_s && timer_end_s == o.timer_end_s &&
           tint == o.tint && fallback_rgba == o.fallback_rgba;
  }
};

class ProgressPaintComponent final : public nve::apple::PaintComponent {
 public:
  explicit ProgressPaintComponent(std::optional<int64_t> fixed_now_s) noexcept : fixed_now_s_(fixed_now_s) {}

  uint64_t table_key() const noexcept override { return NVE_TABLE_PROGRESS_KEY; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_PROGRESS_DESC);
  }

  void prune_inactive(const nve::host::SceneReader &scene) noexcept override {
    nve::host::prune_inactive_primary_nodes(scene, table_, nodes_);
  }

  void prepare_batch(const nve::host::SceneReader &scene,
                     const nve::host::SceneTables &tables,
                     const nve::host::TableReader &table,
                     std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners,
                     nve::host::ResourceBinder &binder,
                     NveAppleResourceProvider _Nullable resources,
                     NveAppleInvalidateNode _Nullable invalidate_node,
                     bool full) override {
    (void)binder;
    (void)resources;
    const uint8_t my_slot = static_cast<uint8_t>(table.slot());
    if (full) prune_inactive(scene);
    for (const uint32_t nid : detached_owners) nodes_.erase(nid);

    auto sync_node = [&](uint32_t nid, bool) {
      const uint32_t idx = nve::host::node_index(nid);
      const NveNodeRow *node_row = scene.row(idx);
      if (node_row == nullptr || node_row->primary_slot != my_slot || !table_.has(idx)) {
        if (nodes_.erase(nid) > 0u && invalidate_node) invalidate_node(nid);
        return;
      }
      const nve::host::RowRef row = table_.at(idx);
      ProgressNodeState next{};
      next.value = row.f32(NVE_TABLE_PROGRESS_VALUE);
      next.total = row.f32(NVE_TABLE_PROGRESS_TOTAL);
      next.indeterminate = row.boolean(NVE_TABLE_PROGRESS_INDETERMINATE);
      next.counts_down = row.boolean(NVE_TABLE_PROGRESS_COUNTS_DOWN);
      next.timer_start_s = row.i64(NVE_TABLE_PROGRESS_TIMER_START_S);
      next.timer_end_s = row.i64(NVE_TABLE_PROGRESS_TIMER_END_S);
      if (const auto c = row.opt_color(NVE_TABLE_PROGRESS_TINT)) next.tint = c->packed;
      next.fallback_rgba = nve::host::resolve_inherited_text_color(scene, tables, idx);

      auto [it, inserted] = nodes_.emplace(nid, next);
      if (inserted || !(it->second == next)) {
        it->second = next;
        if (invalidate_node) invalidate_node(nid);
      }
    };

    nve::apple::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_node);
  }

  void paint(const nve::apple::PaintContext &paint) const noexcept override {
    if (paint.phase != nve::apple::PaintPhase::BeforeBorders) return;
    const auto it = nodes_.find(paint.node_id);
    if (it == nodes_.end()) return;
    const auto &st = it->second;
    const int64_t now_s = fixed_now_s_.value_or(static_cast<int64_t>(std::time(nullptr)));
    (void)render_progress_to_cgcontext(
        paint.ctx, paint.bounds, st.value, st.total, st.indeterminate, st.counts_down,
        st.timer_start_s, st.timer_end_s, now_s, st.tint, st.fallback_rgba, paint.corner_radius);
  }

  void clear() noexcept override { nodes_.clear(); }

  bool has_payload(uint32_t node_id) const noexcept override {
    return nodes_.find(node_id) != nodes_.end();
  }

  size_t payload_byte_length(uint32_t node_id) const noexcept override {
    return has_payload(node_id) ? sizeof(ProgressNodeState) : 0u;
  }

 private:
  std::optional<int64_t> fixed_now_s_;
  nve::host::BoundTable table_;
  std::unordered_map<uint32_t, ProgressNodeState> nodes_;
};

}  // namespace

std::optional<double> compute_progress_fraction(float value, float total, bool indeterminate, bool counts_down,
                                                int64_t timer_start_s, int64_t timer_end_s,
                                                int64_t now_epoch_s) noexcept {
  if (indeterminate) return std::nullopt;
  double frac = 0.0;
  if (timer_end_s > timer_start_s) {
    const uint64_t span = static_cast<uint64_t>(timer_end_s) - static_cast<uint64_t>(timer_start_s);
    uint64_t elapsed = 0u;
    if (now_epoch_s <= timer_start_s) {
      elapsed = 0u;
    } else if (now_epoch_s >= timer_end_s) {
      elapsed = span;
    } else {
      elapsed = static_cast<uint64_t>(now_epoch_s) - static_cast<uint64_t>(timer_start_s);
    }
    frac = static_cast<double>(elapsed) / static_cast<double>(span);
  } else {
    if (!std::isfinite(value) || !std::isfinite(total) || total <= 0.0f) return 0.0;
    frac = std::clamp(static_cast<double>(value) / static_cast<double>(total), 0.0, 1.0);
  }
  const double resolved = counts_down ? (1.0 - frac) : frac;
  return resolved == 0.0 ? 0.0 : resolved;
}

bool render_progress_to_cgcontext(CGContextRef ctx, CGRect bounds, float value, float total,
                                  bool indeterminate, bool counts_down, int64_t timer_start_s, int64_t timer_end_s,
                                  int64_t now_epoch_s, std::optional<uint32_t> tint, uint32_t fallback_rgba,
                                  CGFloat corner_radius) noexcept {
  if (ctx == nullptr) return false;
  const CGFloat w = bounds.size.width;
  const CGFloat h = bounds.size.height;
  if (!std::isfinite(w) || !std::isfinite(h) || w <= 0.0 || h <= 0.0) return false;

  const uint32_t fg = tint.value_or(fallback_rgba);
  const uint32_t bg = (fg & 0x00FFFFFFu) | (std::max<uint32_t>((((fg >> 24u) & 0xFFu) * 51u + 127u) / 255u, 24u) << 24u);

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

  const CGFloat bar_h = h <= 12.0 ? h : 8.0;
  const CGFloat top = bounds.origin.y + (h - bar_h) * 0.5;
  const CGFloat rad = bar_h * 0.5;
  const CGRect track_rect = CGRectMake(bounds.origin.x, top, w, bar_h);
  CGPathRef track_path = CGPathCreateWithRoundedRect(track_rect, rad, rad, nullptr);
  if (track_path != nullptr) {
    CGContextSetFillColorWithColor(ctx, nve::apple::color_from_rgba(bg).CGColor);
    CGContextAddPath(ctx, track_path);
    CGContextFillPath(ctx);

    const auto frac = compute_progress_fraction(
        value, total, indeterminate, counts_down, timer_start_s, timer_end_s, now_epoch_s);
    CGFloat seg_x = bounds.origin.x;
    CGFloat seg_w = 0.0;
    if (!frac.has_value()) {
      seg_x = bounds.origin.x + w * 0.325;
      seg_w = w * 0.35;
    } else if (*frac > 0.0) {
      seg_w = w * static_cast<CGFloat>(*frac);
    }

    if (seg_w > 0.0) {
      CGContextSaveGState(ctx);
      CGContextAddPath(ctx, track_path);
      CGContextClip(ctx);
      const CGFloat seg_r = std::fmin(rad, seg_w * 0.5);
      CGPathRef seg_path = CGPathCreateWithRoundedRect(CGRectMake(seg_x, top, seg_w, bar_h), seg_r, seg_r, nullptr);
      if (seg_path != nullptr) {
        CGContextSetFillColorWithColor(ctx, nve::apple::color_from_rgba(fg).CGColor);
        CGContextAddPath(ctx, seg_path);
        CGContextFillPath(ctx);
        CGPathRelease(seg_path);
      }
      CGContextRestoreGState(ctx);
    }
    CGPathRelease(track_path);
  }

  CGContextRestoreGState(ctx);
  return true;
}

std::shared_ptr<nve::apple::PaintComponent> make_progress_paint_component(std::optional<int64_t> fixed_now_s) {
  return std::make_shared<ProgressPaintComponent>(fixed_now_s);
}

}  // namespace nve::progress::apple
