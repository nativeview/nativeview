// Opt-in macOS AppKit runner for the single-sourced pack-level module conformance suite
// (`nv.canvas`, `nv.svg`, `nv.shader`, `nv.gauge`, `nv.chart`), strictly outside zero-module backend conformance.
#import "conformance_probe.hpp"
#import "nv_host_modules.generated.h"

#include <nv/host/testing/pack_conformance.generated.hpp>

#include <memory>

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    namespace pack = nv::host::pack_conformance;
    const pack::Report report = pack::run("macos", [](const pack::Case &c) {
      return std::make_unique<nv::macos::test::MacConformanceProbe<pack::Suite>>(
          c, [](RCTNvMacComponentView *root) { nv::host_modules::register_view_plugins(root, nullptr); });
    });
    return report.print("macos (pack)") ? 0 : 1;
  }
}
