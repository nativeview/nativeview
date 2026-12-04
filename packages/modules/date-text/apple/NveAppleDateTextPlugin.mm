#import "NveAppleDateTextPlugin.h"

#import <CoreText/CoreText.h>
#include <nve/date_text/nve_date_text_tables.generated.h>
#include <nve/host/bound_table.hpp>

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <ctime>
#include <memory>
#include <optional>
#include <string>
#include <unordered_map>
#include <unordered_set>

namespace nve::date_text::apple {

namespace {

inline CGColorSpaceRef srgb_space() noexcept {
  static CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  return cs;
}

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
  if (rem < 0) { rem += 86400; --days; }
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

std::string_view format_hms_into(uint64_t total_secs, char *buf, size_t cap) noexcept {
  const uint64_t hours = total_secs / 3600u;
  const uint32_t mins = static_cast<uint32_t>((total_secs % 3600u) / 60u);
  const uint32_t secs = static_cast<uint32_t>(total_secs % 60u);
  const int n = hours > 0u
                    ? std::snprintf(buf, cap, "%llu:%02u:%02u", static_cast<unsigned long long>(hours), mins, secs)
                    : std::snprintf(buf, cap, "%u:%02u", mins, secs);
  return n > 0 ? std::string_view(buf, std::min(static_cast<size_t>(n), cap - 1u)) : std::string_view();
}

std::string_view format_compact_into(uint64_t total_secs, char *buf, size_t cap, char sign = '\0') noexcept {
  size_t off = 0u;
  if (sign != '\0' && cap > 1u) { buf[0] = sign; off = 1u; }
  char *p = buf + off;
  const size_t rem = cap - off;
  int n = 0;
  if (total_secs == 0u) {
    n = std::snprintf(p, rem, "0s");
  } else if (total_secs < 60u) {
    n = std::snprintf(p, rem, "%llus", static_cast<unsigned long long>(total_secs));
  } else if (total_secs < 3600u) {
    const uint64_t m = total_secs / 60u, s = total_secs % 60u;
    n = s == 0u ? std::snprintf(p, rem, "%llum", static_cast<unsigned long long>(m))
                : std::snprintf(p, rem, "%llum %llus", static_cast<unsigned long long>(m), static_cast<unsigned long long>(s));
  } else if (total_secs < 86400u) {
    const uint64_t h = total_secs / 3600u, m = (total_secs % 3600u) / 60u;
    n = m == 0u ? std::snprintf(p, rem, "%lluh", static_cast<unsigned long long>(h))
                : std::snprintf(p, rem, "%lluh %llum", static_cast<unsigned long long>(h), static_cast<unsigned long long>(m));
  } else {
    const uint64_t d = total_secs / 86400u, h = (total_secs % 86400u) / 3600u;
    n = h == 0u ? std::snprintf(p, rem, "%llud", static_cast<unsigned long long>(d))
                : std::snprintf(p, rem, "%llud %lluh", static_cast<unsigned long long>(d), static_cast<unsigned long long>(h));
  }
  const size_t written = n > 0 ? std::min(static_cast<size_t>(n), rem - 1u) : 0u;
  return std::string_view(buf, off + written);
}

std::string_view format_date_text_into(int64_t start_epoch_s, int64_t target_epoch_s, uint32_t mode,
                                       std::string_view fallback, int64_t now_epoch_s, char *buf, size_t cap) noexcept {
  switch (mode) {
    case NVE_DATE_TEXT_MODE_TIMER:
      if (target_epoch_s != 0) return format_hms_into(abs_diff_i64(target_epoch_s, now_epoch_s), buf, cap);
      if (start_epoch_s != 0) {
        return format_hms_into(now_epoch_s > start_epoch_s ? abs_diff_i64(now_epoch_s, start_epoch_s) : 0u, buf, cap);
      }
      return fallback.empty() ? std::string_view("0:00") : fallback;

    case NVE_DATE_TEXT_MODE_BOUNDED_COUNTDOWN: {
      if (target_epoch_s == 0 && start_epoch_s == 0) return fallback.empty() ? std::string_view("0:00") : fallback;
      const int64_t eff_now = (start_epoch_s != 0 && now_epoch_s < start_epoch_s) ? start_epoch_s : now_epoch_s;
      return format_hms_into(target_epoch_s > eff_now ? abs_diff_i64(target_epoch_s, eff_now) : 0u, buf, cap);
    }

    case NVE_DATE_TEXT_MODE_RELATIVE:
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      return format_compact_into(abs_diff_i64(target_epoch_s, now_epoch_s), buf, cap);

    case NVE_DATE_TEXT_MODE_OFFSET: {
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      if (target_epoch_s == now_epoch_s) return std::string_view("now");
      const char sign = target_epoch_s > now_epoch_s ? '+' : '-';
      return format_compact_into(abs_diff_i64(target_epoch_s, now_epoch_s), buf, cap, sign);
    }

    case NVE_DATE_TEXT_MODE_TIME: {
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      const UtcDateTime dt = utc_components(target_epoch_s);
      const int n = std::snprintf(buf, cap, "%02u:%02u", dt.hour, dt.minute);
      return n > 0 ? std::string_view(buf, std::min(static_cast<size_t>(n), cap - 1u)) : std::string_view();
    }

    case NVE_DATE_TEXT_MODE_DATE: {
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      const UtcDateTime dt = utc_components(target_epoch_s);
      int n = 0;
      if (dt.year < 0) {
        const uint64_t y_abs = uint64_t{0} - static_cast<uint64_t>(dt.year);
        n = std::snprintf(buf, cap, "-%04llu-%02u-%02u", static_cast<unsigned long long>(y_abs), dt.month, dt.day);
      } else {
        n = std::snprintf(buf, cap, "%04llu-%02u-%02u", static_cast<unsigned long long>(dt.year), dt.month, dt.day);
      }
      return n > 0 ? std::string_view(buf, std::min(static_cast<size_t>(n), cap - 1u)) : std::string_view();
    }

    default:
      return fallback.empty() ? std::string_view("0:00") : fallback;
  }
}

CTFontRef create_monospaced_digit_font(CGFloat fs, uint16_t weight, bool italic) noexcept {
  @autoreleasepool {
#if TARGET_OS_OSX
    NSFontWeight w = NSFontWeightRegular;
    if (weight < 150u) w = NSFontWeightUltraLight;
    else if (weight < 250u) w = NSFontWeightThin;
    else if (weight < 350u) w = NSFontWeightLight;
    else if (weight < 450u) w = NSFontWeightRegular;
    else if (weight < 550u) w = NSFontWeightMedium;
    else if (weight < 650u) w = NSFontWeightSemibold;
    else if (weight < 750u) w = NSFontWeightBold;
    else if (weight < 850u) w = NSFontWeightHeavy;
    else w = NSFontWeightBlack;
    NSFont *font = [NSFont monospacedDigitSystemFontOfSize:fs weight:w];
    if (italic && font != nil) {
      NSFontDescriptor *desc = [font.fontDescriptor
          fontDescriptorWithSymbolicTraits:font.fontDescriptor.symbolicTraits | NSFontDescriptorTraitItalic];
      NSFont *oblique = desc != nil ? [NSFont fontWithDescriptor:desc size:fs] : nil;
      if (oblique != nil) font = oblique;
    }
    if (font != nil) return static_cast<CTFontRef>(CFRetain((__bridge CTFontRef)font));
#else
    UIFontWeight w = UIFontWeightRegular;
    if (weight < 150u) w = UIFontWeightUltraLight;
    else if (weight < 250u) w = UIFontWeightThin;
    else if (weight < 350u) w = UIFontWeightLight;
    else if (weight < 450u) w = UIFontWeightRegular;
    else if (weight < 550u) w = UIFontWeightMedium;
    else if (weight < 650u) w = UIFontWeightSemibold;
    else if (weight < 750u) w = UIFontWeightBold;
    else if (weight < 850u) w = UIFontWeightHeavy;
    else w = UIFontWeightBlack;
    UIFont *font = [UIFont monospacedDigitSystemFontOfSize:fs weight:w];
    if (italic && font != nil) {
      UIFontDescriptor *desc = [font.fontDescriptor
          fontDescriptorWithSymbolicTraits:font.fontDescriptor.symbolicTraits | UIFontDescriptorTraitItalic];
      UIFont *oblique = desc != nil ? [UIFont fontWithDescriptor:desc size:fs] : nil;
      if (oblique != nil) font = oblique;
    }
    if (font != nil) return static_cast<CTFontRef>(CFRetain((__bridge CTFontRef)font));
#endif
    return CTFontCreateUIFontForLanguage(kCTFontUIFontSystem, fs, nullptr);
  }
}

struct CachedDateLine {
  std::string text;
  CGFloat font_size = 0.0;
  uint16_t font_weight = 400u;
  bool italic = false;
  uint32_t color_rgba = 0u;
  CTLineRef line = nullptr;
  CGFloat width = 0.0, ascent = 0.0, descent = 0.0;

