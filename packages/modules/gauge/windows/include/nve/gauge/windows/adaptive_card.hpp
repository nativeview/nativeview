// `nve.gauge` Windows / Adaptive Cards 1.5 leaf: decodes `nve.gauge` rows with `nve-gauge`
// fraction-normalization parity and emits compact `<2 KiB` inline SVG ring `Image` + `TextBlock`
// fragments for circular gauges or weighted 2-column `ColumnSet` bars + `TextBlock`s for linear
// gauges into any streaming `JsonSink`.
#pragma once

#include <charconv>
#include <cmath>
#include <concepts>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

#include <nve/gauge/nve_gauge_tables.generated.h>
#include <nve/host/bound_table.hpp>
#include <nve/host/scene_reader.hpp>

namespace nve::gauge::windows {

/// Hard cap on the emitted circular ring SVG data-URI (`docs/design/widgets.md` §3.3).
inline constexpr size_t MAX_RING_DATA_URI_BYTES = 2048u;

/// Zero-dependency streaming JSON sink concept satisfied by `NveWidgetsWindows`'s `JsonWriter`.
template <class S>
concept JsonSink = requires(S& s, std::string_view sv, int64_t i, double d, bool b) {
  s.begin_object();
  s.end_object();
  s.begin_array();
  s.end_array();
  s.key(sv);
  s.str(sv);
  s.integer(i);
  s.number(d);
  s.boolean(b);
};

/// Presentation style mirrored from `nve_gauge::GaugeStyle`.
enum class GaugeStyle : uint8_t {
  Circular = NVE_GAUGE_STYLE_CIRCULAR,
  CircularCapacity = NVE_GAUGE_STYLE_CIRCULAR_CAPACITY,
  Linear = NVE_GAUGE_STYLE_LINEAR,
  LinearCapacity = NVE_GAUGE_STYLE_LINEAR_CAPACITY,
};

[[nodiscard]] constexpr bool is_circular(GaugeStyle s) noexcept {
  return s == GaugeStyle::Circular || s == GaugeStyle::CircularCapacity;
}

[[nodiscard]] constexpr bool is_capacity(GaugeStyle s) noexcept {
  return s == GaugeStyle::CircularCapacity || s == GaugeStyle::LinearCapacity;
}

/// Decoded `nve.gauge` row.
struct GaugeData {
  float value = 0.0f;
  float min_value = 0.0f;
  float max_value = 1.0f;
  GaugeStyle style = GaugeStyle::Circular;
  std::string_view label{};
  std::string_view value_text{};
  std::optional<host::Rgba> tint;
};

/// `nve.gauge` table reader bound to one `SceneReader`.
class GaugeTable {
 public:
  void bind(const host::SceneReader& scene) noexcept { table_.bind(scene, NVE_TABLE_GAUGE_DESC); }
  [[nodiscard]] bool has(uint32_t index) const noexcept { return table_.has(index); }

  [[nodiscard]] GaugeData at(const host::SceneReader& scene, uint32_t index) const noexcept {
    const host::RowRef r = table_.at(index);
    const uint32_t raw_style = r.bits(NVE_TABLE_GAUGE_STYLE);
    const GaugeStyle style = raw_style <= NVE_GAUGE_STYLE_LINEAR_CAPACITY
                                 ? static_cast<GaugeStyle>(raw_style)
                                 : GaugeStyle::Circular;
    return GaugeData{
        r.f32(NVE_TABLE_GAUGE_VALUE),
        r.f32(NVE_TABLE_GAUGE_MIN),
        r.f32(NVE_TABLE_GAUGE_MAX),
        style,
        r.str(NVE_TABLE_GAUGE_LABEL, scene),
        r.str(NVE_TABLE_GAUGE_VALUE_TEXT, scene),
        r.opt_color(NVE_TABLE_GAUGE_TINT),
    };
  }

