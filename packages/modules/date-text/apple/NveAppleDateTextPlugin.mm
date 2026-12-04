#import "NveAppleDateTextPlugin.h"

#import <CoreText/CoreText.h>
#include <nve/date_text/nve_date_text_tables.generated.h>
#include <nve/host/bound_table.hpp>

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <ctime>
#include <optional>
#include <string>
#include <unordered_map>
#include <vector>

namespace nve::date_text::apple {

namespace {

inline uint64_t abs_diff_i64(int64_t a, int64_t b) noexcept {
  const uint64_t ua = static_cast<uint64_t>(a) ^ (uint64_t{1} << 63u);
  const uint64_t ub = static_cast<uint64_t>(b) ^ (uint64_t{1} << 63u);
  return ua >= ub ? (ua - ub) : (ub - ua);
}

struct UtcDateTime {
  int64_t year;
  uint32_t month, day, hour, minute, second;
};

UtcDateTime utc_components(int64_t epoch_s) noexcept {
  int64_t days = epoch_s / 86400;
  int64_t rem = epoch_s % 86400;
  if (rem < 0) {
    rem += 86400;
    --days;
  }
  const uint32_t secs_of_day = static_cast<uint32_t>(rem);
  const uint32_t hour = secs_of_day / 3600u;
  const uint32_t minute = (secs_of_day % 3600u) / 60u;
  const uint32_t second = secs_of_day % 60u;

  const int64_t z = days + 719468;
  const int64_t era = (z >= 0 ? z : z - 146096) / 146097;
  const uint64_t doe = static_cast<uint64_t>(z - era * 146097);
  const uint64_t yoe = (doe - doe / 1460u + doe / 36524u - doe / 146096u) / 365u;
  const int64_t y = static_cast<int64_t>(yoe) + era * 400;
  const uint64_t doy = doe - (365u * yoe + yoe / 4u - yoe / 100u);
  const uint64_t mp = (5u * doy + 2u) / 153u;
  const uint32_t day = static_cast<uint32_t>(doy - (153u * mp + 2u) / 5u + 1u);
  const uint32_t month = static_cast<uint32_t>(mp < 10u ? mp + 3u : mp - 9u);
  const int64_t year = y + (month <= 2u ? 1 : 0);
  return UtcDateTime{year, month, day, hour, minute, second};
}

std::string format_hms(uint64_t total_secs) {
  const uint64_t hours = total_secs / 3600u;
  const uint32_t mins = static_cast<uint32_t>((total_secs % 3600u) / 60u);
  const uint32_t secs = static_cast<uint32_t>(total_secs % 60u);
  char buf[48];
  if (hours > 0u) {
    std::snprintf(buf, sizeof(buf), "%llu:%02u:%02u", static_cast<unsigned long long>(hours), mins, secs);
  } else {
    std::snprintf(buf, sizeof(buf), "%u:%02u", mins, secs);
  }
  return std::string(buf);
}

std::string format_compact_duration(uint64_t total_secs) {
  char buf[48];
  if (total_secs == 0u) return "0s";
  if (total_secs < 60u) {
    std::snprintf(buf, sizeof(buf), "%llus", static_cast<unsigned long long>(total_secs));
    return std::string(buf);
  }
  if (total_secs < 3600u) {
    const uint64_t m = total_secs / 60u;
    const uint64_t s = total_secs % 60u;
    if (s == 0u) std::snprintf(buf, sizeof(buf), "%llum", static_cast<unsigned long long>(m));
    else std::snprintf(buf, sizeof(buf), "%llum %llus", static_cast<unsigned long long>(m), static_cast<unsigned long long>(s));
    return std::string(buf);
  }
  if (total_secs < 86400u) {
    const uint64_t h = total_secs / 3600u;
    const uint64_t m = (total_secs % 3600u) / 60u;
    if (m == 0u) std::snprintf(buf, sizeof(buf), "%lluh", static_cast<unsigned long long>(h));
    else std::snprintf(buf, sizeof(buf), "%lluh %llum", static_cast<unsigned long long>(h), static_cast<unsigned long long>(m));
    return std::string(buf);
  }
  const uint64_t d = total_secs / 86400u;
  const uint64_t h = (total_secs % 86400u) / 3600u;
  if (h == 0u) std::snprintf(buf, sizeof(buf), "%llud", static_cast<unsigned long long>(d));
  else std::snprintf(buf, sizeof(buf), "%llud %lluh", static_cast<unsigned long long>(d), static_cast<unsigned long long>(h));
  return std::string(buf);
}

nve::host::TextStyle resolve_inherited_style(const nve::host::SceneReader &scene,
                                             const nve::host::SceneTables &tables, uint32_t idx) noexcept {
  std::vector<uint32_t> chain;
  uint32_t cur = idx;
  for (uint32_t depth = 0u; depth < scene.node_capacity() && scene.is_live(cur); ++depth) {
    chain.push_back(cur);
    const NveNodeRow *row = scene.row(cur);
    if (row == nullptr || row->parent == 0u) break;
    const uint32_t parent_idx = nve::host::node_index(row->parent);
    if (parent_idx == cur) break;
    cur = parent_idx;
  }
  nve::host::TextStyle style{};
  for (auto it = chain.rbegin(); it != chain.rend(); ++it) {
    style = nve::host::inherit_text_style(style, tables, scene, *it);
  }
  return style;
}

struct DateTextNodeState {
  int64_t start_epoch_s = 0;
  int64_t target_epoch_s = 0;
  uint32_t mode = NVE_DATE_TEXT_MODE_TIMER;
  std::string fallback;
  float font_size = 16.0f;
  uint16_t font_weight = 400u;
  uint32_t text_align = NVE_TEXT_ALIGN_START;
  uint32_t color_rgba = 0xFF000000u;

