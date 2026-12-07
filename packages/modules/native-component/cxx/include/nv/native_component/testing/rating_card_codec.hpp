// Shared `RatingCard` RN Fabric dogfood props/event codec for C++/ObjC++ host factory tests
// (Apple AppKit, GTK4, Qt 6 Widgets/Quick, portable C++ core, Windows).
//
// Uses `nv::host::BinReader` and `nv::host::BinWriter` (`<nv/host/bin_codec.hpp>`) to decode
// the exact `NvBinValue` map emitted by `specs/RatingCardNativeComponent.ts` (`nv codegen import-rn`)
// and encode typed `onRate` event payloads back to the app.
#pragma once

#include <nv/host/bin_codec.hpp>

#include <cstdint>
#include <cstdio>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::native_component::testing {

inline constexpr std::string_view kRatingCardComponent = "RatingCard";

struct RatingCardProps {
  std::string title = "RatingCard";
  int32_t rating = 3;
  int32_t max_rating = 5;
  bool interactive = true;
  std::string variant = "detailed";
  uint32_t accent_rgba = 0xFF0B9EF5u;
  double highlight_opacity = 1.0;
};

struct RatingCardRateEvent {
  int32_t rating = 0;
  int32_t previous_rating = 0;
  std::string source;
};

[[nodiscard]] inline std::vector<uint8_t> encode_rating_card_props(const RatingCardProps& p) {
  host::BinWriter w(160u);
  const auto mark = w.begin_map(7u);
  w.write_map_key("title");
  w.write_str(p.title);
  w.write_map_key("rating");
  w.write_i64(p.rating);
  w.write_map_key("maxRating");
  w.write_i64(p.max_rating);
  w.write_map_key("interactive");
  w.write_bool(p.interactive);
  w.write_map_key("variant");
  w.write_str(p.variant);
  w.write_map_key("accentColor");
  w.write_i64(static_cast<int64_t>(p.accent_rgba));
  w.write_map_key("highlightOpacity");
  w.write_f64(p.highlight_opacity);
  w.end(mark);
  return w.ok() ? std::move(w).take() : std::vector<uint8_t>{};
}

[[nodiscard]] inline RatingCardProps decode_rating_card_props(std::span<const uint8_t> bytes) {
  RatingCardProps out;
  if (bytes.empty()) return out;
  host::BinReader r(bytes);
  const auto mark = r.begin_map();
  for (uint32_t i = 0u; i < mark.count && r.ok(); ++i) {
    const std::string_view key = r.read_map_key();
    if (key == "title") {
      out.title = std::string(r.read_str());
    } else if (key == "rating") {
      out.rating = static_cast<int32_t>(r.read_i64());
    } else if (key == "maxRating") {
      out.max_rating = static_cast<int32_t>(r.read_i64());
    } else if (key == "interactive") {
      out.interactive = r.read_bool();
    } else if (key == "variant") {
      out.variant = std::string(r.read_str());
    } else if (key == "accentColor") {
      out.accent_rgba = static_cast<uint32_t>(r.read_i64());
    } else if (key == "highlightOpacity") {
      out.highlight_opacity = r.read_f64();
    } else {
      r.skip_value();
    }
  }
  r.end(mark);
  return out;
}

[[nodiscard]] inline std::string format_rating_card_summary(const RatingCardProps& p) {
  char suffix[48];
  std::snprintf(suffix, sizeof(suffix), " accent=%08x opacity=%.2f", p.accent_rgba, p.highlight_opacity);
  return p.title + " [" + std::to_string(p.rating) + "/" + std::to_string(p.max_rating) + "] " + p.variant +
         (p.interactive ? " interactive" : " readonly") + suffix;
}

[[nodiscard]] inline std::vector<uint8_t> encode_rate_event(int32_t rating, int32_t previous_rating,
                                                            std::string_view source) {
  host::BinWriter w(96u);
  const auto mark = w.begin_map(3u);
  w.write_map_key("rating");
  w.write_i64(rating);
  w.write_map_key("previousRating");
  w.write_i64(previous_rating);
  w.write_map_key("source");
  w.write_str(source);
  w.end(mark);
  return w.ok() ? std::move(w).take() : std::vector<uint8_t>{};
}

[[nodiscard]] inline std::optional<RatingCardRateEvent> decode_rate_event(std::span<const uint8_t> bytes) {
  if (bytes.empty()) return std::nullopt;
  host::BinReader r(bytes);
  const auto mark = r.begin_map();
  RatingCardRateEvent out;
  for (uint32_t i = 0u; i < mark.count && r.ok(); ++i) {
    const std::string_view key = r.read_map_key();
    if (key == "rating") {
      out.rating = static_cast<int32_t>(r.read_i64());
    } else if (key == "previousRating") {
      out.previous_rating = static_cast<int32_t>(r.read_i64());
    } else if (key == "source") {
      out.source = std::string(r.read_str());
    } else {
      r.skip_value();
    }
  }
  r.end(mark);
  if (!r.ok() || !r.at_end()) return std::nullopt;
  return out;
}

}  // namespace nv::native_component::testing
