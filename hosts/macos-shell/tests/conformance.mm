// The AppKit runner of the host conformance spec ([INV:host-conformance-single-source]): a
// `ScriptedApp` replays each case's `NV02` frames into an `RCTNvMacComponentView` in a real
// window; the probe reads `NSView` geometry, `-hitTest:`, real mouse / key `NSEvent`s through
// `-[NSWindow sendEvent:]`, the views' `NSAccessibility` properties and a bitmap of the view.
#import "conformance_probe.hpp"

#include <nv/host/testing/host_conformance.generated.hpp>

#include <memory>

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    namespace conf = nv::host::conformance;
    const conf::Report report = nv::host::conformance::run("macos", [](const conf::Case &c) {
      return std::make_unique<nv::macos::test::MacConformanceProbe<conf::Suite>>(c);
    });
    return report.print("macos") ? 0 : 1;
  }
}
