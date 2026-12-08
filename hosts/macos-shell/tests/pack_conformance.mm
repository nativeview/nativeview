// Opt-in macOS AppKit runner for the single-sourced pack-level module conformance suite
// (`nv.canvas`, `nv.svg`, `nv.shader`, `nv.gauge`), strictly outside zero-module backend conformance.
#import "conformance_probe.hpp"

#import <nv/canvas/apple/plugin.h>
#import <nv/gauge/apple/plugin.h>
#import <nv/shader/apple/plugin.h>
#import <nv/svg/apple/plugin.h>

#include <nv/host/testing/pack_conformance.generated.hpp>

#include <memory>

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    namespace pack = nv::host::pack_conformance;
    const pack::Report report = pack::run("macos", [](const pack::Case &c) {
      return std::make_unique<nv::macos::test::MacConformanceProbe<pack::Suite>>(
          c, [](RCTNvMacComponentView *root) {
            [root registerTablePlugin:nv::canvas::apple::make_canvas_paint_component()];
            [root registerTablePlugin:nv::svg::apple::make_svg_paint_component()];
            [root registerTablePlugin:nv::shader::apple::make_shader_paint_component()];
            [root registerTablePlugin:nv::gauge::apple::make_gauge_paint_component()];
          });
    });
    return report.print("macos (pack)") ? 0 : 1;
  }
}