 private:
  host::BoundTable table_;
};

/// Normalizes `value` within `[min_value, max_value]` into `[0.0f, 1.0f]` using `double` span math
/// (matching `nve_gauge::Gauge::normalize`: non-finite, `max <= min` -> `+0.0f`; `-0.0f` -> `+0.0f`).
[[nodiscard]] inline float normalize_fraction(float value, float min_value, float max_value) noexcept {
  if (!std::isfinite(value) || !std::isfinite(min_value) || !std::isfinite(max_value) || max_value <= min_value) {
    return 0.0f;
  }
  const double span = static_cast<double>(max_value) - static_cast<double>(min_value);
  if (!std::isfinite(span) || span <= 0.0) return 0.0f;
  const double ratio = (static_cast<double>(value) - static_cast<double>(min_value)) / span;
  const double clamped_d = ratio < 0.0 ? 0.0 : (ratio > 1.0 ? 1.0 : ratio);
  const float clamped = static_cast<float>(clamped_d);
  return clamped == 0.0f ? 0.0f : clamped;
}

/// Options controlling AC 1.5 `Gauge` fragment emission.
struct GaugeEmitOptions {
  /// Explicit width/height in px for circular SVG ring `Image` elements (`16..256`).
  uint32_t ring_size_px = 48u;
  /// AC 1.5 `Container.style` for the filled segment of linear gauges.
  std::string_view fill_style = "accent";
  /// AC 1.5 `Container.style` for the track segment of linear gauges.
  std::string_view track_style = "emphasis";
  /// Fallback RGBA8888 stroke color (`#0078d4` Windows accent blue) when `GaugeData::tint` is absent.
  host::Rgba default_stroke{0xFFD47800u};
};

namespace detail {

/// Streaming base64 accumulator encoding SVG ring fragments directly into a data-URI without an
/// intermediate XML string allocation.
class StreamingBase64Uri {
 public:
  explicit StreamingBase64Uri(std::string& dst) : dst_(dst) {
    dst_.clear();
    dst_.reserve(640u);
    dst_.append("data:image/svg+xml;base64,");
  }

