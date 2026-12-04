#import "NveAppleGaugePlugin.h"

#import <CoreText/CoreText.h>
#include <nve/gauge/nve_gauge_tables.generated.h>
#include <nve/host/bound_table.hpp>

#include <algorithm>
#include <cmath>
#include <cstring>
#include <optional>
#include <string>
#include <unordered_map>

namespace nve::gauge::apple {

namespace {

inline CGColorSpaceRef srgb_space() noexcept {
  static CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  return cs;
}

inline void set_rgba(CGContextRef ctx, uint32_t rgba, bool stroke) noexcept {
  const CGFloat r = static_cast<CGFloat>(rgba & 0xFFu) / 255.0;
  const CGFloat g = static_cast<CGFloat>((rgba >> 8u) & 0xFFu) / 255.0;
  const CGFloat b = static_cast<CGFloat>((rgba >> 16u) & 0xFFu) / 255.0;
  const CGFloat a = static_cast<CGFloat>((rgba >> 24u) & 0xFFu) / 255.0;
  if (stroke) CGContextSetRGBStrokeColor(ctx, r, g, b, a);
  else CGContextSetRGBFillColor(ctx, r, g, b, a);
}

struct CachedGaugeLine {
  std::string text;
  CGFloat font_size = 0.0;
  uint32_t rgba = 0u;
  CTLineRef line = nullptr;
  CGFloat width = 0.0, ascent = 0.0, descent = 0.0;

  CachedGaugeLine() = default;
  ~CachedGaugeLine() { reset(); }
  CachedGaugeLine(const CachedGaugeLine &) = delete;
  CachedGaugeLine &operator=(const CachedGaugeLine &) = delete;
  CachedGaugeLine(CachedGaugeLine &&o) noexcept
      : text(std::move(o.text)), font_size(o.font_size), rgba(o.rgba), line(o.line),
        width(o.width), ascent(o.ascent), descent(o.descent) { o.line = nullptr; }
  CachedGaugeLine &operator=(CachedGaugeLine &&o) noexcept {
    if (this != &o) {
      reset();
      text = std::move(o.text); font_size = o.font_size; rgba = o.rgba;
      line = o.line; width = o.width; ascent = o.ascent; descent = o.descent;
      o.line = nullptr;
    }
    return *this;
  }

  void reset() noexcept {
    if (line != nullptr) { CFRelease(line); line = nullptr; }
    text.clear(); font_size = 0.0; rgba = 0u; width = ascent = descent = 0.0;
  }

