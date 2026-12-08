// Shared C++20 `nv.date_text` presets, reference epochs, entry builders, and pixel self-test
// shared by the standalone Qt 6 Widgets and GTK4 showcases.
#pragma once

#include <nv/date_text/paint_state.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <iostream>
#include <limits>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::date_text::showcase {

/// Explicit pixel dimensions of the primary borderless `DateText` viewport (matches Rust `app.rs`).
inline constexpr float kStageWidth = 380.0f;
inline constexpr float kStageHeight = 64.0f;

/// Interactive stage widget dimensions hosting the primary `DateText` card and 6-mode strip.
inline constexpr float kCanvasWidth = 800.0f;
inline constexpr float kCanvasHeight = 260.0f;

/// Default deterministic reference epoch (`2024-02-29T14:05:09Z` — leap day UTC).
inline constexpr int64_t kEpochLeapDay2024 = 1'709'215'509LL;
/// Future reference epoch (`2030-06-21T12:00:00Z`).
inline constexpr int64_t kEpochSolstice2030 = 1'908'273'600LL;
/// Pre-Unix-epoch reference timestamp (`1969-12-31T23:59:59Z`).
inline constexpr int64_t kEpochPre1970 = -1LL;
/// Default deterministic reference clock used by headless pixel verification.
inline constexpr int64_t kReferenceEpochS = kEpochLeapDay2024;
/// Step applied by the `-60s` / `+60s` target nudge controls.
inline constexpr int64_t kNudgeStepS = 60LL;

/// Dark slate backdrop and high-contrast cyan primary text matching the Skia/Web showcase.
inline constexpr std::array<uint8_t, 3u> kPanelBgRgb = {15u, 23u, 42u};
inline constexpr std::array<uint8_t, 3u> kCardBgRgb = {24u, 33u, 52u};
inline constexpr host::Rgba kStageTextColor = host::rgba_color(56u, 189u, 248u, 255u);
inline constexpr host::Rgba kCompareTextColor = host::rgba_color(241u, 245u, 249u, 255u);

/// Every `DateTextMode` variant in display order (mirrors `packages/modules/date-text/example/src/state.rs`).
inline constexpr std::array<DateTextMode, 6u> kAllModes = {
    DateTextMode::Timer,
    DateTextMode::BoundedCountdown,
    DateTextMode::Relative,
    DateTextMode::Offset,
    DateTextMode::Time,
    DateTextMode::Date,
};

[[nodiscard]] constexpr const char* mode_label(DateTextMode mode) noexcept {
  switch (mode) {
    case DateTextMode::Timer: return "Timer";
    case DateTextMode::BoundedCountdown: return "Countdown";
    case DateTextMode::Relative: return "Relative";
    case DateTextMode::Offset: return "Offset";
    case DateTextMode::Time: return "UTC Time";
    case DateTextMode::Date: return "UTC Date";
  }
  return "Timer";
}

[[nodiscard]] constexpr const char* mode_description(DateTextMode mode) noexcept {
  switch (mode) {
    case DateTextMode::Timer: return "Elapsed stopwatch or unsigned distance to/from target";
    case DateTextMode::BoundedCountdown: return "Countdown clamped to 0:00 once target is reached";
    case DateTextMode::Relative: return "Unsigned compact relative duration (s / m / h / d)";
    case DateTextMode::Offset: return "Signed relative offset (+future / -past / now)";
    case DateTextMode::Time: return "Static UTC wall-clock time (HH:MM)";
    case DateTextMode::Date: return "Static UTC calendar date (YYYY-MM-DD)";
  }
  return "Elapsed stopwatch or unsigned distance to/from target";
}

enum class TimestampPreset : uint8_t {
  SoonFuture = 0u,
  LongFuture = 1u,
  RecentPast = 2u,
  ElapsedStopwatch = 3u,
  UnsetFallback = 4u,
};

inline constexpr std::array<TimestampPreset, 5u> kAllPresets = {
    TimestampPreset::SoonFuture,
    TimestampPreset::LongFuture,
    TimestampPreset::RecentPast,
    TimestampPreset::ElapsedStopwatch,
    TimestampPreset::UnsetFallback,
};

