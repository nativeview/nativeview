#pragma once

#include <nv/os_modules/direct_module_bundle.hpp>
#include <nv/print/PrintHybridSpec.generated.hpp>
#include <nv/print/rules.hpp>
#include <cstdint>
#include <functional>
#include <memory>
#include <string_view>

namespace nv::print {

class PrintUnavailable final : public hybrid::PrintProvider {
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
