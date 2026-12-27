// Deterministic zero-alloc formatting, timezone resolution, and adaptive liveness helpers for `nv.date_text`.
#pragma once

#include "nv_date_text_tables.generated.h"

#include <charconv>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <ctime>
#include <optional>
#include <string_view>

namespace nv::date_text {

/// Formatting mode mirrored from `nativeview_date_text::DateTextMode`.
enum class DateTextMode : uint8_t {
  Timer = NV_DATE_TEXT_MODE_TIMER,
  BoundedCountdown = NV_DATE_TEXT_MODE_BOUNDED_COUNTDOWN,
  Relative = NV_DATE_TEXT_MODE_RELATIVE,
  Time = NV_DATE_TEXT_MODE_TIME,
  Date = NV_DATE_TEXT_MODE_DATE,
  Offset = NV_DATE_TEXT_MODE_OFFSET,
};

/// Relative presentation style mirrored from `nativeview_date_text::RelativeTimestampStyle`.
enum class RelativeTimestampStyle : uint8_t {
  Compact = NV_RELATIVE_TIMESTAMP_STYLE_COMPACT,
  Natural = NV_RELATIVE_TIMESTAMP_STYLE_NATURAL,
};

struct UtcComponents {
  int64_t year = 1970;
  uint32_t month = 1u;
  uint32_t day = 1u;
  uint32_t hour = 0u;
  uint32_t minute = 0u;
  uint32_t second = 0u;
};

/// Howard Hinnant's civil-from-days algorithm with Euclidean division (overflow-safe `INT64_MIN..MAX`).
[[nodiscard]] constexpr UtcComponents utc_components(int64_t epoch_s) noexcept {
  constexpr int64_t kSecsPerDay = 86400;
  int64_t days = epoch_s / kSecsPerDay;
  int64_t rem = epoch_s % kSecsPerDay;
  if (rem < 0) {
    rem += kSecsPerDay;
    days -= 1;
  }
  const uint32_t secs_of_day = static_cast<uint32_t>(rem);
  const uint32_t hour = secs_of_day / 3600u;
  const uint32_t minute = (secs_of_day % 3600u) / 60u;
  const uint32_t second = secs_of_day % 60u;

  const int64_t z = days + 719468;
  constexpr int64_t kDaysPerEra = 146097;
  int64_t era = z / kDaysPerEra;
  int64_t doe_s = z % kDaysPerEra;
  if (doe_s < 0) {
    doe_s += kDaysPerEra;
    era -= 1;
  }
  const uint64_t doe = static_cast<uint64_t>(doe_s);
  const uint64_t yoe = (doe - doe / 1460u + doe / 36524u - doe / 146096u) / 365u;
  const int64_t y = static_cast<int64_t>(yoe) + era * 400;
  const uint64_t doy = doe - (365u * yoe + yoe / 4u - yoe / 100u);
  const uint64_t mp = (5u * doy + 2u) / 153u;
  const uint32_t day = static_cast<uint32_t>(doy - (153u * mp + 2u) / 5u + 1u);
  const uint32_t month = static_cast<uint32_t>(mp < 10u ? mp + 3u : mp - 9u);
  const int64_t year = y + (month <= 2u ? 1 : 0);
  return UtcComponents{year, month, day, hour, minute, second};
}

namespace detail {

[[nodiscard]] constexpr uint64_t abs_epoch_diff(int64_t a, int64_t b) noexcept {
  return a >= b ? (static_cast<uint64_t>(a) - static_cast<uint64_t>(b))
                : (static_cast<uint64_t>(b) - static_cast<uint64_t>(a));
}

[[nodiscard]] constexpr uint64_t clamped_epoch_diff(int64_t a, int64_t b) noexcept {
  return a > b ? (static_cast<uint64_t>(a) - static_cast<uint64_t>(b)) : 0u;
}

[[nodiscard]] constexpr bool eq_ascii_ci(std::string_view a, std::string_view b) noexcept {
  if (a.size() != b.size()) return false;
  for (size_t i = 0u; i < a.size(); ++i) {
    const unsigned char ca = static_cast<unsigned char>(a[i]);
    const unsigned char cb = static_cast<unsigned char>(b[i]);
    const unsigned char la = (ca >= 'A' && ca <= 'Z') ? static_cast<unsigned char>(ca + 32u) : ca;
    const unsigned char lb = (cb >= 'A' && cb <= 'Z') ? static_cast<unsigned char>(cb + 32u) : cb;
    if (la != lb) return false;
  }
  return true;
}

[[nodiscard]] constexpr bool is_utc_tz(std::string_view tz) noexcept {
  return tz.empty() || eq_ascii_ci(tz, "UTC") || eq_ascii_ci(tz, "Z") || eq_ascii_ci(tz, "Etc/UTC") ||
         eq_ascii_ci(tz, "GMT") || eq_ascii_ci(tz, "Etc/GMT");
}

[[nodiscard]] inline std::optional<int32_t> parse_fixed_offset_s(std::string_view tz) noexcept {
  if (is_utc_tz(tz)) return 0;
  if (tz.size() >= 3u && (eq_ascii_ci(tz.substr(0u, 3u), "UTC") || eq_ascii_ci(tz.substr(0u, 3u), "GMT"))) {
    tz.remove_prefix(3u);
  }
  if (tz.size() < 2u || (tz[0] != '+' && tz[0] != '-')) return std::nullopt;
  const int32_t sign = tz[0] == '-' ? -1 : 1;
  tz.remove_prefix(1u);
  int32_t h = 0;
  int32_t m = 0;
  const size_t colon = tz.find(':');
  if (colon != std::string_view::npos) {
    const std::string_view hs = tz.substr(0u, colon);
    const std::string_view ms = tz.substr(colon + 1u);
    if (hs.empty() || hs.size() > 2u || ms.size() != 2u) return std::nullopt;
    for (char c : hs) if (c < '0' || c > '9') return std::nullopt;
    for (char c : ms) if (c < '0' || c > '9') return std::nullopt;
    std::from_chars(hs.data(), hs.data() + hs.size(), h);
    std::from_chars(ms.data(), ms.data() + ms.size(), m);
  } else if (tz.size() == 4u) {
    for (char c : tz) if (c < '0' || c > '9') return std::nullopt;
    std::from_chars(tz.data(), tz.data() + 2u, h);
    std::from_chars(tz.data() + 2u, tz.data() + 4u, m);
  } else if (tz.size() <= 2u) {
    for (char c : tz) if (c < '0' || c > '9') return std::nullopt;
    std::from_chars(tz.data(), tz.data() + tz.size(), h);
  } else {
    return std::nullopt;
  }
  if (h > 18 || m >= 60) return std::nullopt;
  const int32_t total = sign * (h * 3600 + m * 60);
  if (total < -18 * 3600 || total > 18 * 3600) return std::nullopt;
  return total;
}

[[nodiscard]] constexpr int64_t unix_days_from_ymd(int64_t year, uint32_t month, uint32_t day) noexcept {
  const int64_t y = year - (month <= 2u ? 1 : 0);
  const int64_t era = (y >= 0 ? y : y - 399) / 400;
  const int64_t yoe = y - era * 400;
  const int64_t m = static_cast<int64_t>(month);
  const int64_t doy = (153 * (m > 2 ? m - 3 : m + 9) + 2) / 5 + static_cast<int64_t>(day) - 1;
  const int64_t doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
  return era * 146097 + doe - 719468;
}

[[nodiscard]] constexpr uint32_t nth_dow_day(int64_t year, uint32_t month, uint32_t week, uint32_t dow) noexcept {
  const bool leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
  const uint32_t dim = (month == 2u) ? (leap ? 29u : 28u)
                                     : ((month == 4u || month == 6u || month == 9u || month == 11u) ? 30u : 31u);
  const int64_t first_days = unix_days_from_ymd(year, month, 1u);
  int64_t rem = (first_days + 4) % 7;
  if (rem < 0) rem += 7;
  const uint32_t off = (dow + 7u - static_cast<uint32_t>(rem)) % 7u;
  if (week >= 5u) {
    uint32_t d = 1u + off;
    while (d + 7u <= dim) d += 7u;
    return d;
  }
  return 1u + off + (week > 0u ? week - 1u : 0u) * 7u;
}

struct DstRule {
  uint8_t sm, sw, sd, em, ew, ed;
  int32_t s_sec, e_sec;
  bool utc_anchored;
};

[[nodiscard]] constexpr bool eval_dst_rule(const DstRule& r, int32_t std_off, int32_t dst_off,
                                           int64_t epoch_s) noexcept {
  const int64_t yr = utc_components(epoch_s).year;
  const uint32_t s_day = nth_dow_day(yr, r.sm, r.sw, r.sd);
  const uint32_t e_day = nth_dow_day(yr, r.em, r.ew, r.ed);
  const int64_t s_base = unix_days_from_ymd(yr, r.sm, s_day) * 86400 + r.s_sec;
  const int64_t e_base = unix_days_from_ymd(yr, r.em, e_day) * 86400 + r.e_sec;
  const int64_t s_utc = r.utc_anchored ? s_base : (s_base - std_off);
  const int64_t e_utc = r.utc_anchored ? e_base : (e_base - dst_off);
  return s_utc < e_utc ? (epoch_s >= s_utc && epoch_s < e_utc) : (epoch_s >= s_utc || epoch_s < e_utc);
}

[[nodiscard]] inline int32_t resolve_offset_seconds(std::string_view tz, int64_t epoch_s) noexcept {
  if (const auto fixed = parse_fixed_offset_s(tz)) return *fixed;
  if (eq_ascii_ci(tz, "local") || eq_ascii_ci(tz, "system")) {
    const std::time_t tt = static_cast<std::time_t>(epoch_s);
    std::tm local_tm{};
#if defined(_WIN32)
    std::tm utc_tm{};
    if (localtime_s(&local_tm, &tt) == 0 && gmtime_s(&utc_tm, &tt) == 0) {
      int64_t day_diff = local_tm.tm_yday - utc_tm.tm_yday;
      if (local_tm.tm_year > utc_tm.tm_year) day_diff = 1;
      else if (local_tm.tm_year < utc_tm.tm_year) day_diff = -1;
      return static_cast<int32_t>(day_diff * 86400 + (local_tm.tm_hour - utc_tm.tm_hour) * 3600 +
                                  (local_tm.tm_min - utc_tm.tm_min) * 60 + (local_tm.tm_sec - utc_tm.tm_sec));
    }
#else
    if (localtime_r(&tt, &local_tm) != nullptr) {
      return static_cast<int32_t>(local_tm.tm_gmtoff);
    }
#endif
    return 0;
  }
#if defined(__cpp_lib_chrono) && __cpp_lib_chrono >= 201907L && !defined(__APPLE__)
  try {
    if (const auto* z = std::chrono::locate_zone(tz)) {
      const auto info = z->get_info(std::chrono::sys_seconds{std::chrono::seconds{epoch_s}});
      return static_cast<int32_t>(info.offset.count());
    }
  } catch (...) {
  }
#endif
  static constexpr DstRule kRules[5] = {
      {3, 5, 0, 10, 5, 0, 3600, 3600, true},    // 1: EU (last Sun Mar/Oct 01:00 UTC)
      {3, 2, 0, 11, 1, 0, 7200, 7200, false},   // 2: US (2nd Sun Mar / 1st Sun Nov 02:00 local)
      {10, 1, 0, 4, 1, 0, 7200, 10800, false},  // 3: AU mainland (1st Sun Oct 02:00 / Apr 03:00)
      {10, 1, 0, 4, 1, 0, 7200, 7200, false},   // 4: AU Lord Howe (1st Sun Oct 02:00 / Apr 02:00)
      {9, 5, 0, 4, 1, 0, 7200, 10800, false},   // 5: NZ (last Sun Sep 02:00 / 1st Sun Apr 03:00)
  };
  struct BuiltinTz { const char* id; int32_t std_off; int32_t dst_off; uint8_t dst_kind; };
  static constexpr BuiltinTz kBuiltin[] = {
      {"Europe/London", 0, 3600, 1}, {"Europe/Berlin", 3600, 7200, 1}, {"Europe/Paris", 3600, 7200, 1},
      {"Europe/Zurich", 3600, 7200, 1}, {"Europe/Amsterdam", 3600, 7200, 1}, {"Europe/Madrid", 3600, 7200, 1},
      {"Europe/Rome", 3600, 7200, 1}, {"Europe/Stockholm", 3600, 7200, 1}, {"Europe/Warsaw", 3600, 7200, 1},
      {"Europe/Athens", 7200, 10800, 1}, {"Europe/Helsinki", 7200, 10800, 1}, {"Europe/Istanbul", 10800, 10800, 0},
      {"America/St_Johns", -12600, -9000, 2}, {"America/New_York", -18000, -14400, 2},
      {"America/Toronto", -18000, -14400, 2}, {"America/Chicago", -21600, -18000, 2},
      {"America/Denver", -25200, -21600, 2}, {"America/Los_Angeles", -28800, -25200, 2},
      {"America/Vancouver", -28800, -25200, 2}, {"America/Phoenix", -25200, -25200, 0},
      {"America/Sao_Paulo", -10800, -10800, 0}, {"Asia/Dubai", 14400, 14400, 0},
      {"Asia/Kolkata", 19800, 19800, 0}, {"Asia/Kathmandu", 20700, 20700, 0},
      {"Asia/Singapore", 28800, 28800, 0}, {"Asia/Shanghai", 28800, 28800, 0},
      {"Asia/Hong_Kong", 28800, 28800, 0}, {"Asia/Tokyo", 32400, 32400, 0}, {"Asia/Seoul", 32400, 32400, 0},
      {"Australia/Sydney", 36000, 39600, 3}, {"Australia/Melbourne", 36000, 39600, 3},
      {"Australia/Adelaide", 34200, 37800, 3}, {"Australia/Lord_Howe", 37800, 39600, 4},
      {"Pacific/Auckland", 43200, 46800, 5},
  };
  for (const auto& z : kBuiltin) {
    if (tz == z.id) {
      if (z.dst_kind == 0u || z.dst_kind > 5u) return z.std_off;
      return eval_dst_rule(kRules[z.dst_kind - 1u], z.std_off, z.dst_off, epoch_s) ? z.dst_off : z.std_off;
    }
  }
  return 0;
}

[[nodiscard]] inline int64_t sat_add_offset(int64_t epoch_s, int32_t off_s) noexcept {
  if (off_s > 0 && epoch_s > INT64_MAX - off_s) return INT64_MAX;
  if (off_s < 0 && epoch_s < INT64_MIN - off_s) return INT64_MIN;
  return epoch_s + off_s;
}

struct StackBuf {
  char* data = nullptr;
  size_t cap = 0u;
  size_t len = 0u;