[[nodiscard]] constexpr const char* preset_label(TimestampPreset preset) noexcept {
  switch (preset) {
    case TimestampPreset::SoonFuture: return "+2m 30s";
    case TimestampPreset::LongFuture: return "+2h 15m";
    case TimestampPreset::RecentPast: return "-45m";
    case TimestampPreset::ElapsedStopwatch: return "Stopwatch";
    case TimestampPreset::UnsetFallback: return "Fallback";
  }
  return "+2m 30s";
}

enum class EpochPreset : uint8_t {
  LeapDay2024 = 0u,
  Solstice2030 = 1u,
  Pre1970 = 2u,
};

inline constexpr std::array<EpochPreset, 3u> kAllEpochs = {
    EpochPreset::LeapDay2024,
    EpochPreset::Solstice2030,
    EpochPreset::Pre1970,
};

[[nodiscard]] constexpr const char* epoch_label(EpochPreset epoch) noexcept {
  switch (epoch) {
    case EpochPreset::LeapDay2024: return "2024-02-29";
    case EpochPreset::Solstice2030: return "2030-06-21";
    case EpochPreset::Pre1970: return "1969-12-31";
  }
  return "2024-02-29";
}

[[nodiscard]] constexpr int64_t epoch_seconds(EpochPreset epoch) noexcept {
  switch (epoch) {
    case EpochPreset::LeapDay2024: return kEpochLeapDay2024;
    case EpochPreset::Solstice2030: return kEpochSolstice2030;
    case EpochPreset::Pre1970: return kEpochPre1970;
  }
  return kEpochLeapDay2024;
}

[[nodiscard]] constexpr int64_t saturating_add(int64_t a, int64_t b) noexcept {
  if (b > 0 && a > std::numeric_limits<int64_t>::max() - b) return std::numeric_limits<int64_t>::max();
  if (b < 0 && a < std::numeric_limits<int64_t>::min() - b) return std::numeric_limits<int64_t>::min();
  return a + b;
}

[[nodiscard]] constexpr int64_t saturating_sub(int64_t a, int64_t b) noexcept {
  if (b < 0 && a > std::numeric_limits<int64_t>::max() + b) return std::numeric_limits<int64_t>::max();
  if (b > 0 && a < std::numeric_limits<int64_t>::min() + b) return std::numeric_limits<int64_t>::min();
  return a - b;
}

[[nodiscard]] inline std::string format_iso8601_utc(int64_t epoch_s) {
  char buf[64]{};
  detail::StackBuf out{buf, sizeof(buf), 0u};
  const UtcComponents c = utc_components(epoch_s);
  detail::append_year4(out, c.year);
  out.push_back('-');
  detail::append_2d(out, c.month);
  out.push_back('-');
  detail::append_2d(out, c.day);
  out.push_back('T');
  detail::append_2d(out, c.hour);
  out.push_back(':');
  detail::append_2d(out, c.minute);
  out.push_back(':');
  detail::append_2d(out, c.second);
  out.push_back('Z');
  return std::string(out.view());
}

struct DateTextParams {
  DateTextMode mode = DateTextMode::BoundedCountdown;
  TimestampPreset preset = TimestampPreset::SoonFuture;
  EpochPreset epoch = EpochPreset::LeapDay2024;
  int64_t nudge_s = 0;

  [[nodiscard]] constexpr int64_t anchor_epoch_s() const noexcept { return epoch_seconds(epoch); }
};

struct ResolvedSpec {
  int64_t start_epoch_s = 0;
  int64_t target_epoch_s = 0;
  DateTextMode mode = DateTextMode::Timer;
  std::string_view fallback = "--";

  [[nodiscard]] constexpr std::optional<int64_t> datetime_epoch_s() const noexcept {
    if (target_epoch_s != 0) return target_epoch_s;
    if (start_epoch_s != 0) return start_epoch_s;
    return std::nullopt;
  }

