#import <nv/date_text/apple/plugin.h>

#import <CoreText/CoreText.h>
#include <nv/date_text/nv_date_text_tables.generated.h>
#include <nv/host/platform/apple_cg.h>
#include <nv/host/bound_table.hpp>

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

namespace nv::date_text::apple {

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

int32_t resolve_cf_tz_offset_s(std::string_view tz_id, int64_t epoch_s) noexcept {
  if (tz_id.empty() || tz_id == "UTC" || tz_id == "Z" || tz_id == "Etc/UTC" || tz_id == "GMT") return 0;
  CFTimeZoneRef tz = nullptr;
  if (tz_id == "local" || tz_id == "system") {
    tz = CFTimeZoneCopySystem();
  } else {
    CFStringRef name = CFStringCreateWithBytes(
        kCFAllocatorDefault, reinterpret_cast<const UInt8 *>(tz_id.data()),
        static_cast<CFIndex>(tz_id.size()), kCFStringEncodingUTF8, false);
    if (name != nullptr) {
      tz = CFTimeZoneCreateWithName(kCFAllocatorDefault, name, true);
      CFRelease(name);
    }
  }
  if (tz != nullptr) {
    const CFAbsoluteTime at = static_cast<CFAbsoluteTime>(epoch_s) - kCFAbsoluteTimeIntervalSince1970;
    const int32_t off = static_cast<int32_t>(CFTimeZoneGetSecondsFromGMT(tz, at));
    CFRelease(tz);
    return off;
  }
  return 0;
}

int64_t sat_add_i64(int64_t a, int32_t b) noexcept {
  if (b > 0 && a > INT64_MAX - b) return INT64_MAX;
  if (b < 0 && a < INT64_MIN - b) return INT64_MIN;
  return a + b;
}

std::string_view primary_lang_apple(std::string_view loc) noexcept {
  while (!loc.empty() && static_cast<unsigned char>(loc.front()) <= ' ') loc.remove_prefix(1u);
  size_t end = 0u;
  while (end < loc.size() && loc[end] != '-' && loc[end] != '_' && static_cast<unsigned char>(loc[end]) > ' ') ++end;
  return end > 0u ? loc.substr(0u, end) : std::string_view("en");
}

bool eq_ci_2(std::string_view a, const char *b) noexcept {
  const std::string_view bv(b);
  if (a.size() != bv.size()) return false;
  for (size_t i = 0u; i < a.size(); ++i) {
    unsigned char ca = static_cast<unsigned char>(a[i]);
    if (ca >= 'A' && ca <= 'Z') ca = static_cast<unsigned char>(ca + 32u);
    if (ca != static_cast<unsigned char>(bv[i])) return false;
  }
  return true;
}

std::string_view format_natural_relative_into(int64_t target_epoch_s, int64_t now_epoch_s, std::string_view time_zone,
                                              std::string_view locale, char *buf, size_t cap) noexcept {
  const uint64_t abs_s = abs_diff_i64(target_epoch_s, now_epoch_s);
  const bool future = target_epoch_s > now_epoch_s;
  const std::string_view lang = primary_lang_apple(locale);
  const bool is_de = eq_ci_2(lang, "de");
  const bool is_ar = eq_ci_2(lang, "ar");
  const bool is_he = eq_ci_2(lang, "he") || eq_ci_2(lang, "iw");
  int n = 0;
  auto fmt_unit = [&](unsigned long long c, bool is_hour) -> int {
    if (is_de) return std::snprintf(buf, cap, "%s %llu %s", future ? "in" : "vor", c, is_hour ? "Std." : "Min.");
    if (eq_ci_2(lang, "fr")) return std::snprintf(buf, cap, "%s %llu %s", future ? "dans" : "il y a", c, is_hour ? "h" : "min");
    if (eq_ci_2(lang, "es")) return std::snprintf(buf, cap, "%s %llu %s", future ? "en" : "hace", c, is_hour ? "h" : "min");
    if (eq_ci_2(lang, "ja")) return std::snprintf(buf, cap, "%llu%s%s", c, is_hour ? "時間" : "分", future ? "後" : "前");
    if (eq_ci_2(lang, "zh")) return std::snprintf(buf, cap, "%llu%s%s", c, is_hour ? "小时" : "分钟", future ? "后" : "前");
    if (eq_ci_2(lang, "ko")) return std::snprintf(buf, cap, "%llu%s %s", c, is_hour ? "시간" : "분", future ? "후" : "전");
    if (is_ar) {
      const char *p = future ? "خلال " : "منذ ";
      const unsigned long long n100 = c % 100ull;
      if (c == 1ull) return std::snprintf(buf, cap, "%s%s", p, is_hour ? "ساعة" : "دقيقة");
      if (c == 2ull) return std::snprintf(buf, cap, "%s%s", p, is_hour ? "ساعتين" : "دقيقتين");
      if (n100 >= 3ull && n100 <= 10ull) return std::snprintf(buf, cap, "%s%llu %s", p, c, is_hour ? "ساعات" : "دقائق");
      return std::snprintf(buf, cap, "%s%llu %s", p, c, is_hour ? "ساعة" : "دقيقة");
    }
    if (is_he) {
      const char *p = future ? "בעוד " : "לפני ";
      if (c == 1ull) return std::snprintf(buf, cap, "%s%s", p, is_hour ? "שעה" : "דקה");
      if (is_hour && c == 2ull) return std::snprintf(buf, cap, "%sשעתיים", p);
      return std::snprintf(buf, cap, "%s%llu %s", p, c, is_hour ? "שע׳" : "דק׳");
    }
    return future ? std::snprintf(buf, cap, "in %llu%c", c, is_hour ? 'h' : 'm')
                  : std::snprintf(buf, cap, "%llu%c ago", c, is_hour ? 'h' : 'm');
  };
  auto pick3 = [&](const char *en, const char *de, const char *fr, const char *es, const char *ja,
                   const char *zh, const char *ko, const char *ar, const char *he) -> std::string_view {
    if (is_de) return de;
    if (eq_ci_2(lang, "fr")) return fr;
    if (eq_ci_2(lang, "es")) return es;
    if (eq_ci_2(lang, "ja")) return ja;
    if (eq_ci_2(lang, "zh")) return zh;
    if (eq_ci_2(lang, "ko")) return ko;
    if (is_ar) return ar;
    if (is_he) return he;
    return en;
  };
  if (abs_s < 60u) {
    return pick3("just now", "gerade eben", "à l’instant", "ahora mismo", "たった今", "刚刚", "방금", "الآن", "ממש עכשיו");
  } else if (abs_s < 3600u) {
    n = fmt_unit(static_cast<unsigned long long>(abs_s / 60u), false);
  } else {
    const int64_t ts = sat_add_i64(target_epoch_s, resolve_cf_tz_offset_s(time_zone, target_epoch_s));
    const int64_t ns = sat_add_i64(now_epoch_s, resolve_cf_tz_offset_s(time_zone, now_epoch_s));
    auto floor_days = [](int64_t s) noexcept { return (s / 86400) - (s % 86400 < 0 ? 1 : 0); };
    const int64_t day_diff = floor_days(ts) - floor_days(ns);
    if (day_diff == 0) {
      n = fmt_unit(static_cast<unsigned long long>(abs_s / 3600u), true);
    } else if (day_diff == -1) {
      return pick3("yesterday", "gestern", "hier", "ayer", "昨日", "昨天", "어제", "أمس", "אתמול");
    } else if (day_diff == 1) {
      return pick3("tomorrow", "morgen", "demain", "mañana", "明日", "明天", "내일", "غدًا", "מחר");
    } else {
      const UtcDateTime tc = utc_components(ts);
      const UtcDateTime nc = utc_components(ns);
      static constexpr const char *kEnM[12] = {"Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"};
      static constexpr const char *kDeM[12] = {"Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez."};
      static constexpr const char *kFrM[12] = {"janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."};
      static constexpr const char *kEsM[12] = {"ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"};
      static constexpr const char *kArM[12] = {"يناير", "فبراير", "مارس", "أبريل", "مايو", "يونيو", "يوليو", "أغسطس", "سبتمبر", "أكتوبر", "نوفمبر", "ديسمبر"};
      static constexpr const char *kHeM[12] = {"ינו׳", "פבר׳", "מרץ", "אפר׳", "מאי", "יוני", "יולי", "אוג׳", "ספט׳", "אוק׳", "נוב׳", "דצמ׳"};
      const uint32_t mi = (tc.month >= 1u && tc.month <= 12u) ? (tc.month - 1u) : 0u;
      const bool sy = tc.year == nc.year;
      if (is_de) n = sy ? std::snprintf(buf, cap, "%u. %s", tc.day, kDeM[mi]) : std::snprintf(buf, cap, "%u. %s %lld", tc.day, kDeM[mi], static_cast<long long>(tc.year));
      else if (eq_ci_2(lang, "fr") || eq_ci_2(lang, "es")) { const char *m = eq_ci_2(lang, "fr") ? kFrM[mi] : kEsM[mi]; n = sy ? std::snprintf(buf, cap, "%u %s", tc.day, m) : std::snprintf(buf, cap, "%u %s %lld", tc.day, m, static_cast<long long>(tc.year)); }
      else if (eq_ci_2(lang, "ja") || eq_ci_2(lang, "zh")) n = sy ? std::snprintf(buf, cap, "%u月%u日", tc.month, tc.day) : std::snprintf(buf, cap, "%lld年%u月%u日", static_cast<long long>(tc.year), tc.month, tc.day);
      else if (eq_ci_2(lang, "ko")) n = sy ? std::snprintf(buf, cap, "%u월 %u일", tc.month, tc.day) : std::snprintf(buf, cap, "%lld년 %u월 %u일", static_cast<long long>(tc.year), tc.month, tc.day);
      else if (is_ar) n = sy ? std::snprintf(buf, cap, "%u %s", tc.day, kArM[mi]) : std::snprintf(buf, cap, "%u %s %lld", tc.day, kArM[mi], static_cast<long long>(tc.year));
      else if (is_he) n = sy ? std::snprintf(buf, cap, "%u ב%s", tc.day, kHeM[mi]) : std::snprintf(buf, cap, "%u ב%s %lld", tc.day, kHeM[mi], static_cast<long long>(tc.year));
      else n = sy ? std::snprintf(buf, cap, "%s %u", kEnM[mi], tc.day) : std::snprintf(buf, cap, "%s %u, %lld", kEnM[mi], tc.day, static_cast<long long>(tc.year));
    }
  }
  return n > 0 ? std::string_view(buf, std::min(static_cast<size_t>(n), cap - 1u)) : std::string_view();
}

std::string_view format_date_text_into(int64_t start_epoch_s, int64_t target_epoch_s, uint32_t mode,
                                       uint32_t relative_style, std::string_view time_zone, std::string_view locale,
                                       std::string_view fallback, int64_t now_epoch_s, char *buf, size_t cap) noexcept {
  switch (mode) {
    case NV_DATE_TEXT_MODE_TIMER:
      if (target_epoch_s != 0) return format_hms_into(abs_diff_i64(target_epoch_s, now_epoch_s), buf, cap);
      if (start_epoch_s != 0) {
        return format_hms_into(now_epoch_s > start_epoch_s ? abs_diff_i64(now_epoch_s, start_epoch_s) : 0u, buf, cap);
      }
      return fallback.empty() ? std::string_view("0:00") : fallback;

    case NV_DATE_TEXT_MODE_BOUNDED_COUNTDOWN: {
      if (target_epoch_s == 0 && start_epoch_s == 0) return fallback.empty() ? std::string_view("0:00") : fallback;
      const int64_t eff_now = (start_epoch_s != 0 && now_epoch_s < start_epoch_s) ? start_epoch_s : now_epoch_s;
      return format_hms_into(target_epoch_s > eff_now ? abs_diff_i64(target_epoch_s, eff_now) : 0u, buf, cap);
    }

    case NV_DATE_TEXT_MODE_RELATIVE:
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      if (relative_style == NV_RELATIVE_TIMESTAMP_STYLE_NATURAL) {
        return format_natural_relative_into(target_epoch_s, now_epoch_s, time_zone, locale, buf, cap);
      }
      return format_compact_into(abs_diff_i64(target_epoch_s, now_epoch_s), buf, cap);

    case NV_DATE_TEXT_MODE_OFFSET: {
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      if (target_epoch_s == now_epoch_s) return std::string_view("now");
      const char sign = target_epoch_s > now_epoch_s ? '+' : '-';
      return format_compact_into(abs_diff_i64(target_epoch_s, now_epoch_s), buf, cap, sign);
    }

    case NV_DATE_TEXT_MODE_TIME: {
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      const UtcDateTime dt = utc_components(sat_add_i64(target_epoch_s, resolve_cf_tz_offset_s(time_zone, target_epoch_s)));
      const int n = std::snprintf(buf, cap, "%02u:%02u", dt.hour, dt.minute);
      return n > 0 ? std::string_view(buf, std::min(static_cast<size_t>(n), cap - 1u)) : std::string_view();
    }

    case NV_DATE_TEXT_MODE_DATE: {
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      const UtcDateTime dt = utc_components(sat_add_i64(target_epoch_s, resolve_cf_tz_offset_s(time_zone, target_epoch_s)));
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
    CGColorSpaceRef cs = nv_cg_srgb_space();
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
    if (text_align == NV_TEXT_ALIGN_CENTER) dx = std::fmax(0.0, (w - width) * 0.5);
    else if (text_align == NV_TEXT_ALIGN_RIGHT || text_align == NV_TEXT_ALIGN_END) dx = std::fmax(0.0, w - width);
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
  uint32_t mode = NV_DATE_TEXT_MODE_TIMER;
  uint32_t relative_style = NV_RELATIVE_TIMESTAMP_STYLE_COMPACT;
  std::string fallback;
  std::string time_zone;
  std::string locale;
  float font_size = 16.0f;
  uint16_t font_weight = 400u;
  bool italic = false;
  uint32_t text_align = NV_TEXT_ALIGN_START;
  uint32_t color_rgba = 0xFF000000u;
  mutable CachedDateLine cached_line;

  [[nodiscard]] bool is_time_varying(int64_t now_epoch_s) const noexcept {
    switch (mode) {
      case NV_DATE_TEXT_MODE_TIMER:
        return target_epoch_s != 0 || start_epoch_s != 0;
      case NV_DATE_TEXT_MODE_BOUNDED_COUNTDOWN:
        return (target_epoch_s != 0 || start_epoch_s != 0) && now_epoch_s < target_epoch_s;
      case NV_DATE_TEXT_MODE_RELATIVE: {
        if (target_epoch_s == 0 && !fallback.empty()) return false;
        if (relative_style == NV_RELATIVE_TIMESTAMP_STYLE_NATURAL) {
          const int64_t ts = sat_add_i64(target_epoch_s, resolve_cf_tz_offset_s(time_zone, target_epoch_s));
          const int64_t ns = sat_add_i64(now_epoch_s, resolve_cf_tz_offset_s(time_zone, now_epoch_s));
          auto floor_days = [](int64_t s) noexcept { return (s / 86400) - (s % 86400 < 0 ? 1 : 0); };
          if (floor_days(ts) - floor_days(ns) < -1 && utc_components(ts).year != utc_components(ns).year) {
            return false;
          }
        }
        return true;
      }
      case NV_DATE_TEXT_MODE_OFFSET:
        return target_epoch_s != 0 || fallback.empty();
      default:
        return false;
    }
  }

  bool same_props(const DateTextNodeState &o) const noexcept {
    return start_epoch_s == o.start_epoch_s && target_epoch_s == o.target_epoch_s &&
           mode == o.mode && relative_style == o.relative_style && fallback == o.fallback &&
           time_zone == o.time_zone && locale == o.locale &&
           std::memcmp(&font_size, &o.font_size, sizeof(float)) == 0 &&
           font_weight == o.font_weight && italic == o.italic &&
           text_align == o.text_align && color_rgba == o.color_rgba;
  }
};

class DateTextPaintComponent final : public nv::apple::PaintComponent {
 public:
  explicit DateTextPaintComponent(std::optional<int64_t> fixed_now_s) noexcept : fixed_now_s_(fixed_now_s) {}

  uint64_t table_key() const noexcept override { return NV_TABLE_DATE_TEXT_KEY; }
  bool watches_typography() const noexcept override { return true; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_DATE_TEXT_DESC);
  }

  void prune_inactive(const nv::host::SceneReader &scene) noexcept override {
    nv::host::prune_inactive_primary_nodes(scene, table_, nodes_);
    ticker_.prune_against(nodes_, !fixed_now_s_.has_value());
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
    (void)binder;
    (void)resources;
    if (invalidate_node != nil) {
      NvAppleInvalidateNode raw_cb = [invalidate_node copy];
      ticker_.set_invalidate(^(uint32_t nid) {
        // Compute expiration and disarm BEFORE invoking `raw_cb(nid)`, which may tear down the host.
        const int64_t now_s = fixed_now_s_.value_or(static_cast<int64_t>(std::time(nullptr)));
        const auto it = nodes_.find(nid);
        if (it == nodes_.end() || !it->second.is_time_varying(now_s)) {
          ticker_.erase(nid);
          ticker_.sync(!fixed_now_s_.has_value());
        }
        raw_cb(nid);
      });
    }
    const uint8_t my_slot = static_cast<uint8_t>(table.slot());
    if (full) prune_inactive(scene);
    for (const uint32_t nid : detached_owners) {
      nodes_.erase(nid);
      ticker_.erase(nid);
    }

    auto sync_node = [&](uint32_t nid, bool) {
      const uint32_t idx = nv::host::node_index(nid);
      const NvNodeRow *node_row = scene.row(idx);
      if (node_row == nullptr || node_row->primary_slot != my_slot || !table_.has(idx)) {
        ticker_.erase(nid);
        if (nodes_.erase(nid) > 0u && invalidate_node) invalidate_node(nid);
        return;
      }
      const nv::host::RowRef row = table_.at(idx);
      const nv::host::TextStyle style = nv::host::resolve_inherited_text_style(scene, tables, idx);
      DateTextNodeState next{};
      next.start_epoch_s = row.i64(NV_TABLE_DATE_TEXT_START_EPOCH_S);
      next.target_epoch_s = row.i64(NV_TABLE_DATE_TEXT_TARGET_EPOCH_S);
      next.mode = row.bits(NV_TABLE_DATE_TEXT_MODE);
      next.relative_style = row.bits(NV_TABLE_DATE_TEXT_RELATIVE_STYLE);
      next.fallback = std::string(row.str(NV_TABLE_DATE_TEXT_FALLBACK, scene));
      next.time_zone = std::string(row.str(NV_TABLE_DATE_TEXT_TIME_ZONE, scene));
      next.locale = std::string(row.str(NV_TABLE_DATE_TEXT_LOCALE, scene));
      next.font_size = style.font_size;
      next.font_weight = style.font_weight;
      next.italic = style.font_style != NV_FONT_STYLE_NORMAL;
      next.text_align = style.text_align;
      next.color_rgba = style.color;

      const int64_t now_s = fixed_now_s_.value_or(static_cast<int64_t>(std::time(nullptr)));
      ticker_.set_live(nid, next.is_time_varying(now_s));

      auto it = nodes_.find(nid);
      if (it == nodes_.end()) {
        nodes_.emplace(nid, std::move(next));
        if (invalidate_node) invalidate_node(nid);
      } else if (!it->second.same_props(next)) {
        it->second.start_epoch_s = next.start_epoch_s;
        it->second.target_epoch_s = next.target_epoch_s;
        it->second.mode = next.mode;
        it->second.relative_style = next.relative_style;
        it->second.fallback = std::move(next.fallback);
        it->second.time_zone = std::move(next.time_zone);
        it->second.locale = std::move(next.locale);
        it->second.font_size = next.font_size;
        it->second.font_weight = next.font_weight;
        it->second.italic = next.italic;
        it->second.text_align = next.text_align;
        it->second.color_rgba = next.color_rgba;
        if (invalidate_node) invalidate_node(nid);
      }
    };

    nv::apple::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_node);
    ticker_.sync(!fixed_now_s_.has_value());
  }

  void paint(const nv::apple::PaintContext &paint) const noexcept override {
    if (paint.phase != nv::apple::PaintPhase::BeforeBorders || paint.ctx == nullptr) return;
    const CGFloat w = paint.bounds.size.width, h = paint.bounds.size.height;
    if (!std::isfinite(w) || !std::isfinite(h) || w <= 0.0 || h <= 0.0) return;
    const auto it = nodes_.find(paint.node_id);
    if (it == nodes_.end()) return;
    const auto &st = it->second;
    const int64_t now_s = fixed_now_s_.value_or(static_cast<int64_t>(std::time(nullptr)));
    char stack_buf[128];
    const std::string_view text = format_date_text_into(
        st.start_epoch_s, st.target_epoch_s, st.mode, st.relative_style, st.time_zone, st.locale,
        st.fallback, now_s, stack_buf, sizeof(stack_buf));
    if (text.empty()) return;
    const CGFloat fs = (std::isfinite(st.font_size) && st.font_size > 0.0f) ? static_cast<CGFloat>(st.font_size) : 16.0;
    if (st.cached_line.ensure(text, fs, st.font_weight, st.italic, st.color_rgba)) {
      st.cached_line.draw(paint.ctx, paint.bounds, st.text_align, paint.corner_radius);
    }
  }

  void clear() noexcept override {
    nodes_.clear();
    ticker_.clear();
  }

  bool has_payload(uint32_t node_id) const noexcept override {
    return nodes_.find(node_id) != nodes_.end();
  }

  size_t payload_byte_length(uint32_t node_id) const noexcept override {
    return has_payload(node_id) ? sizeof(DateTextNodeState) : 0u;
  }

 private:
  std::optional<int64_t> fixed_now_s_;
  nv::host::BoundTable table_;
  std::unordered_map<uint32_t, DateTextNodeState> nodes_;
  nv::apple::LiveNodeTicker ticker_;
};

}  // namespace

std::string format_date_text(int64_t start_epoch_s, int64_t target_epoch_s, uint32_t mode,
                             std::string_view fallback, int64_t now_epoch_s) {
  char buf[128];
  return std::string(format_date_text_into(start_epoch_s, target_epoch_s, mode, NV_RELATIVE_TIMESTAMP_STYLE_COMPACT,
                                           {}, {}, fallback, now_epoch_s, buf, sizeof(buf)));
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

std::shared_ptr<nv::apple::PaintComponent> make_date_text_paint_component(std::optional<int64_t> fixed_now_s) {
  return std::make_shared<DateTextPaintComponent>(fixed_now_s);
}

}  // namespace nv::date_text::apple