  bool ensure(std::string_view sv, CGFloat fs, uint32_t color_rgba) noexcept {
    if (sv.empty()) { reset(); return false; }
    if (line != nullptr && font_size == fs && rgba == color_rgba && text == sv) return true;
    reset();
    CFStringRef str = CFStringCreateWithBytes(
        kCFAllocatorDefault, reinterpret_cast<const UInt8 *>(sv.data()),
        static_cast<CFIndex>(sv.size()), kCFStringEncodingUTF8, false);
    if (str == nullptr) return false;
    CTFontRef font = CTFontCreateUIFontForLanguage(kCTFontUIFontSystem, fs, nullptr);
    CGColorSpaceRef cs = srgb_space();
    const CGFloat comps[4] = {
        static_cast<CGFloat>(color_rgba & 0xFFu) / 255.0,
        static_cast<CGFloat>((color_rgba >> 8u) & 0xFFu) / 255.0,
        static_cast<CGFloat>((color_rgba >> 16u) & 0xFFu) / 255.0,
        static_cast<CGFloat>((color_rgba >> 24u) & 0xFFu) / 255.0,
    };
    CGColorRef color = cs != nullptr ? CGColorCreate(cs, comps) : nullptr;
    CFDictionaryRef attrs = nullptr;
    if (font != nullptr && color != nullptr) {
      const void *keys[2] = {kCTFontAttributeName, kCTForegroundColorAttributeName};
      const void *vals[2] = {font, color};
      attrs = CFDictionaryCreate(
          kCFAllocatorDefault, keys, vals, 2, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    }
    CFAttributedStringRef attr_str = attrs != nullptr ? CFAttributedStringCreate(kCFAllocatorDefault, str, attrs) : nullptr;
    CTLineRef created = attr_str != nullptr ? CTLineCreateWithAttributedString(attr_str) : nullptr;
    if (attr_str != nullptr) CFRelease(attr_str);
    if (attrs != nullptr) CFRelease(attrs);
    if (color != nullptr) CGColorRelease(color);
    if (font != nullptr) CFRelease(font);
    CFRelease(str);
    if (created == nullptr) return false;
    CGFloat leading = 0.0;
    width = static_cast<CGFloat>(CTLineGetTypographicBounds(created, &ascent, &descent, &leading));
    line = created;
    try { text.assign(sv); } catch (...) { reset(); return false; }
    font_size = fs;
    rgba = color_rgba;
    return true;
  }

  void draw_centered(CGContextRef ctx, CGPoint center) const noexcept {
    if (line == nullptr) return;
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, center.x - width * 0.5, center.y + (ascent - descent) * 0.5);
    CGContextScaleCTM(ctx, 1.0, -1.0);
    CGContextSetTextMatrix(ctx, CGAffineTransformIdentity);
    CGContextSetTextPosition(ctx, 0.0, 0.0);
    CTLineDraw(line, ctx);
    CGContextRestoreGState(ctx);
  }
};

bool render_gauge_impl(CGContextRef ctx, CGRect bounds, float value, float min_v, float max_v,
                       uint32_t style, std::string_view value_text, std::optional<uint32_t> tint,
                       uint32_t inherited_text_rgba, CGFloat corner_radius, CachedGaugeLine *cache) noexcept {
  if (ctx == nullptr) return false;
  const CGFloat w = bounds.size.width;
  const CGFloat h = bounds.size.height;
  if (!std::isfinite(w) || !std::isfinite(h) || w <= 0.0 || h <= 0.0) return false;

  const double frac = normalize_gauge(value, min_v, max_v);
  const uint32_t fg = tint.value_or(inherited_text_rgba);
  const uint32_t track = (fg & 0x00FFFFFFu) | (std::max<uint32_t>((((fg >> 24u) & 0xFFu) * 51u + 127u) / 255u, 24u) << 24u);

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

  const bool is_circular = (style == NVE_GAUGE_STYLE_CIRCULAR || style == NVE_GAUGE_STYLE_CIRCULAR_CAPACITY);
  if (is_circular) {
    const CGFloat diameter = std::fmin(w, h);
    const CGFloat stroke_w = std::fmin(std::clamp(diameter * 0.14, 2.0, 12.0), diameter * 0.45);
    const CGFloat radius = (diameter - stroke_w) * 0.5;
    if (radius <= 0.0) {
      CGContextRestoreGState(ctx);
      return false;
    }
    const CGFloat cx = bounds.origin.x + w * 0.5;
    const CGFloat cy = bounds.origin.y + h * 0.5;
    CGContextSetLineWidth(ctx, stroke_w);
    CGContextSetLineCap(ctx, kCGLineCapRound);

    set_rgba(ctx, track, true);
    CGContextAddArc(ctx, cx, cy, radius, 0.0, 2.0 * M_PI, 0);
    CGContextStrokePath(ctx);

    if (frac > 0.0) {
      set_rgba(ctx, fg, true);
      const CGFloat start = -M_PI * 0.5;
      const CGFloat end = start + static_cast<CGFloat>(frac) * 2.0 * M_PI;
      // In a flipped (top-left origin, Y-down) CGContext, clockwise=0 sweeps visually clockwise (12->3->6->9).
      CGContextAddArc(ctx, cx, cy, radius, start, end, 0);
      CGContextStrokePath(ctx);
    }

    if (!value_text.empty()) {
      const CGFloat font_size = std::clamp(diameter * 0.25, 8.0, 28.0);
      if (cache != nullptr) {
        if (cache->ensure(value_text, font_size, inherited_text_rgba)) cache->draw_centered(ctx, CGPointMake(cx, cy));
      } else {
        CachedGaugeLine temp;
        if (temp.ensure(value_text, font_size, inherited_text_rgba)) temp.draw_centered(ctx, CGPointMake(cx, cy));
      }
    }
  } else {
    const CGFloat bar_h = h <= 12.0 ? h : 8.0;
    const CGFloat y = bounds.origin.y + (h - bar_h) * 0.5;
    const CGFloat r = std::fmin(bar_h * 0.5, w * 0.5);
    const CGRect track_rect = CGRectMake(bounds.origin.x, y, w, bar_h);
    CGPathRef track_path = CGPathCreateWithRoundedRect(track_rect, r, r, nullptr);
    if (track_path != nullptr) {
      set_rgba(ctx, track, false);
      CGContextAddPath(ctx, track_path);
      CGContextFillPath(ctx);

      if (frac > 0.0) {
        const CGFloat fill_w = w * static_cast<CGFloat>(frac);
        if (fill_w > 0.0) {
          CGContextSaveGState(ctx);
          CGContextAddPath(ctx, track_path);
          CGContextClip(ctx);
          const CGFloat fill_r = std::fmin(r, fill_w * 0.5);
          CGPathRef fill_path = CGPathCreateWithRoundedRect(CGRectMake(bounds.origin.x, y, fill_w, bar_h), fill_r, fill_r, nullptr);
          if (fill_path != nullptr) {
            set_rgba(ctx, fg, false);
            CGContextAddPath(ctx, fill_path);
            CGContextFillPath(ctx);
            CGPathRelease(fill_path);
          }
          CGContextRestoreGState(ctx);
        }
      }
      CGPathRelease(track_path);
    }
  }

  CGContextRestoreGState(ctx);
  return true;
}

struct GaugeNodeState {
  float value = 0.0f;
  float min_v = 0.0f;
  float max_v = 1.0f;
  uint32_t style = NVE_GAUGE_STYLE_CIRCULAR;
  std::string value_text;
  std::optional<uint32_t> tint;
  uint32_t inherited_text_rgba = 0xFF000000u;
  mutable CachedGaugeLine cached_line;