  [[nodiscard]] constexpr bool is_time_varying() const noexcept {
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

  [[nodiscard]] std::string format_preview(int64_t now_epoch_s) const {
    char buf[64]{};
    return std::string(resolve_view(start_epoch_s, target_epoch_s, mode, fallback, now_epoch_s, buf));
  }

  [[nodiscard]] std::string iso8601_label() const {
    const auto dt = datetime_epoch_s();
    return dt ? format_iso8601_utc(*dt) : std::string("none");
  }
};

[[nodiscard]] constexpr ResolvedSpec resolve_spec(TimestampPreset preset, int64_t anchor_epoch_s, int64_t nudge_s,
                                                  DateTextMode mode) noexcept {
  switch (preset) {
    case TimestampPreset::SoonFuture:
      return ResolvedSpec{
          saturating_sub(anchor_epoch_s, 30),
          saturating_add(saturating_add(anchor_epoch_s, 150), nudge_s),
          mode,
          "--",
      };
    case TimestampPreset::LongFuture:
      return ResolvedSpec{
          anchor_epoch_s,
          saturating_add(saturating_add(anchor_epoch_s, 8'100), nudge_s),
          mode,
          "--",
      };
    case TimestampPreset::RecentPast:
      return ResolvedSpec{
          saturating_sub(anchor_epoch_s, 2'700),
          saturating_add(saturating_sub(anchor_epoch_s, 2'700), nudge_s),
          mode,
          "--",
      };
    case TimestampPreset::ElapsedStopwatch:
      return ResolvedSpec{
          saturating_sub(saturating_sub(anchor_epoch_s, 3'665), nudge_s),
          0,
          mode,
          "Idle",
      };
    case TimestampPreset::UnsetFallback:
      return ResolvedSpec{0, 0, mode, "<no deadline>"};
  }
  return ResolvedSpec{0, 0, mode, "--"};
}

[[nodiscard]] inline DateTextEntry build_entry(const DateTextParams& params, DateTextMode mode, bool primary) {
  const ResolvedSpec spec = resolve_spec(params.preset, params.anchor_epoch_s(), params.nudge_s, mode);
  DateTextEntry entry{};
  entry.start_epoch_s = spec.start_epoch_s;
  entry.target_epoch_s = spec.target_epoch_s;
  entry.mode = spec.mode;
  entry.fallback.assign(spec.fallback.begin(), spec.fallback.end());
  entry.font_size = primary ? 36.0f : 13.0f;
  entry.font_weight = 700u;
  entry.text_align = NV_TEXT_ALIGN_START;
  entry.color = primary ? kStageTextColor : kCompareTextColor;
  return entry;
}

[[nodiscard]] inline std::string format_nudge(int64_t nudge_s) {
  return (nudge_s >= 0 ? "+" : "") + std::to_string(nudge_s) + "s";
}

[[nodiscard]] inline std::string format_stage_metadata(const DateTextParams& params) {
  const ResolvedSpec spec = resolve_spec(params.preset, params.anchor_epoch_s(), params.nudge_s, params.mode);
  return "start=" + std::to_string(spec.start_epoch_s) + " target=" + std::to_string(spec.target_epoch_s) +
         " fallback=\"" + std::string(spec.fallback) + "\" nudge=" + format_nudge(params.nudge_s);
}

[[nodiscard]] inline std::string format_status(const DateTextParams& params) {
  const int64_t anchor = params.anchor_epoch_s();
  const ResolvedSpec spec = resolve_spec(params.preset, anchor, params.nudge_s, params.mode);
  return std::string("Mode: ") + mode_label(params.mode) +
         " | Preset: " + preset_label(params.preset) +
         " | Ref: " + spec.format_preview(anchor) +
         " | ISO: " + spec.iso8601_label() +
         " | Clock: " + (spec.is_time_varying() ? "live" : "static");
}

[[nodiscard]] inline bool has_non_uniform_pixels(std::span<const uint8_t> rgba) noexcept {
  if (rgba.size() < 8u || (rgba.size() % 4u) != 0u) return false;
  const uint8_t r0 = rgba[0], g0 = rgba[1], b0 = rgba[2], a0 = rgba[3];
  for (size_t i = 4u; i < rgba.size(); i += 4u) {
    if (rgba[i] != r0 || rgba[i + 1u] != g0 || rgba[i + 2u] != b0 || rgba[i + 3u] != a0) {
      return true;
    }
  }
  return false;
}

[[nodiscard]] inline size_t count_differing_pixels(std::span<const uint8_t> a, std::span<const uint8_t> b) noexcept {
  if (a.size() != b.size() || (a.size() % 4u) != 0u) return 0u;
  size_t diff = 0u;
  for (size_t i = 0u; i < a.size(); i += 4u) {
    if (a[i] != b[i] || a[i + 1u] != b[i + 1u] || a[i + 2u] != b[i + 2u] || a[i + 3u] != b[i + 3u]) {
      ++diff;
    }
  }
  return diff;
}

[[nodiscard]] inline bool verify_non_blank(const char* label, const std::vector<uint8_t>& px, size_t expected_bytes) {
  if (px.empty() || px.size() != expected_bytes || !has_non_uniform_pixels(px)) {
    std::cerr << "FAIL: blank or malformed buffer for " << label << " (bytes=" << px.size()
              << ", expected=" << expected_bytes << ")\n";
    return false;
  }
  return true;
}

[[nodiscard]] inline bool verify_distinct(const char* label, const std::vector<uint8_t>& a,
                                          const std::vector<uint8_t>& b, size_t min_diff_pixels = 12u) {
  if (a.empty() || b.empty() || a.size() != b.size() || !has_non_uniform_pixels(a) || !has_non_uniform_pixels(b)) {
    std::cerr << "FAIL: empty, uniform, or mismatched buffer sizes for " << label << " (a=" << a.size()
              << ", b=" << b.size() << ")\n";
    return false;
  }
  const size_t diff = count_differing_pixels(a, b);
  if (diff < min_diff_pixels) {
    std::cerr << "FAIL: insufficient pixel diff for " << label << " (diff=" << diff
              << ", required>=" << min_diff_pixels << ")\n";
    return false;
  }
  return true;
}

template <class RasterizeFn>
[[nodiscard]] inline bool run_shared_pixel_self_test(RasterizeFn&& rasterize) {
  constexpr int kW = static_cast<int>(kStageWidth);
  constexpr int kH = static_cast<int>(kStageHeight);
  constexpr size_t kExpectedBytes = static_cast<size_t>(kW) * static_cast<size_t>(kH) * 4u;

  // 1. Verify UTC decomposition across all 3 reference epochs (incl. pre-1970 negative Unix timestamp).
  {
    const UtcComponents leap = utc_components(kEpochLeapDay2024);
    const UtcComponents sols = utc_components(kEpochSolstice2030);
    const UtcComponents pre = utc_components(kEpochPre1970);
    if (!(leap.year == 2024 && leap.month == 2u && leap.day == 29u && leap.hour == 14u && leap.minute == 5u &&
          leap.second == 9u) ||
        !(sols.year == 2030 && sols.month == 6u && sols.day == 21u && sols.hour == 12u && sols.minute == 0u &&
          sols.second == 0u) ||
        !(pre.year == 1969 && pre.month == 12u && pre.day == 31u && pre.hour == 23u && pre.minute == 59u &&
          pre.second == 59u)) {
      std::cerr << "FAIL: utc_components mismatch on reference epochs\n";
      return false;
    }
    const ResolvedSpec soon_offset = resolve_spec(TimestampPreset::SoonFuture, kReferenceEpochS, 0, DateTextMode::Offset);
    if (soon_offset.format_preview(kReferenceEpochS) != "+2m 30s" ||
        soon_offset.iso8601_label() != "2024-02-29T14:07:39Z") {
      std::cerr << "FAIL: SoonFuture Offset formatting mismatch\n";
      return false;
    }
    const ResolvedSpec sw = resolve_spec(TimestampPreset::ElapsedStopwatch, kReferenceEpochS, 0, DateTextMode::Timer);
    if (sw.format_preview(kReferenceEpochS) != "1:01:05" || sw.iso8601_label() != "2024-02-29T13:04:04Z") {
      std::cerr << "FAIL: ElapsedStopwatch Timer formatting mismatch\n";
      return false;
    }
    const ResolvedSpec fb = resolve_spec(TimestampPreset::UnsetFallback, kReferenceEpochS, 0, DateTextMode::Timer);
    if (fb.format_preview(kReferenceEpochS) != "<no deadline>" || fb.iso8601_label() != "none" ||
        fb.is_time_varying()) {
      std::cerr << "FAIL: UnsetFallback formatting/clock metadata mismatch\n";
      return false;
    }
  }

  // 2. All 6 DateTextModes on RecentPast (-45m) must match expected formatted text and produce
  //    non-blank, pairwise-distinct pixels.
  {
    constexpr std::array<std::string_view, 6u> kExpectedRecentPast = {
        "45:00", "0:00", "45m", "-45m", "13:20", "2024-02-29",
    };
    std::array<std::vector<uint8_t>, 6u> mode_frames{};
    for (size_t i = 0u; i < kAllModes.size(); ++i) {
      DateTextParams p{};
      p.mode = kAllModes[i];
      p.preset = TimestampPreset::RecentPast;
      p.epoch = EpochPreset::LeapDay2024;
      const DateTextEntry entry = build_entry(p, p.mode, true);
      char buf[64]{};
      const std::string_view got =
          resolve_view(entry.start_epoch_s, entry.target_epoch_s, entry.mode, entry.fallback, kReferenceEpochS, buf);
      if (got != kExpectedRecentPast[i]) {
        std::cerr << "FAIL: mode " << mode_label(p.mode) << " resolved to '" << got << "', expected '"
                  << kExpectedRecentPast[i] << "'\n";
        return false;
      }
      mode_frames[i] = rasterize(entry, kReferenceEpochS, kW, kH);
      if (!verify_non_blank(mode_label(p.mode), mode_frames[i], kExpectedBytes)) return false;
    }
    for (size_t i = 0u; i < mode_frames.size(); ++i) {
      for (size_t j = i + 1u; j < mode_frames.size(); ++j) {
        const std::string label = std::string("mode ") + mode_label(kAllModes[i]) + " vs " + mode_label(kAllModes[j]);
        if (!verify_distinct(label.c_str(), mode_frames[i], mode_frames[j])) return false;
      }
    }
  }

  // 3. All 5 TimestampPresets in Timer mode must produce expected text and pairwise-distinct pixels.
  {
    constexpr std::array<std::string_view, 5u> kExpectedTimerPresets = {
        "2:30", "2:15:00", "45:00", "1:01:05", "<no deadline>",
    };
    std::array<std::vector<uint8_t>, 5u> preset_frames{};
    for (size_t i = 0u; i < kAllPresets.size(); ++i) {
      DateTextParams p{};
      p.mode = DateTextMode::Timer;
      p.preset = kAllPresets[i];
      p.epoch = EpochPreset::LeapDay2024;
      const DateTextEntry entry = build_entry(p, p.mode, true);
      char buf[64]{};
      const std::string_view got =
          resolve_view(entry.start_epoch_s, entry.target_epoch_s, entry.mode, entry.fallback, kReferenceEpochS, buf);
      if (got != kExpectedTimerPresets[i]) {
        std::cerr << "FAIL: preset " << preset_label(p.preset) << " resolved to '" << got << "', expected '"
                  << kExpectedTimerPresets[i] << "'\n";
        return false;
      }
      preset_frames[i] = rasterize(entry, kReferenceEpochS, kW, kH);
      if (!verify_non_blank(preset_label(p.preset), preset_frames[i], kExpectedBytes)) return false;
    }
    for (size_t i = 0u; i < preset_frames.size(); ++i) {
      for (size_t j = i + 1u; j < preset_frames.size(); ++j) {
        const std::string label =
            std::string("preset ") + preset_label(kAllPresets[i]) + " vs " + preset_label(kAllPresets[j]);
        if (!verify_distinct(label.c_str(), preset_frames[i], preset_frames[j])) return false;
      }
    }
  }

  // 4. All 3 UTC reference epochs (including pre-1970 negative Unix timestamp `-2701`) in Date mode.
  {
    constexpr std::array<std::string_view, 3u> kExpectedDates = {
        "2024-02-29", "2030-06-21", "1969-12-31",
    };
    std::array<std::vector<uint8_t>, 3u> epoch_frames{};
    for (size_t i = 0u; i < kAllEpochs.size(); ++i) {
      DateTextParams p{};
      p.mode = DateTextMode::Date;
      p.preset = TimestampPreset::RecentPast;
      p.epoch = kAllEpochs[i];
      const int64_t now = p.anchor_epoch_s();
      const DateTextEntry entry = build_entry(p, p.mode, true);
      if (kAllEpochs[i] == EpochPreset::Pre1970 && entry.target_epoch_s != kEpochPre1970 - 2'700) {
        std::cerr << "FAIL: Pre1970 RecentPast target_epoch_s expected negative -2701, got " << entry.target_epoch_s
                  << "\n";
        return false;
      }
      char buf[64]{};
      const std::string_view got =
          resolve_view(entry.start_epoch_s, entry.target_epoch_s, entry.mode, entry.fallback, now, buf);
      if (got != kExpectedDates[i]) {
        std::cerr << "FAIL: epoch " << epoch_label(p.epoch) << " resolved to '" << got << "', expected '"
                  << kExpectedDates[i] << "'\n";
        return false;
      }
      epoch_frames[i] = rasterize(entry, now, kW, kH);
      if (!verify_non_blank(epoch_label(p.epoch), epoch_frames[i], kExpectedBytes)) return false;
    }
    for (size_t i = 0u; i < epoch_frames.size(); ++i) {
      for (size_t j = i + 1u; j < epoch_frames.size(); ++j) {
        const std::string label =
            std::string("epoch ") + epoch_label(kAllEpochs[i]) + " vs " + epoch_label(kAllEpochs[j]);
        if (!verify_distinct(label.c_str(), epoch_frames[i], epoch_frames[j])) return false;
      }
    }
  }

  // 5. Target nudge (-60s, +60s, Reset) visibly changes pixels and restores exact baseline pixels.
  {
    DateTextParams base{};
    base.mode = DateTextMode::BoundedCountdown;
    base.preset = TimestampPreset::SoonFuture;
    base.epoch = EpochPreset::LeapDay2024;
    base.nudge_s = 0;

    DateTextParams minus = base;
    minus.nudge_s = -kNudgeStepS;
    DateTextParams plus = base;
    plus.nudge_s = kNudgeStepS;
    DateTextParams reset = plus;
    reset.nudge_s = 0;

    const DateTextEntry base_e = build_entry(base, base.mode, true);
    const DateTextEntry minus_e = build_entry(minus, minus.mode, true);
    const DateTextEntry plus_e = build_entry(plus, plus.mode, true);
    const DateTextEntry reset_e = build_entry(reset, reset.mode, true);
    char b0[64]{}, b1[64]{}, b2[64]{}, b3[64]{};
    if (resolve_view(base_e.start_epoch_s, base_e.target_epoch_s, base_e.mode, base_e.fallback, kReferenceEpochS, b0) !=
            "2:30" ||
        resolve_view(minus_e.start_epoch_s, minus_e.target_epoch_s, minus_e.mode, minus_e.fallback, kReferenceEpochS,
                     b1) != "1:30" ||
        resolve_view(plus_e.start_epoch_s, plus_e.target_epoch_s, plus_e.mode, plus_e.fallback, kReferenceEpochS, b2) !=
            "3:30" ||
        resolve_view(reset_e.start_epoch_s, reset_e.target_epoch_s, reset_e.mode, reset_e.fallback, kReferenceEpochS,
                     b3) != "2:30") {
      std::cerr << "FAIL: target nudge resolved text mismatch\n";
      return false;
    }

    const auto px_base = rasterize(base_e, kReferenceEpochS, kW, kH);
    const auto px_minus = rasterize(minus_e, kReferenceEpochS, kW, kH);
    const auto px_plus = rasterize(plus_e, kReferenceEpochS, kW, kH);
    const auto px_reset = rasterize(reset_e, kReferenceEpochS, kW, kH);

    if (!verify_non_blank("nudge base", px_base, kExpectedBytes) ||
        !verify_non_blank("nudge -60s", px_minus, kExpectedBytes) ||
        !verify_non_blank("nudge +60s", px_plus, kExpectedBytes) ||
        !verify_non_blank("nudge reset", px_reset, kExpectedBytes)) {
      return false;
    }
    if (!verify_distinct("nudge base vs -60s", px_base, px_minus) ||
        !verify_distinct("nudge base vs +60s", px_base, px_plus) ||
        !verify_distinct("nudge -60s vs +60s", px_minus, px_plus)) {
      return false;
    }
    if (px_reset.size() != px_base.size() || px_reset != px_base) {
      std::cerr << "FAIL: Reset nudge did not restore exact baseline pixels\n";
      return false;
    }
  }

  return true;
}

}  // namespace nv::date_text::showcase