  void push(std::string_view chunk) {
    static constexpr char kMap[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for (const char ch : chunk) {
      pending_[count_++] = static_cast<uint8_t>(ch);
      if (count_ == 3u) {
        const uint32_t v = (static_cast<uint32_t>(pending_[0]) << 16u) |
                           (static_cast<uint32_t>(pending_[1]) << 8u) |
                           static_cast<uint32_t>(pending_[2]);
        dst_.push_back(kMap[(v >> 18u) & 0x3Fu]);
        dst_.push_back(kMap[(v >> 12u) & 0x3Fu]);
        dst_.push_back(kMap[(v >> 6u) & 0x3Fu]);
        dst_.push_back(kMap[v & 0x3Fu]);
        count_ = 0u;
      }
    }
  }

  void finish() {
    static constexpr char kMap[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    if (count_ == 1u) {
      const uint32_t v = static_cast<uint32_t>(pending_[0]) << 16u;
      dst_.push_back(kMap[(v >> 18u) & 0x3Fu]);
      dst_.push_back(kMap[(v >> 12u) & 0x3Fu]);
      dst_.push_back('=');
      dst_.push_back('=');
    } else if (count_ == 2u) {
      const uint32_t v = (static_cast<uint32_t>(pending_[0]) << 16u) |
                         (static_cast<uint32_t>(pending_[1]) << 8u);
      dst_.push_back(kMap[(v >> 18u) & 0x3Fu]);
      dst_.push_back(kMap[(v >> 12u) & 0x3Fu]);
      dst_.push_back(kMap[(v >> 6u) & 0x3Fu]);
      dst_.push_back('=');
    }
    count_ = 0u;
  }

 private:
  std::string& dst_;
  uint8_t pending_[3]{};
  uint8_t count_ = 0u;
};

/// Formats a non-negative value in hundredths (`centi = 9425` -> `"94.25"`) without `<locale>`.
inline std::string format_hundredths(uint32_t centi) {
  char buf[24]{};
  const uint32_t whole = centi / 100u;
  const uint32_t frac = centi % 100u;
  const auto res = std::to_chars(buf, buf + sizeof(buf), whole);
  std::string out(buf, static_cast<size_t>(res.ptr - buf));
  out.push_back('.');
  out.push_back(static_cast<char>('0' + (frac / 10u)));
  out.push_back(static_cast<char>('0' + (frac % 10u)));
  return out;
}

inline std::string format_uint(uint32_t val) {
  char buf[16]{};
  const auto res = std::to_chars(buf, buf + sizeof(buf), val);
  return std::string(buf, static_cast<size_t>(res.ptr - buf));
}

inline std::string format_hex_rgb(host::Rgba c) {
  static constexpr char kHex[] = "0123456789abcdef";
  const char out[7] = {'#',
                       kHex[(c.r() >> 4u) & 0xFu], kHex[c.r() & 0xFu],
                       kHex[(c.g() >> 4u) & 0xFu], kHex[c.g() & 0xFu],
                       kHex[(c.b() >> 4u) & 0xFu], kHex[c.b() & 0xFu]};
  return std::string(out, 7u);
}

inline std::string format_percent_label(int64_t pct) {
  char buf[16]{};
  const auto res = std::to_chars(buf, buf + sizeof(buf), pct);
  std::string out(buf, static_cast<size_t>(res.ptr - buf));
  out.push_back('%');
  return out;
}

/// Formats an alpha byte (`0..254`) as a locale-independent SVG opacity token (`"0"`, `"0.502"`).
inline std::string format_alpha_opacity(uint8_t alpha) {
  const uint32_t milli = (static_cast<uint32_t>(alpha) * 1000u + 127u) / 255u;
  if (milli == 0u) return "0";
  if (milli >= 1000u) return "1";
  char frac[5] = {'0', '.',
                  static_cast<char>('0' + (milli / 100u) % 10u),
                  static_cast<char>('0' + (milli / 10u) % 10u),
                  static_cast<char>('0' + (milli % 10u))};
  size_t len = 5u;
  while (len > 3u && frac[len - 1u] == '0') --len;
  return std::string(frac, len);
}

template <JsonSink Sink>
inline void write_wrapped_text(Sink& sink, std::string_view text, std::string_view size, std::string_view weight,
                               std::string_view align, bool subtle) {
  sink.begin_object();
  sink.key("type");
  sink.str("TextBlock");
  sink.key("text");
  sink.str(text);
  sink.key("wrap");
  sink.boolean(true);
  if (!size.empty()) {
    sink.key("size");
    sink.str(size);
  }
  if (!weight.empty()) {
    sink.key("weight");
    sink.str(weight);
  }
  if (!align.empty()) {
    sink.key("horizontalAlignment");
    sink.str(align);
  }
  if (subtle) {
    sink.key("isSubtle");
    sink.boolean(true);
  }
  sink.end_object();
}

}  // namespace detail

/// Builds the compact `<2 KiB` inline SVG ring data-URI for a circular gauge with explicit `width`,
/// `height`, and `viewBox="0 0 36 36"`.
inline std::string build_circular_ring_data_uri(float fraction, GaugeStyle style, host::Rgba stroke_rgba,
                                                uint32_t ring_size_px = 48u) {
  const float frac = (std::isfinite(fraction) && fraction > 0.0f) ? (fraction > 1.0f ? 1.0f : fraction) : 0.0f;
  const uint32_t clamped_size = ring_size_px < 16u ? 16u : (ring_size_px > 256u ? 256u : ring_size_px);
  const std::string size_str = detail::format_uint(clamped_size);
  const std::string hex = detail::format_hex_rgb(stroke_rgba);
  const std::string_view stroke_w = is_capacity(style) ? "4.5" : "3.5";

  // r = 15 => circumference = 2 * pi * 15 = 94.24778 -> 9425 hundredths.
  constexpr uint32_t kCircumferenceCenti = 9425u;
  const double dash_offset_d = 94.24777960769379 * (1.0 - static_cast<double>(frac));
  const long rounded_offset = std::lround(dash_offset_d * 100.0);
  const uint32_t offset_centi =
      rounded_offset <= 0L ? 0u : (rounded_offset >= static_cast<long>(kCircumferenceCenti) ? kCircumferenceCenti : static_cast<uint32_t>(rounded_offset));

  std::string uri;
  detail::StreamingBase64Uri b64(uri);
  b64.push("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"");
  b64.push(size_str);
  b64.push("\" height=\"");
  b64.push(size_str);
  b64.push("\" viewBox=\"0 0 36 36\"><circle cx=\"18\" cy=\"18\" r=\"15\" fill=\"none\" stroke=\"");
  b64.push(hex);
  b64.push("\" stroke-opacity=\"0.2\" stroke-width=\"");
  b64.push(stroke_w);
  b64.push("\"/>");
  if (frac > 0.0f) {
    const std::string offset_str = detail::format_hundredths(offset_centi);
    b64.push("<circle cx=\"18\" cy=\"18\" r=\"15\" fill=\"none\" stroke=\"");
    b64.push(hex);
    if (stroke_rgba.a() < 255u) {
      const std::string opacity = detail::format_alpha_opacity(stroke_rgba.a());
      b64.push("\" stroke-opacity=\"");
      b64.push(opacity);
    }
    b64.push("\" stroke-width=\"");
    b64.push(stroke_w);
    b64.push("\" stroke-linecap=\"round\" stroke-dasharray=\"94.25\" stroke-dashoffset=\"");
    b64.push(offset_str);
    b64.push("\" transform=\"rotate(-90 18 18)\"/>");
  }
  b64.push("</svg>");
  b64.finish();
  return uri;
}

/// Emits an Adaptive Cards 1.5 fragment for `data` into `sink`.
/// - Circular styles: compact `<2 KiB` inline SVG ring data-URI `Image` + wrapped `TextBlock`s.
/// - Linear styles: header `TextBlock`(s) (`wrap: true`) + weighted `ColumnSet` bar (single
///   full-width column at `0%` / `100%`, or 2 columns with `"spacing": "none"` on column 1).
template <JsonSink Sink>
inline void write_adaptive_card_gauge(Sink& sink, const GaugeData& data, const GaugeEmitOptions& opts = {}) {
  const float frac = normalize_fraction(data.value, data.min_value, data.max_value);
  const long rounded_pct = std::lround(static_cast<double>(frac) * 100.0);
  const int64_t filled_pct = rounded_pct < 0L ? 0 : (rounded_pct > 100L ? 100 : static_cast<int64_t>(rounded_pct));
  const int64_t track_pct = 100 - filled_pct;
  const std::string fallback_pct = detail::format_percent_label(filled_pct);
  const std::string_view display_value = data.value_text.empty() ? std::string_view(fallback_pct) : data.value_text;

  sink.begin_object();
  sink.key("type");
  sink.str("Container");
  sink.key("items");
  sink.begin_array();

  if (is_circular(data.style)) {
    const uint32_t clamped_size = opts.ring_size_px < 16u ? 16u : (opts.ring_size_px > 256u ? 256u : opts.ring_size_px);
    const std::string px = detail::format_uint(clamped_size) + "px";
    const host::Rgba stroke = data.tint.value_or(opts.default_stroke);
    const std::string uri = build_circular_ring_data_uri(frac, data.style, stroke, clamped_size);

    sink.begin_object();
    sink.key("type");
    sink.str("Image");
    sink.key("url");
    sink.str(uri);
    sink.key("width");
    sink.str(px);
    sink.key("height");
    sink.str(px);
    sink.key("horizontalAlignment");
    sink.str("center");
    sink.key("altText");
    sink.str(data.label.empty() ? display_value : data.label);
    sink.end_object();

    detail::write_wrapped_text(sink, display_value, "default", "bolder", "center", false);
    if (!data.label.empty()) {
      detail::write_wrapped_text(sink, data.label, "small", "", "center", true);
    }
  } else {
    // Linear / LinearCapacity: header row + weighted ColumnSet bar.
    if (!data.label.empty()) {
      sink.begin_object();
      sink.key("type");
      sink.str("ColumnSet");
      sink.key("columns");
      sink.begin_array();

      sink.begin_object();
      sink.key("type");
      sink.str("Column");
      sink.key("width");
      sink.str("stretch");
      sink.key("items");
      sink.begin_array();
      detail::write_wrapped_text(sink, data.label, "small", "", "left", true);
      sink.end_array();
      sink.end_object();

      sink.begin_object();
      sink.key("type");
      sink.str("Column");
      sink.key("width");
      sink.str("auto");
      sink.key("items");
      sink.begin_array();
      detail::write_wrapped_text(sink, display_value, "small", "bolder", "right", false);
      sink.end_array();
      sink.end_object();

      sink.end_array();
      sink.end_object();
    } else {
      detail::write_wrapped_text(sink, display_value, "small", "bolder", "left", false);
    }

    const std::string_view fill_style = opts.fill_style.empty() ? "accent" : opts.fill_style;
    const std::string_view track_style = opts.track_style.empty() ? "emphasis" : opts.track_style;
    const std::string_view bar_height = is_capacity(data.style) ? "10px" : "6px";
    const auto emit_bar_column = [&](int64_t weight, std::string_view style, bool spacing_none) {
      sink.begin_object();
      sink.key("type");
      sink.str("Column");
      if (spacing_none) {
        sink.key("spacing");
        sink.str("none");
      }
      sink.key("width");
      sink.integer(weight);
      sink.key("items");
      sink.begin_array();
      sink.begin_object();
      sink.key("type");
      sink.str("Container");
      sink.key("style");
      sink.str(style);
      sink.key("minHeight");
      sink.str(bar_height);
      sink.key("roundedCorners");
      sink.boolean(true);
      sink.key("items");
      sink.begin_array();
      sink.end_array();
      sink.end_object();
      sink.end_array();
      sink.end_object();
    };

    sink.begin_object();
    sink.key("type");
    sink.str("ColumnSet");
    sink.key("spacing");
    sink.str("small");
    sink.key("columns");
    sink.begin_array();

    if (filled_pct == 0) {
      emit_bar_column(100, track_style, false);
    } else if (track_pct == 0) {
      emit_bar_column(100, fill_style, false);
    } else {
      emit_bar_column(filled_pct, fill_style, false);
      emit_bar_column(track_pct, track_style, true);
    }

    sink.end_array();
    sink.end_object();
  }

  sink.end_array();
  sink.end_object();
}

/// Convenience overload decoding `node_index` from a bound `GaugeTable` and `SceneReader`.
template <JsonSink Sink>
inline void write_adaptive_card_gauge(Sink& sink, const host::SceneReader& scene, const GaugeTable& table,
                                      uint32_t node_index, const GaugeEmitOptions& opts = {}) {
  write_adaptive_card_gauge(sink, table.at(scene, node_index), opts);
}

}  // namespace nve::gauge::windows
