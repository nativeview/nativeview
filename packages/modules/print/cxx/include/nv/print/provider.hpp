#pragma once

#include <nv/os_modules/direct_module_bundle.hpp>
#include <nv/print/PrintHybridSpec.generated.hpp>
#include <cmath>
#include <cstdint>
#include <functional>
#include <memory>
#include <span>
#include <string>
#include <string_view>

namespace nv::print {

inline bool is_valid_pdf(nv::host::ByteView bytes) noexcept {
  const auto* p = bytes.data();
  return p != nullptr && bytes.size() >= 8 && bytes.size() <= (64u * 1024u * 1024u) &&
         p[0] == '%' && p[1] == 'P' && p[2] == 'D' && p[3] == 'F' && p[4] == '-';
}

inline bool is_valid_options(const hybrid::PrintOptions& opts) noexcept {
  if (opts.copies == 0 || opts.copies > 999) return false;
  auto fin_non_neg = [](double v) { return std::isfinite(v) && v >= 0.0 && v <= 6480.0; };
  if (!fin_non_neg(opts.margins.topPt) || !fin_non_neg(opts.margins.rightPt) ||
      !fin_non_neg(opts.margins.bottomPt) || !fin_non_neg(opts.margins.leftPt)) {
    return false;
  }
  if (opts.paperSize == hybrid::PaperSize::Custom) {
    if (!std::isfinite(opts.customWidthPt) || !std::isfinite(opts.customHeightPt) ||
        opts.customWidthPt < 72.0 || opts.customHeightPt < 72.0 || opts.customWidthPt > 14400.0 ||
        opts.customHeightPt > 14400.0) {
      return false;
    }
  }
  return true;
}

class Unavailable final : public hybrid::PrintProvider {
 public:
  template <class T> using Done = std::function<void(int32_t, T)>;
  hybrid::PrintCapabilities capabilities(NvSurfaceToken) override {
    return {false, false, false, false, false, false};
  }
  void printCurrent(NvSurfaceToken, uint64_t, const hybrid::PrintOptions&,
                    Done<hybrid::PrintResult> done) override {
    done(NV_MOD_UNSUPPORTED, {});
  }
  void printPdf(NvSurfaceToken, uint64_t, nv::host::ByteView, const hybrid::PrintOptions&,
                Done<hybrid::PrintResult> done) override {
    done(NV_MOD_UNSUPPORTED, {});
  }
  void printHtml(NvSurfaceToken, uint64_t, std::string_view, const hybrid::PrintOptions&,
                 Done<hybrid::PrintResult> done) override {
    done(NV_MOD_UNSUPPORTED, {});
  }
  void cancelActive(NvSurfaceToken) override {}
};

std::unique_ptr<hybrid::PrintProvider> make_linux_host(NvDirectEventSink);
std::unique_ptr<hybrid::PrintProvider> make_windows_host(NvDirectEventSink);
std::unique_ptr<hybrid::PrintProvider> make_gtk_host(NvDirectEventSink);

}  // namespace nv::print