  CachedDateLine() = default;
  ~CachedDateLine() { reset(); }
  CachedDateLine(const CachedDateLine &) = delete;
  CachedDateLine &operator=(const CachedDateLine &) = delete;
  CachedDateLine(CachedDateLine &&o) noexcept
      : text(std::move(o.text)), font_size(o.font_size), font_weight(o.font_weight), italic(o.italic),
        color_rgba(o.color_rgba), line(o.line), width(o.width), ascent(o.ascent), descent(o.descent) {
    o.line = nullptr;
  }
  CachedDateLine &operator=(CachedDateLine &&o) noexcept {
    if (this != &o) {
      reset();
      text = std::move(o.text); font_size = o.font_size; font_weight = o.font_weight; italic = o.italic;
      color_rgba = o.color_rgba; line = o.line; width = o.width; ascent = o.ascent; descent = o.descent;
      o.line = nullptr;
    }
    return *this;
  }

  void reset() noexcept {
    if (line != nullptr) { CFRelease(line); line = nullptr; }
    text.clear(); font_size = 0.0; font_weight = 400u; italic = false; color_rgba = 0u;
    width = ascent = descent = 0.0;
  }

  bool ensure(std::string_view sv, CGFloat fs, uint16_t weight, bool it, uint32_t rgba) noexcept {
    if (sv.empty()) { reset(); return false; }
    if (line != nullptr && font_size == fs && font_weight == weight && italic == it &&
        color_rgba == rgba && text == sv) {
      return true;
    }
    reset();
    CFStringRef str = CFStringCreateWithBytes(
        kCFAllocatorDefault, reinterpret_cast<const UInt8 *>(sv.data()),
        static_cast<CFIndex>(sv.size()), kCFStringEncodingUTF8, false);
    if (str == nullptr) return false;
    CTFontRef font = create_monospaced_digit_font(fs, weight, it);
    CGColorSpaceRef cs = srgb_space();
    const CGFloat comps[4] = {
        static_cast<CGFloat>(rgba & 0xFFu) / 255.0,
        static_cast<CGFloat>((rgba >> 8u) & 0xFFu) / 255.0,
        static_cast<CGFloat>((rgba >> 16u) & 0xFFu) / 255.0,
        static_cast<CGFloat>((rgba >> 24u) & 0xFFu) / 255.0,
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
    font_weight = weight;
    italic = it;
    color_rgba = rgba;
    return true;
  }

  void draw(CGContextRef ctx, CGRect bounds, uint32_t text_align, CGFloat corner_radius) const noexcept {
    if (line == nullptr) return;
    const CGFloat w = bounds.size.width, h = bounds.size.height;
    CGFloat dx = 0.0;
    if (text_align == NVE_TEXT_ALIGN_CENTER) dx = std::fmax(0.0, (w - width) * 0.5);
    else if (text_align == NVE_TEXT_ALIGN_RIGHT || text_align == NVE_TEXT_ALIGN_END) dx = std::fmax(0.0, w - width);
    const CGFloat baseline_y = bounds.origin.y + (h + ascent - descent) * 0.5;

    CGContextSaveGState(ctx);
    if (std::isfinite(corner_radius) && corner_radius > 0.0) {
      const CGFloat cr = std::fmin(corner_radius, std::fmin(w * 0.5, h * 0.5));
      if (cr > 0.0) {
        CGPathRef clip = CGPathCreateWithRoundedRect(bounds, cr, cr, nullptr);
        if (clip != nullptr) { CGContextAddPath(ctx, clip); CGContextClip(ctx); CGPathRelease(clip); }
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
  }
};

struct DateTextNodeState {
  int64_t start_epoch_s = 0;
  int64_t target_epoch_s = 0;
  uint32_t mode = NVE_DATE_TEXT_MODE_TIMER;
  std::string fallback;
  float font_size = 16.0f;
  uint16_t font_weight = 400u;
  bool italic = false;
  uint32_t text_align = NVE_TEXT_ALIGN_START;
  uint32_t color_rgba = 0xFF000000u;
  mutable CachedDateLine cached_line;

  [[nodiscard]] bool is_time_varying() const noexcept {
    switch (mode) {
      case NVE_DATE_TEXT_MODE_TIMER:
      case NVE_DATE_TEXT_MODE_BOUNDED_COUNTDOWN:
        return target_epoch_s != 0 || start_epoch_s != 0;
      case NVE_DATE_TEXT_MODE_RELATIVE:
      case NVE_DATE_TEXT_MODE_OFFSET:
        return target_epoch_s != 0 || fallback.empty();
      default:
        return false;
    }
  }

  bool same_props(const DateTextNodeState &o) const noexcept {
    return start_epoch_s == o.start_epoch_s && target_epoch_s == o.target_epoch_s &&
           mode == o.mode && fallback == o.fallback &&
           std::memcmp(&font_size, &o.font_size, sizeof(float)) == 0 &&
           font_weight == o.font_weight && italic == o.italic &&
           text_align == o.text_align && color_rgba == o.color_rgba;
  }
};

class DateTextPaintComponent final : public nve::apple::PaintComponent {
 public:
  explicit DateTextPaintComponent(std::optional<int64_t> fixed_now_s) noexcept : fixed_now_s_(fixed_now_s) {}
  ~DateTextPaintComponent() override {
    *alive_ = false;
    cancel_timer();
  }

  uint64_t table_key() const noexcept override { return NVE_TABLE_DATE_TEXT_KEY; }
  bool watches_typography() const noexcept override { return true; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_DATE_TEXT_DESC);
  }

  void prune_inactive(const nve::host::SceneReader &scene) noexcept override {
    nve::host::prune_inactive_primary_nodes(scene, table_, nodes_);
    std::erase_if(live_nodes_, [&](uint32_t nid) { return nodes_.find(nid) == nodes_.end(); });
    update_timer();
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
    if (invalidate_node != nil) invalidate_node_ = [invalidate_node copy];
    const uint8_t my_slot = static_cast<uint8_t>(table.slot());
    if (full) prune_inactive(scene);
    for (const uint32_t nid : detached_owners) {
      nodes_.erase(nid);
      live_nodes_.erase(nid);
    }

    auto sync_node = [&](uint32_t nid, bool) {
      const uint32_t idx = nve::host::node_index(nid);
      const NveNodeRow *node_row = scene.row(idx);
      if (node_row == nullptr || node_row->primary_slot != my_slot || !table_.has(idx)) {
        live_nodes_.erase(nid);
        if (nodes_.erase(nid) > 0u && invalidate_node) invalidate_node(nid);
        return;
      }
      const nve::host::RowRef row = table_.at(idx);
      const nve::host::TextStyle style = nve::host::resolve_inherited_text_style(scene, tables, idx);
      DateTextNodeState next{};
      next.start_epoch_s = row.i64(NVE_TABLE_DATE_TEXT_START_EPOCH_S);
      next.target_epoch_s = row.i64(NVE_TABLE_DATE_TEXT_TARGET_EPOCH_S);
      next.mode = row.bits(NVE_TABLE_DATE_TEXT_MODE);
      next.fallback = std::string(row.str(NVE_TABLE_DATE_TEXT_FALLBACK, scene));
      next.font_size = style.font_size;
      next.font_weight = style.font_weight;
      next.italic = style.font_style != NVE_FONT_STYLE_NORMAL;
      next.text_align = style.text_align;
      next.color_rgba = style.color;

      if (next.is_time_varying()) live_nodes_.insert(nid);
      else live_nodes_.erase(nid);

      auto it = nodes_.find(nid);
      if (it == nodes_.end()) {
        nodes_.emplace(nid, std::move(next));
        if (invalidate_node) invalidate_node(nid);
      } else if (!it->second.same_props(next)) {
        it->second.start_epoch_s = next.start_epoch_s;
        it->second.target_epoch_s = next.target_epoch_s;
        it->second.mode = next.mode;
        it->second.fallback = std::move(next.fallback);
        it->second.font_size = next.font_size;
        it->second.font_weight = next.font_weight;
        it->second.italic = next.italic;
        it->second.text_align = next.text_align;
        it->second.color_rgba = next.color_rgba;
        if (invalidate_node) invalidate_node(nid);
      }
    };

    nve::apple::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_node);
    update_timer();
  }

  void paint(const nve::apple::PaintContext &paint) const noexcept override {
    if (paint.phase != nve::apple::PaintPhase::BeforeBorders || paint.ctx == nullptr) return;
    const CGFloat w = paint.bounds.size.width, h = paint.bounds.size.height;
    if (!std::isfinite(w) || !std::isfinite(h) || w <= 0.0 || h <= 0.0) return;
    const auto it = nodes_.find(paint.node_id);
    if (it == nodes_.end()) return;
    const auto &st = it->second;
    const int64_t now_s = fixed_now_s_.value_or(static_cast<int64_t>(std::time(nullptr)));
    char stack_buf[64];
    const std::string_view text =
        format_date_text_into(st.start_epoch_s, st.target_epoch_s, st.mode, st.fallback, now_s, stack_buf, sizeof(stack_buf));
    if (text.empty()) return;
    const CGFloat fs = (std::isfinite(st.font_size) && st.font_size > 0.0f) ? static_cast<CGFloat>(st.font_size) : 16.0;
    if (st.cached_line.ensure(text, fs, st.font_weight, st.italic, st.color_rgba)) {
      st.cached_line.draw(paint.ctx, paint.bounds, st.text_align, paint.corner_radius);
    }
  }

  void clear() noexcept override {
    nodes_.clear();
    live_nodes_.clear();
    cancel_timer();
  }

  bool has_payload(uint32_t node_id) const noexcept override {
    return nodes_.find(node_id) != nodes_.end();
  }

  size_t payload_byte_length(uint32_t node_id) const noexcept override {
    return has_payload(node_id) ? sizeof(DateTextNodeState) : 0u;
  }

 private:
  void cancel_timer() noexcept {
    if (timer_ != nil) {
      dispatch_source_cancel(timer_);
      timer_ = nil;
    }
  }

  void update_timer() noexcept {
    if (fixed_now_s_.has_value() || live_nodes_.empty() || invalidate_node_ == nil) {
      cancel_timer();
      return;
    }
    if (timer_ != nil) return;
    timer_ = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, dispatch_get_main_queue());
    if (timer_ == nil) return;
    dispatch_source_set_timer(timer_, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC), NSEC_PER_SEC, 50u * NSEC_PER_MSEC);
    std::shared_ptr<bool> alive = alive_;
    DateTextPaintComponent *self = this;
    dispatch_source_set_event_handler(timer_, ^{
      if (!*alive) return;
      self->on_timer_tick();
    });
    dispatch_resume(timer_);
  }

