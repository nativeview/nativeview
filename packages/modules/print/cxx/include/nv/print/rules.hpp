#pragma once

// The rules of `nativeview_print::validate` for the C++ hosts, which are also called without the
// Rust client. `cxx/tests/rules.cpp` replays `tests/fixtures/validation.tsv`, as every host does.

#include <nv/host/byte_view.hpp>
#include <nv/print/PrintHybridSpec.generated.hpp>
#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <string_view>

namespace nv::print {

struct PageSize { double width = 0.0, height = 0.0; };

/// The sheet in points as it is printed, orientation applied.
inline PageSize page_size_pt(const hybrid::PrintOptions& opts) noexcept {
  PageSize size{opts.customWidthPt, opts.customHeightPt};
  switch (opts.paperSize) {
    case hybrid::PaperSize::A4: size = {595.28, 841.89}; break;
    case hybrid::PaperSize::Letter: size = {612.0, 792.0}; break;
    case hybrid::PaperSize::Legal: size = {612.0, 1008.0}; break;
    case hybrid::PaperSize::A5: size = {419.53, 595.28}; break;
    case hybrid::PaperSize::Custom: break;
  }
  return opts.orientation == hybrid::Orientation::Landscape ? PageSize{size.height, size.width} : size;
}

/// `text` without the whitespace of HTML around it.
inline std::string_view trim(std::string_view text) noexcept {
  constexpr std::string_view kSpace = " \t\n\f\r";
  const auto first = text.find_first_not_of(kSpace);
  if (first == std::string_view::npos) return {};
  return text.substr(first, text.find_last_not_of(kSpace) - first + 1);
}

/// A page number from 1 to `UINT32_MAX`, or 0.
inline uint32_t parse_page(std::string_view text) noexcept {
  uint64_t page = 0;
  for (const char ch : trim(text)) {
    if (ch < '0' || ch > '9') return 0;
    page = page * 10 + static_cast<uint64_t>(ch - '0');
    if (page > UINT32_MAX) return 0;
  }
  return static_cast<uint32_t>(page);
}

/// Pages and ascending ranges of pages, separated by commas. Nothing means every page.
inline bool is_valid_page_ranges(std::string_view ranges) noexcept {
  if (trim(ranges).empty()) return true;
  for (size_t start = 0; start <= ranges.size();) {
    const size_t end = std::min(ranges.find(',', start), ranges.size());
    const std::string_view token = ranges.substr(start, end - start);
    const size_t dash = token.find('-');
    const uint32_t first = parse_page(token.substr(0, dash));
    const uint32_t last = dash == std::string_view::npos ? first : parse_page(token.substr(dash + 1));
    if (first == 0 || last < first) return false;
    start = end + 1;
  }
  return true;
}

inline bool is_valid_options(const hybrid::PrintOptions& opts) noexcept {
  // Written so that NaN fails every one of them.
  const auto is_margin = [](double pt) { return pt >= 0.0 && pt <= 6480.0; };
  const auto is_side = [](double pt) { return pt >= 72.0 && pt <= 14400.0; };
  const auto& m = opts.margins;
  const PageSize size = page_size_pt(opts);
  return opts.copies >= 1 && opts.copies <= 999 && is_margin(m.topPt) && is_margin(m.rightPt) &&
         is_margin(m.bottomPt) && is_margin(m.leftPt) && is_side(size.width) && is_side(size.height) &&
         m.leftPt + m.rightPt < size.width && m.topPt + m.bottomPt < size.height &&
         is_valid_page_ranges(opts.pageRanges);
}

/// The size of the payload and its version, which a line end, a space or a comment ends.
inline bool is_valid_pdf(nv::host::ByteView bytes) noexcept {
  if (bytes.size() < 9 || bytes.size() > 64u * 1024u * 1024u) return false;
  const std::string_view head(reinterpret_cast<const char*>(bytes.data()), 9);
  const auto is_digit = [](char ch) { return ch >= '0' && ch <= '9'; };
  return head.starts_with("%PDF-") && is_digit(head[5]) && head[6] == '.' && is_digit(head[7]) &&
         std::string_view("\t\n\r %").find(head[8]) != std::string_view::npos;
}

inline bool is_valid_html(std::string_view html) noexcept {
  return html.size() <= 16u * 1024u * 1024u && !trim(html).empty();
}

}  // namespace nv::print