  bool same_props(const GaugeNodeState &o) const noexcept {
    return std::memcmp(&value, &o.value, sizeof(float)) == 0 &&
           std::memcmp(&min_v, &o.min_v, sizeof(float)) == 0 &&
           std::memcmp(&max_v, &o.max_v, sizeof(float)) == 0 &&
           style == o.style && value_text == o.value_text && tint == o.tint &&
           inherited_text_rgba == o.inherited_text_rgba;
  }
};

class GaugePaintComponent final : public nve::apple::PaintComponent {
 public:
  uint64_t table_key() const noexcept override { return NVE_TABLE_GAUGE_KEY; }
  bool watches_typography() const noexcept override { return true; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_GAUGE_DESC);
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
      GaugeNodeState next{};
      next.value = row.f32(NVE_TABLE_GAUGE_VALUE);
      next.min_v = row.f32(NVE_TABLE_GAUGE_MIN);
      next.max_v = row.f32(NVE_TABLE_GAUGE_MAX);
      next.style = row.bits(NVE_TABLE_GAUGE_STYLE);
      next.value_text = std::string(row.str(NVE_TABLE_GAUGE_VALUE_TEXT, scene));
      if (const auto c = row.opt_color(NVE_TABLE_GAUGE_TINT)) next.tint = c->packed;
      next.inherited_text_rgba = nve::host::resolve_inherited_text_color(scene, tables, idx);

      auto it = nodes_.find(nid);
      if (it == nodes_.end()) {
        nodes_.emplace(nid, std::move(next));
        if (invalidate_node) invalidate_node(nid);
      } else if (!it->second.same_props(next)) {
        it->second.value = next.value;
        it->second.min_v = next.min_v;
        it->second.max_v = next.max_v;
        it->second.style = next.style;
        it->second.value_text = std::move(next.value_text);
        it->second.tint = next.tint;
        it->second.inherited_text_rgba = next.inherited_text_rgba;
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
    (void)render_gauge_impl(
        paint.ctx, paint.bounds, st.value, st.min_v, st.max_v, st.style,
        st.value_text, st.tint, st.inherited_text_rgba, paint.corner_radius, &st.cached_line);
  }

  void clear() noexcept override { nodes_.clear(); }

  bool has_payload(uint32_t node_id) const noexcept override {
    return nodes_.find(node_id) != nodes_.end();
  }

  size_t payload_byte_length(uint32_t node_id) const noexcept override {
    return has_payload(node_id) ? sizeof(GaugeNodeState) : 0u;
  }

 private:
  nve::host::BoundTable table_;
  std::unordered_map<uint32_t, GaugeNodeState> nodes_;
};

}  // namespace

double normalize_gauge(float value, float min_v, float max_v) noexcept {
  if (!std::isfinite(value) || !std::isfinite(min_v) || !std::isfinite(max_v) || max_v <= min_v) {
    return 0.0;
  }
  const double span = static_cast<double>(max_v) - static_cast<double>(min_v);
  if (!std::isfinite(span) || span <= 0.0) return 0.0;
  const double ratio = (static_cast<double>(value) - static_cast<double>(min_v)) / span;
  const double clamped = std::clamp(ratio, 0.0, 1.0);
  return clamped == 0.0 ? 0.0 : clamped;
}

bool render_gauge_to_cgcontext(CGContextRef ctx, CGRect bounds, float value, float min_v, float max_v,
                               uint32_t style, std::string_view value_text, std::optional<uint32_t> tint,
                               uint32_t inherited_text_rgba, CGFloat corner_radius) noexcept {
  return render_gauge_impl(ctx, bounds, value, min_v, max_v, style, value_text, tint,
                           inherited_text_rgba, corner_radius, nullptr);
}

std::shared_ptr<nve::apple::PaintComponent> make_gauge_paint_component() {
  return std::make_shared<GaugePaintComponent>();
}

}  // namespace nve::gauge::apple