  bool operator==(const DateTextNodeState &o) const noexcept {
    return start_epoch_s == o.start_epoch_s && target_epoch_s == o.target_epoch_s &&
           mode == o.mode && fallback == o.fallback &&
           std::memcmp(&font_size, &o.font_size, sizeof(float)) == 0 &&
           font_weight == o.font_weight && text_align == o.text_align && color_rgba == o.color_rgba;
  }
};

class DateTextPaintComponent final : public nve::apple::PaintComponent {
 public:
  explicit DateTextPaintComponent(std::optional<int64_t> fixed_now_s) noexcept : fixed_now_s_(fixed_now_s) {}

  uint64_t table_key() const noexcept override { return NVE_TABLE_DATE_TEXT_KEY; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_DATE_TEXT_DESC);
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
      const nve::host::TextStyle style = resolve_inherited_style(scene, tables, idx);
      DateTextNodeState next{};
      next.start_epoch_s = row.i64(NVE_TABLE_DATE_TEXT_START_EPOCH_S);
      next.target_epoch_s = row.i64(NVE_TABLE_DATE_TEXT_TARGET_EPOCH_S);
      next.mode = row.bits(NVE_TABLE_DATE_TEXT_MODE);
      next.fallback = std::string(row.str(NVE_TABLE_DATE_TEXT_FALLBACK, scene));
      next.font_size = style.font_size;
      next.font_weight = style.font_weight;
      next.text_align = style.text_align;
      next.color_rgba = style.color;

      auto [it, inserted] = nodes_.emplace(nid, next);
      if (inserted || !(it->second == next)) {
        it->second = std::move(next);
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
    const std::string text = format_date_text(st.start_epoch_s, st.target_epoch_s, st.mode, st.fallback, now_s);
    (void)render_date_text_to_cgcontext(
        paint.ctx, paint.bounds, text, st.font_size, st.font_weight, st.text_align, st.color_rgba, paint.corner_radius);
  }

  void clear() noexcept override { nodes_.clear(); }

  bool has_payload(uint32_t node_id) const noexcept override {
    return nodes_.find(node_id) != nodes_.end();
  }

  size_t payload_byte_length(uint32_t node_id) const noexcept override {
    return has_payload(node_id) ? sizeof(DateTextNodeState) : 0u;
  }