  void push_back(char c) noexcept {
    if (len < cap) data[len++] = c;
  }
  void append(const char* p, size_t n) noexcept {
    const size_t avail = cap - len;
    const size_t take = n < avail ? n : avail;
    for (size_t i = 0u; i < take; ++i) data[len++] = p[i];
  }
  void append(std::string_view sv) noexcept { append(sv.data(), sv.size()); }
  [[nodiscard]] std::string_view view() const noexcept { return std::string_view(data, len); }
};

inline void append_u64(StackBuf& out, uint64_t v) noexcept {
  char buf[24]{};
  const auto res = std::to_chars(buf, buf + sizeof(buf), v);
  out.append(buf, static_cast<size_t>(res.ptr - buf));
}

inline void append_2d(StackBuf& out, uint32_t v) noexcept {
  const char d[2] = {static_cast<char>('0' + (v / 10u) % 10u), static_cast<char>('0' + (v % 10u))};
  out.append(d, 2u);
}

inline void append_year4(StackBuf& out, int64_t year) noexcept {
  uint64_t mag = 0u;
  if (year < 0) {
    out.push_back('-');
    mag = 0u - static_cast<uint64_t>(year);
  } else {
    mag = static_cast<uint64_t>(year);
  }
  char buf[24]{};
  const auto res = std::to_chars(buf, buf + sizeof(buf), mag);
  const size_t len = static_cast<size_t>(res.ptr - buf);
  for (size_t pad = len; pad < 4u; ++pad) out.push_back('0');
  out.append(buf, len);
}

inline void append_hms(StackBuf& out, uint64_t total_secs) noexcept {
  const uint64_t hours = total_secs / 3600u;
  const uint32_t mins = static_cast<uint32_t>((total_secs % 3600u) / 60u);
  const uint32_t secs = static_cast<uint32_t>(total_secs % 60u);
  if (hours > 0u) { append_u64(out, hours); out.push_back(':'); append_2d(out, mins); }
  else { append_u64(out, mins); }
  out.push_back(':'); append_2d(out, secs);
}

inline void append_compact_duration(StackBuf& out, uint64_t total_secs) noexcept {
  if (total_secs == 0u) { out.append("0s"); return; }
  if (total_secs < 60u) { append_u64(out, total_secs); out.push_back('s'); return; }
  if (total_secs < 3600u) {
    append_u64(out, total_secs / 60u); out.push_back('m');
    if (const uint64_t s = total_secs % 60u; s != 0u) { out.push_back(' '); append_u64(out, s); out.push_back('s'); }
    return;
  }
  if (total_secs < 86400u) {
    append_u64(out, total_secs / 3600u); out.push_back('h');
    if (const uint64_t m = (total_secs % 3600u) / 60u; m != 0u) { out.push_back(' '); append_u64(out, m); out.push_back('m'); }
    return;
  }
  append_u64(out, total_secs / 86400u); out.push_back('d');
  if (const uint64_t h = (total_secs % 86400u) / 3600u; h != 0u) { out.push_back(' '); append_u64(out, h); out.push_back('h'); }
}

[[nodiscard]] inline int64_t local_unix_days(int64_t epoch_s, std::string_view tz) noexcept {
  const int64_t s = sat_add_offset(epoch_s, resolve_offset_seconds(tz, epoch_s));
  int64_t d = s / 86400;
  if (s % 86400 < 0) d -= 1;
  return d;
}

[[nodiscard]] constexpr std::string_view primary_lang_sv(std::string_view locale) noexcept {
  while (!locale.empty() && static_cast<unsigned char>(locale.front()) <= ' ') locale.remove_prefix(1u);
  size_t end = 0u;
  while (end < locale.size() && locale[end] != '-' && locale[end] != '_' &&
         static_cast<unsigned char>(locale[end]) > ' ') {
    ++end;
  }
  return end > 0u ? locale.substr(0u, end) : std::string_view("en");
}

inline void append_cal_date(StackBuf& out, const UtcComponents& tc, bool include_year,
                            std::string_view lang) noexcept {
  static constexpr const char* kEnM[12] = {"Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"};
  static constexpr const char* kDeM[12] = {"Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez."};
  static constexpr const char* kFrM[12] = {"janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."};
  static constexpr const char* kEsM[12] = {"ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"};
  static constexpr const char* kArM[12] = {"يناير", "فبراير", "مارس", "أبريل", "مايو", "يونيو", "يوليو", "أغسطس", "سبتمبر", "أكتوبر", "نوفمبر", "ديسمبر"};
  static constexpr const char* kHeM[12] = {"ינו׳", "פבר׳", "מרץ", "אפר׳", "מאי", "יוני", "יולי", "אוג׳", "ספט׳", "אוק׳", "נוב׳", "דצמ׳"};
  const uint32_t mi = tc.month >= 1u && tc.month <= 12u ? (tc.month - 1u) : 0u;
  if (eq_ascii_ci(lang, "de")) {
    append_u64(out, tc.day); out.append(". "); out.append(kDeM[mi]);
    if (include_year) { out.push_back(' '); append_year4(out, tc.year); }
  } else if (eq_ascii_ci(lang, "fr") || eq_ascii_ci(lang, "es")) {
    append_u64(out, tc.day); out.push_back(' '); out.append(eq_ascii_ci(lang, "fr") ? kFrM[mi] : kEsM[mi]);
    if (include_year) { out.push_back(' '); append_year4(out, tc.year); }
  } else if (eq_ascii_ci(lang, "ar")) {
    append_u64(out, tc.day); out.push_back(' '); out.append(kArM[mi]);
    if (include_year) { out.push_back(' '); append_year4(out, tc.year); }
  } else if (eq_ascii_ci(lang, "he") || eq_ascii_ci(lang, "iw")) {
    append_u64(out, tc.day); out.append(" ב"); out.append(kHeM[mi]);
    if (include_year) { out.push_back(' '); append_year4(out, tc.year); }
  } else if (eq_ascii_ci(lang, "ja") || eq_ascii_ci(lang, "zh")) {
    if (include_year) { append_year4(out, tc.year); out.append("年"); }
    append_u64(out, tc.month); out.append("月"); append_u64(out, tc.day); out.append("日");
  } else if (eq_ascii_ci(lang, "ko")) {
    if (include_year) { append_year4(out, tc.year); out.append("년 "); }
    append_u64(out, tc.month); out.append("월 "); append_u64(out, tc.day); out.append("일");
  } else {
    out.append(kEnM[mi]); out.push_back(' '); append_u64(out, tc.day);
    if (include_year) { out.append(", "); append_year4(out, tc.year); }
  }
}

inline void append_natural_relative(StackBuf& out, int64_t target_epoch_s, int64_t now_epoch_s,
                                    std::string_view time_zone, std::string_view locale) noexcept {
  const uint64_t abs_s = abs_epoch_diff(target_epoch_s, now_epoch_s);
  const bool future = target_epoch_s > now_epoch_s;
  const std::string_view lang = primary_lang_sv(locale);
  if (abs_s < 60u) {
    if (eq_ascii_ci(lang, "de")) out.append("gerade eben");
    else if (eq_ascii_ci(lang, "fr")) out.append("à l’instant");
    else if (eq_ascii_ci(lang, "es")) out.append("ahora mismo");
    else if (eq_ascii_ci(lang, "ja")) out.append("たった今");
    else if (eq_ascii_ci(lang, "zh")) out.append("刚刚");
    else if (eq_ascii_ci(lang, "ko")) out.append("방금");
    else if (eq_ascii_ci(lang, "ar")) out.append("الآن");
    else if (eq_ascii_ci(lang, "he") || eq_ascii_ci(lang, "iw")) out.append("ממש עכשיו");
    else out.append("just now");
    return;
  }
  auto append_unit = [&](uint64_t count, bool is_hour) {
    if (eq_ascii_ci(lang, "de")) {
      out.append(future ? "in " : "vor "); append_u64(out, count); out.append(is_hour ? " Std." : " Min.");
    } else if (eq_ascii_ci(lang, "fr")) {
      out.append(future ? "dans " : "il y a "); append_u64(out, count); out.append(is_hour ? " h" : " min");
    } else if (eq_ascii_ci(lang, "es")) {
      out.append(future ? "en " : "hace "); append_u64(out, count); out.append(is_hour ? " h" : " min");
    } else if (eq_ascii_ci(lang, "ja")) {
      append_u64(out, count); out.append(is_hour ? "時間" : "分"); out.append(future ? "後" : "前");
    } else if (eq_ascii_ci(lang, "zh")) {
      append_u64(out, count); out.append(is_hour ? "小时" : "分钟"); out.append(future ? "后" : "前");
    } else if (eq_ascii_ci(lang, "ko")) {
      append_u64(out, count); out.append(is_hour ? "시간 " : "분 "); out.append(future ? "후" : "전");
    } else if (eq_ascii_ci(lang, "ar")) {
      out.append(future ? "خلال " : "منذ ");
      const uint64_t n100 = count % 100u;
      if (count == 1u) out.append(is_hour ? "ساعة" : "دقيقة");
      else if (count == 2u) out.append(is_hour ? "ساعتين" : "دقيقتين");
      else if (n100 >= 3u && n100 <= 10u) { append_u64(out, count); out.append(is_hour ? " ساعات" : " دقائق"); }
      else { append_u64(out, count); out.append(is_hour ? " ساعة" : " دقيقة"); }
    } else if (eq_ascii_ci(lang, "he") || eq_ascii_ci(lang, "iw")) {
      out.append(future ? "בעוד " : "לפני ");
      if (count == 1u) out.append(is_hour ? "שעה" : "דקה");
      else if (is_hour && count == 2u) out.append("שעתיים");
      else { append_u64(out, count); out.append(is_hour ? " שע׳" : " דק׳"); }
    } else if (future) {
      out.append("in "); append_u64(out, count); out.push_back(is_hour ? 'h' : 'm');
    } else {
      append_u64(out, count); out.push_back(is_hour ? 'h' : 'm'); out.append(" ago");
    }
  };
  if (abs_s < 3600u) {
    append_unit(abs_s / 60u, false);
    return;
  }
  const int64_t day_diff = local_unix_days(target_epoch_s, time_zone) - local_unix_days(now_epoch_s, time_zone);
  if (day_diff == 0) {
    append_unit(abs_s / 3600u, true);
  } else if (day_diff == -1) {
    if (eq_ascii_ci(lang, "de")) out.append("gestern");
    else if (eq_ascii_ci(lang, "fr")) out.append("hier");
    else if (eq_ascii_ci(lang, "es")) out.append("ayer");
    else if (eq_ascii_ci(lang, "ja")) out.append("昨日");
    else if (eq_ascii_ci(lang, "zh")) out.append("昨天");
    else if (eq_ascii_ci(lang, "ko")) out.append("어제");
    else if (eq_ascii_ci(lang, "ar")) out.append("أمس");
    else if (eq_ascii_ci(lang, "he") || eq_ascii_ci(lang, "iw")) out.append("אתמול");
    else out.append("yesterday");
  } else if (day_diff == 1) {
    if (eq_ascii_ci(lang, "de")) out.append("morgen");
    else if (eq_ascii_ci(lang, "fr")) out.append("demain");
    else if (eq_ascii_ci(lang, "es")) out.append("mañana");
    else if (eq_ascii_ci(lang, "ja")) out.append("明日");
    else if (eq_ascii_ci(lang, "zh")) out.append("明天");
    else if (eq_ascii_ci(lang, "ko")) out.append("내일");
    else if (eq_ascii_ci(lang, "ar")) out.append("غدًا");
    else if (eq_ascii_ci(lang, "he") || eq_ascii_ci(lang, "iw")) out.append("מחר");
    else out.append("tomorrow");
  } else {
    const UtcComponents tc = utc_components(sat_add_offset(target_epoch_s, resolve_offset_seconds(time_zone, target_epoch_s)));
    const UtcComponents nc = utc_components(sat_add_offset(now_epoch_s, resolve_offset_seconds(time_zone, now_epoch_s)));
    append_cal_date(out, tc, tc.year != nc.year, lang);
  }
}

inline void append_iso_offset(StackBuf& out, int32_t off_s) noexcept {
  out.push_back(off_s < 0 ? '-' : '+');
  const uint32_t mag = off_s < 0 ? (0u - static_cast<uint32_t>(off_s)) : static_cast<uint32_t>(off_s);
  append_2d(out, mag / 3600u);
  out.push_back(':');
  append_2d(out, (mag % 3600u) / 60u);
}

}  // namespace detail

/// Zero-allocation stack-buffer resolver matching `nativeview_date_text::DateText::format_into_with_options`.
template <size_t N>
[[nodiscard]] inline std::string_view resolve_view(int64_t start_epoch_s, int64_t target_epoch_s, DateTextMode mode,
                                                   RelativeTimestampStyle relative_style, std::string_view time_zone,
                                                   std::string_view locale, std::string_view fallback,
                                                   int64_t effective_epoch_s, char (&buf)[N]) noexcept {
  detail::StackBuf out{buf, N, 0u};
  switch (mode) {
    case DateTextMode::Timer:
      if (target_epoch_s != 0) detail::append_hms(out, detail::abs_epoch_diff(target_epoch_s, effective_epoch_s));
      else if (start_epoch_s != 0) detail::append_hms(out, detail::clamped_epoch_diff(effective_epoch_s, start_epoch_s));
      else return fallback.empty() ? std::string_view("0:00") : fallback;
      return out.view();
    case DateTextMode::BoundedCountdown: {
      if (target_epoch_s == 0 && start_epoch_s == 0) return fallback.empty() ? std::string_view("0:00") : fallback;
      const int64_t eff = (start_epoch_s != 0 && effective_epoch_s < start_epoch_s) ? start_epoch_s : effective_epoch_s;
      detail::append_hms(out, detail::clamped_epoch_diff(target_epoch_s, eff));
      return out.view();
    }
    case DateTextMode::Relative:
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      if (relative_style == RelativeTimestampStyle::Natural)
        detail::append_natural_relative(out, target_epoch_s, effective_epoch_s, time_zone, locale);
      else detail::append_compact_duration(out, detail::abs_epoch_diff(target_epoch_s, effective_epoch_s));
      return out.view();
    case DateTextMode::Offset:
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      if (target_epoch_s == effective_epoch_s) return "now";
      out.push_back(target_epoch_s > effective_epoch_s ? '+' : '-');
      detail::append_compact_duration(out, detail::abs_epoch_diff(target_epoch_s, effective_epoch_s));
      return out.view();
    case DateTextMode::Time: {
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      const UtcComponents c = utc_components(detail::sat_add_offset(target_epoch_s, detail::resolve_offset_seconds(time_zone, target_epoch_s)));
      detail::append_2d(out, c.hour); out.push_back(':'); detail::append_2d(out, c.minute);
      return out.view();
    }
    case DateTextMode::Date: {
      if (target_epoch_s == 0 && !fallback.empty()) return fallback;
      const UtcComponents c = utc_components(detail::sat_add_offset(target_epoch_s, detail::resolve_offset_seconds(time_zone, target_epoch_s)));
      detail::append_year4(out, c.year); out.push_back('-'); detail::append_2d(out, c.month); out.push_back('-'); detail::append_2d(out, c.day);
      return out.view();
    }
  }
  return "0:00";
}

/// Zero-allocation stack-buffer resolver matching `nativeview_date_text::DateText::format_into`.
[[nodiscard]] inline std::string_view resolve_view(int64_t start_epoch_s, int64_t target_epoch_s, DateTextMode mode,
                                                   std::string_view fallback, int64_t effective_epoch_s,
                                                   char (&buf)[64]) noexcept {
  return resolve_view(start_epoch_s, target_epoch_s, mode, RelativeTimestampStyle::Compact, {}, {}, fallback,
                      effective_epoch_s, buf);
}

/// Formats a localized exact local + UTC hover tooltip into `buf`.
template <size_t N>
[[nodiscard]] inline std::string_view format_tooltip_view(int64_t epoch_s, std::string_view time_zone,
                                                          std::string_view locale, char (&buf)[N]) noexcept {
  detail::StackBuf out{buf, N, 0u};
  auto append_clock = [&](const UtcComponents& c) {
    detail::append_2d(out, c.hour); out.push_back(':');
    detail::append_2d(out, c.minute); out.push_back(':'); detail::append_2d(out, c.second);
  };
  const std::string_view lang = detail::primary_lang_sv(locale);
  const UtcComponents u = utc_components(epoch_s);
  if (detail::is_utc_tz(time_zone)) {
    detail::append_cal_date(out, u, true, lang); out.append(", "); append_clock(u); out.append(" UTC");
    return out.view();
  }
  const int32_t off = detail::resolve_offset_seconds(time_zone, epoch_s);
  const UtcComponents l = utc_components(detail::sat_add_offset(epoch_s, off));
  detail::append_cal_date(out, l, true, lang); out.append(", "); append_clock(l);
  out.push_back(' '); detail::append_iso_offset(out, off); out.append(" (");
  detail::append_year4(out, u.year); out.push_back('-'); detail::append_2d(out, u.month);
  out.push_back('-'); detail::append_2d(out, u.day); out.push_back(' ');
  append_clock(u); out.append(" UTC)");
  return out.view();
}

template <size_t N>
[[nodiscard]] inline std::string_view format_tooltip_view(int64_t epoch_s, std::string_view time_zone,
                                                          char (&buf)[N]) noexcept {
  return format_tooltip_view(epoch_s, time_zone, {}, buf);
}

/// Whether the text `resolve_view` renders for these fields changes with the clock.
[[nodiscard]] constexpr bool time_varying(int64_t start_epoch_s, int64_t target_epoch_s, DateTextMode mode,
                                          std::string_view fallback) noexcept {
  switch (mode) {
    case DateTextMode::Timer:
    case DateTextMode::BoundedCountdown: return target_epoch_s != 0 || start_epoch_s != 0;
    case DateTextMode::Relative:
    case DateTextMode::Offset: return target_epoch_s != 0 || fallback.empty();
    case DateTextMode::Time:
    case DateTextMode::Date: return false;
  }
  return false;
}

[[nodiscard]] constexpr int64_t sat_mul_86400(int64_t days) noexcept {
  constexpr int64_t kMaxD = INT64_MAX / 86400;
  constexpr int64_t kMinD = INT64_MIN / 86400;
  if (days > kMaxD) return INT64_MAX;
  if (days < kMinD) return INT64_MIN;
  return days * 86400;
}

[[nodiscard]] inline int64_t local_midnight_epoch_s(int64_t local_day, std::string_view tz) noexcept {
  const int64_t wall_utc = sat_mul_86400(local_day);
  const int32_t off1 = detail::resolve_offset_seconds(tz, wall_utc);
  const int64_t cand1 = detail::sat_add_offset(wall_utc, -off1);
  const int32_t off2 = detail::resolve_offset_seconds(tz, cand1);
  if (off1 == off2) return cand1;
  const int64_t cand2 = detail::sat_add_offset(wall_utc, -off2);
  if (detail::local_unix_days(cand2, tz) == local_day) return cand2;
  return detail::local_unix_days(cand1, tz) == local_day ? cand1 : cand2;
}

[[nodiscard]] constexpr uint64_t pos_diff_min1(int64_t future_ep, int64_t now_ep) noexcept {
  const uint64_t d = detail::clamped_epoch_diff(future_ep, now_ep);
  return d > 0u ? d : 1u;
}

/// Exact adaptive delay in milliseconds until next visible text transition (`std::nullopt` when static).
[[nodiscard]] inline std::optional<uint64_t> next_change_delay_ms(int64_t start_epoch_s, int64_t target_epoch_s,
                                                                  DateTextMode mode, RelativeTimestampStyle rel_style,
                                                                  std::string_view time_zone, std::string_view fallback,
                                                                  int64_t now_epoch_s) noexcept {
  if (!time_varying(start_epoch_s, target_epoch_s, mode, fallback)) return std::nullopt;
  if (mode == DateTextMode::BoundedCountdown && now_epoch_s >= target_epoch_s) return std::nullopt;
  if (mode == DateTextMode::Relative && rel_style == RelativeTimestampStyle::Natural) {
    const uint64_t abs_s = detail::abs_epoch_diff(target_epoch_s, now_epoch_s);
    if (abs_s < 60u) {
      const uint64_t secs = target_epoch_s >= now_epoch_s ? (abs_s + 60u) : (60u - abs_s);
      return (secs < 1u ? 1u : secs) * 1000u;
    }
    if (abs_s < 3600u) {
      const uint64_t rem = abs_s % 60u;
      return (target_epoch_s > now_epoch_s ? (rem + 1u) : (60u - rem)) * 1000u;
    }
    const int64_t t_day = detail::local_unix_days(target_epoch_s, time_zone);
    const int64_t n_day = detail::local_unix_days(now_epoch_s, time_zone);
    const int64_t day_diff = t_day - n_day;
    const uint64_t to_mid = pos_diff_min1(local_midnight_epoch_s(n_day < INT64_MAX ? n_day + 1 : INT64_MAX, time_zone), now_epoch_s);
    if (day_diff == 0) {
      const uint64_t rem = abs_s % 3600u;
      const uint64_t h_step = target_epoch_s > now_epoch_s ? (rem + 1u) : (3600u - rem);
      return (h_step < to_mid ? h_step : to_mid) * 1000u;
    }
    if (day_diff == -1) return to_mid * 1000u;
    if (day_diff == 1) {
      const uint64_t into_m = abs_s > 3599u ? (abs_s - 3599u) : 1u;
      return (into_m < to_mid ? into_m : to_mid) * 1000u;
    }
    const UtcComponents tc = utc_components(detail::sat_add_offset(target_epoch_s, detail::resolve_offset_seconds(time_zone, target_epoch_s)));
    const UtcComponents nc = utc_components(detail::sat_add_offset(now_epoch_s, detail::resolve_offset_seconds(time_zone, now_epoch_s)));
    if (day_diff < -1 && tc.year != nc.year) return std::nullopt;
    const int64_t ny_yr = nc.year < INT64_MAX ? (nc.year + 1) : INT64_MAX;
    const uint64_t to_ny = pos_diff_min1(local_midnight_epoch_s(detail::unix_days_from_ymd(ny_yr, 1u, 1u), time_zone), now_epoch_s);
    if (day_diff < -1) return (to_ny > 86400000u ? 86400000u : to_ny) * 1000u;
    const uint64_t to_tom = pos_diff_min1(local_midnight_epoch_s(t_day > INT64_MIN ? t_day - 1 : INT64_MIN, time_zone), now_epoch_s);
    const uint64_t best = (tc.year != nc.year && to_ny < to_tom) ? to_ny : to_tom;
    return (best > 86400000u ? 86400000u : best) * 1000u;
  }
  return 1000u;
}

[[nodiscard]] inline bool is_time_varying_at(int64_t start_epoch_s, int64_t target_epoch_s, DateTextMode mode,
                                             RelativeTimestampStyle rel_style, std::string_view time_zone,
                                             std::string_view fallback, int64_t now_epoch_s) noexcept {
  return next_change_delay_ms(start_epoch_s, target_epoch_s, mode, rel_style, time_zone, fallback, now_epoch_s)
      .has_value();
}

}  // namespace nv::date_text