  void on_timer_tick() noexcept {
    if (live_nodes_.empty() || invalidate_node_ == nil) {
      cancel_timer();
      return;
    }
    NveAppleInvalidateNode cb = invalidate_node_;
    for (const uint32_t nid : live_nodes_) cb(nid);
  }

  std::optional<int64_t> fixed_now_s_;
  nve::host::BoundTable table_;
  std::unordered_map<uint32_t, DateTextNodeState> nodes_;
  std::unordered_set<uint32_t> live_nodes_;
  NveAppleInvalidateNode invalidate_node_ = nil;
  dispatch_source_t timer_ = nil;
  std::shared_ptr<bool> alive_ = std::make_shared<bool>(true);
};

}  // namespace

std::string format_date_text(int64_t start_epoch_s, int64_t target_epoch_s, uint32_t mode,
                             std::string_view fallback, int64_t now_epoch_s) {
  char buf[64];
  return std::string(format_date_text_into(start_epoch_s, target_epoch_s, mode, fallback, now_epoch_s, buf, sizeof(buf)));
}

bool render_date_text_to_cgcontext(CGContextRef ctx, CGRect bounds, std::string_view text, float font_size,
                                   uint16_t font_weight, uint32_t text_align, uint32_t color_rgba,
                                   CGFloat corner_radius, bool italic) noexcept {
  if (ctx == nullptr || text.empty()) return false;
  const CGFloat w = bounds.size.width, h = bounds.size.height;
  if (!std::isfinite(w) || !std::isfinite(h) || w <= 0.0 || h <= 0.0) return false;
  const CGFloat fs = (std::isfinite(font_size) && font_size > 0.0f) ? static_cast<CGFloat>(font_size) : 16.0;
  CachedDateLine line;
  if (!line.ensure(text, fs, font_weight, italic, color_rgba)) return false;
  line.draw(ctx, bounds, text_align, corner_radius);
  return true;
}

std::shared_ptr<nve::apple::PaintComponent> make_date_text_paint_component(std::optional<int64_t> fixed_now_s) {
  return std::make_shared<DateTextPaintComponent>(fixed_now_s);
}

}  // namespace nve::date_text::apple