 private:
  std::optional<int64_t> fixed_now_s_;
  nve::host::BoundTable table_;
  std::unordered_map<uint32_t, DateTextNodeState> nodes_;
};

}  // namespace

std::string format_date_text(int64_t start_epoch_s, int64_t target_epoch_s, uint32_t mode,
                             std::string_view fallback, int64_t now_epoch_s) {
  switch (mode) {
    case NVE_DATE_TEXT_MODE_TIMER:
      if (target_epoch_s != 0) return format_hms(abs_diff_i64(target_epoch_s, now_epoch_s));
      if (start_epoch_s != 0) {
        return format_hms(now_epoch_s > start_epoch_s ? abs_diff_i64(now_epoch_s, start_epoch_s) : 0u);
      }
      return fallback.empty() ? std::string("0:00") : std::string(fallback);

    case NVE_DATE_TEXT_MODE_BOUNDED_COUNTDOWN: {
      if (target_epoch_s == 0 && start_epoch_s == 0) {
        return fallback.empty() ? std::string("0:00") : std::string(fallback);
      }
      const int64_t eff_now = (start_epoch_s != 0 && now_epoch_s < start_epoch_s) ? start_epoch_s : now_epoch_s;
      return format_hms(target_epoch_s > eff_now ? abs_diff_i64(target_epoch_s, eff_now) : 0u);
    }

    case NVE_DATE_TEXT_MODE_RELATIVE:
      if (target_epoch_s == 0 && !fallback.empty()) return std::string(fallback);
      return format_compact_duration(abs_diff_i64(target_epoch_s, now_epoch_s));

    case NVE_DATE_TEXT_MODE_OFFSET: {
      if (target_epoch_s == 0 && !fallback.empty()) return std::string(fallback);
      if (target_epoch_s == now_epoch_s) return "now";
      const char sign = target_epoch_s > now_epoch_s ? '+' : '-';
      return std::string(1u, sign) + format_compact_duration(abs_diff_i64(target_epoch_s, now_epoch_s));
    }

    case NVE_DATE_TEXT_MODE_TIME: {
      if (target_epoch_s == 0 && !fallback.empty()) return std::string(fallback);
      const UtcDateTime dt = utc_components(target_epoch_s);
      char buf[16];
      std::snprintf(buf, sizeof(buf), "%02u:%02u", dt.hour, dt.minute);
      return std::string(buf);
    }

    case NVE_DATE_TEXT_MODE_DATE: {
      if (target_epoch_s == 0 && !fallback.empty()) return std::string(fallback);
      const UtcDateTime dt = utc_components(target_epoch_s);
      char buf[32];
      if (dt.year < 0) {
        const uint64_t y_abs = uint64_t{0} - static_cast<uint64_t>(dt.year);
        std::snprintf(buf, sizeof(buf), "-%04llu-%02u-%02u",
                      static_cast<unsigned long long>(y_abs), dt.month, dt.day);
      } else {
        std::snprintf(buf, sizeof(buf), "%04llu-%02u-%02u",
                      static_cast<unsigned long long>(dt.year), dt.month, dt.day);
      }
      return std::string(buf);
    }

    default:
      return fallback.empty() ? std::string("0:00") : std::string(fallback);
  }
}

bool render_date_text_to_cgcontext(CGContextRef ctx, CGRect bounds, std::string_view text, float font_size,
                                   uint16_t font_weight, uint32_t text_align, uint32_t color_rgba,
                                   CGFloat corner_radius) noexcept {
  (void)font_weight;
  if (ctx == nullptr || text.empty()) return false;
  const CGFloat w = bounds.size.width;
  const CGFloat h = bounds.size.height;
  if (!std::isfinite(w) || !std::isfinite(h) || w <= 0.0 || h <= 0.0) return false;

  const CGFloat fs = (std::isfinite(font_size) && font_size > 0.0f)
                         ? static_cast<CGFloat>(font_size)
                         : std::clamp(h * 0.65, 10.0, 28.0);

  CFStringRef str = CFStringCreateWithBytes(
      kCFAllocatorDefault, reinterpret_cast<const UInt8 *>(text.data()),
      static_cast<CFIndex>(text.size()), kCFStringEncodingUTF8, false);
  if (str == nullptr) return false;
  CTFontRef font = CTFontCreateUIFontForLanguage(kCTFontUIFontSystem, fs, nullptr);
  CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  const CGFloat comps[4] = {
      static_cast<CGFloat>(color_rgba & 0xFFu) / 255.0,
      static_cast<CGFloat>((color_rgba >> 8u) & 0xFFu) / 255.0,
      static_cast<CGFloat>((color_rgba >> 16u) & 0xFFu) / 255.0,
      static_cast<CGFloat>((color_rgba >> 24u) & 0xFFu) / 255.0,
  };
  CGColorRef color = cs != nullptr ? CGColorCreate(cs, comps) : nullptr;
  const void *keys[2] = {kCTFontAttributeName, kCTForegroundColorAttributeName};
  const void *vals[2] = {font, color};
  CFDictionaryRef attrs = CFDictionaryCreate(
      kCFAllocatorDefault, keys, vals, 2, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
  CFAttributedStringRef attr_str = attrs != nullptr ? CFAttributedStringCreate(kCFAllocatorDefault, str, attrs) : nullptr;
  CTLineRef line = attr_str != nullptr ? CTLineCreateWithAttributedString(attr_str) : nullptr;

  bool drew = false;
  if (line != nullptr) {
    CGFloat ascent = 0.0, descent = 0.0, leading = 0.0;
    const CGFloat tw = static_cast<CGFloat>(CTLineGetTypographicBounds(line, &ascent, &descent, &leading));
    CGFloat dx = 0.0;
    if (text_align == NVE_TEXT_ALIGN_CENTER) {
      dx = std::fmax(0.0, (w - tw) * 0.5);
    } else if (text_align == NVE_TEXT_ALIGN_RIGHT || text_align == NVE_TEXT_ALIGN_END) {
      dx = std::fmax(0.0, w - tw);
    }
    const CGFloat baseline_y = bounds.origin.y + (h + ascent - descent) * 0.5;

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
    } else {
      CGContextClipToRect(ctx, bounds);
    }
    CGContextTranslateCTM(ctx, bounds.origin.x + dx, baseline_y);
    CGContextScaleCTM(ctx, 1.0, -1.0);
    CGContextSetTextMatrix(ctx, CGAffineTransformIdentity);
    CGContextSetTextPosition(ctx, 0.0, 0.0);
    CTLineDraw(line, ctx);
    CGContextRestoreGState(ctx);
    drew = true;
    CFRelease(line);
  }

  if (attr_str != nullptr) CFRelease(attr_str);
  if (attrs != nullptr) CFRelease(attrs);
  if (color != nullptr) CGColorRelease(color);
  if (cs != nullptr) CGColorSpaceRelease(cs);
  if (font != nullptr) CFRelease(font);
  CFRelease(str);
  return drew;
}

std::shared_ptr<nve::apple::PaintComponent> make_date_text_paint_component(std::optional<int64_t> fixed_now_s) {
  return std::make_shared<DateTextPaintComponent>(fixed_now_s);
}

}  // namespace nve::date_text::apple
